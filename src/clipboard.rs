use std::ffi::c_void;
use std::ptr;
use std::thread;
use std::time::Duration;

const CF_UNICODETEXT: u32 = 13;
const GMEM_MOVEABLE: u32 = 0x0002;

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(h_wnd_new_owner: *mut c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EmptyClipboard() -> i32;
    fn GetClipboardData(u_format: u32) -> *mut c_void;
    fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn RegisterClipboardFormatW(lpsz_format: *const u16) -> u32;
    fn GetClipboardSequenceNumber() -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
    fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(h_mem: *mut c_void) -> i32;
    fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
    fn GlobalSize(h_mem: *mut c_void) -> usize;
    fn GetLastError() -> u32;
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}

struct ClipboardGuard;

impl ClipboardGuard {
    fn open() -> Result<Self, String> {
        for attempt in 0..5 {
            if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
                return Ok(Self);
            }
            if attempt < 4 {
                thread::sleep(Duration::from_millis(10));
            }
        }
        Err(format!("gagal buka clipboard (error {})", last_error()))
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

struct GlobalLockGuard {
    handle: *mut c_void,
    ptr: *mut c_void,
}

impl GlobalLockGuard {
    fn lock(handle: *mut c_void) -> Result<Self, String> {
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            return Err(format!("gagal lock memori clipboard (error {})", last_error()));
        }
        Ok(Self { handle, ptr })
    }
}

impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        unsafe {
            GlobalUnlock(self.handle);
        }
    }
}

struct GlobalMemGuard {
    handle: *mut c_void,
}

impl GlobalMemGuard {
    fn alloc(bytes: usize) -> Result<Self, String> {
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
        if handle.is_null() {
            return Err(format!("gagal alokasi memori clipboard (error {})", last_error()));
        }
        Ok(Self { handle })
    }

    // Disarm after SetClipboardData succeeds because Windows takes ownership of the handle.
    fn disarm(&mut self) {
        self.handle = ptr::null_mut();
    }
}

impl Drop for GlobalMemGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                GlobalFree(self.handle);
            }
        }
    }
}

fn is_sensitive_clipboard() -> bool {
    let name: Vec<u16> = "ExcludeClipboardContentFromMonitorProcessing\0"
        .encode_utf16()
        .collect();
    let fmt = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    fmt != 0 && unsafe { IsClipboardFormatAvailable(fmt) } != 0
}

pub fn sequence_number() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

pub fn read_text() -> Result<String, String> {
    let _clip = ClipboardGuard::open()?;

    if is_sensitive_clipboard() {
        return Err("clipboard ditandai sensitif oleh password manager".into());
    }
    if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0 {
        return Err("clipboard tidak berisi teks".into());
    }

    let handle = unsafe { GetClipboardData(CF_UNICODETEXT) };
    if handle.is_null() {
        return Err(format!("gagal baca data clipboard (error {})", last_error()));
    }

    let lock = GlobalLockGuard::lock(handle)?;
    let max_u16 = unsafe { GlobalSize(handle) } / 2;
    let ptr = lock.ptr.cast::<u16>();

    let mut len = 0;
    while len < max_u16 {
        if unsafe { *ptr.add(len) } == 0 {
            break;
        }
        len += 1;
    }
    if len == 0 {
        return Ok(String::new());
    }

    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    Ok(String::from_utf16_lossy(slice))
}

pub fn write_text(text: &str) -> Result<(), String> {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = utf16
        .len()
        .checked_mul(std::mem::size_of::<u16>())
        .ok_or_else(|| "teks terlalu besar".to_string())?;

    let mut mem = GlobalMemGuard::alloc(bytes)?;
    {
        let lock = GlobalLockGuard::lock(mem.handle)?;
        unsafe {
            ptr::copy_nonoverlapping(utf16.as_ptr(), lock.ptr.cast::<u16>(), utf16.len());
        }
    }

    let _clip = ClipboardGuard::open()?;
    if unsafe { EmptyClipboard() } == 0 {
        return Err(format!("gagal kosongkan clipboard (error {})", last_error()));
    }
    if unsafe { SetClipboardData(CF_UNICODETEXT, mem.handle) }.is_null() {
        return Err(format!("gagal tulis clipboard (error {})", last_error()));
    }
    mem.disarm();
    Ok(())
}
