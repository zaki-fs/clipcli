use std::ffi::c_void;
use std::mem;
use std::ptr;
use std::thread;
use std::time::{Duration, Instant};

const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_NOREPEAT: u32 = 0x4000;
const WM_HOTKEY: u32 = 0x0312;
const VK_C: u32 = 0x43;
const VK_V: u32 = 0x56;

const VK_SHIFT: i32 = 0x10;
const VK_CONTROL: i32 = 0x11;
const VK_MENU: i32 = 0x12;
const VK_LWIN: i32 = 0x5B;
const VK_RWIN: i32 = 0x5C;
const VK_RETURN: u16 = 0x0D;

const INPUT_KEYBOARD: u32 = 1;
const KEYEVENTF_KEYUP: u32 = 0x0002;
const KEYEVENTF_UNICODE: u32 = 0x0004;

const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

const HOTKEY_PASTE_SAFE: i32 = 1;
const HOTKEY_PASTE_SINGLE_LINE: i32 = 2;
const HOTKEY_COPY_UNIVERSAL: i32 = 3;

pub const MAX_PASTE_CHARS: usize = 8_192;
const INPUT_CHUNK_LEN: usize = 32;
const CHUNK_DELAY_MS: u64 = 5;
const MODIFIER_WAIT_TIMEOUT_MS: u64 = 1_500;
const LINE_DELAY_MS: u64 = 100;
const FOCUS_WAIT_TIMEOUT_MS: u64 = 500;
const FOCUS_SETTLE_DELAY_MS: u64 = 30;

const ALLOWED_TERMINALS: &[&str] = &[
    "windowsterminal.exe",
    "openconsole.exe",
    "conhost.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "code.exe",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    PasteSafe,
    PasteSingleLine,
    CopyUniversal,
}

pub struct ForegroundTerminal {
    pub hwnd: *mut c_void,
    pub pid: u32,
    pub exe_name: String,
}

// FFI structs are read/written across the Win32 ABI boundary.
#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

#[allow(dead_code)]
#[repr(C)]
struct Msg {
    hwnd: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy)]
struct MouseInput {
    dx: i32,
    dy: i32,
    mouse_data: u32,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy)]
struct KeybdInput {
    w_vk: u16,
    w_scan: u16,
    dw_flags: u32,
    time: u32,
    dw_extra_info: usize,
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy)]
union InputUnion {
    // Required so union InputUnion matches Win32 INPUT size (40 bytes on x64).
    mi: MouseInput,
    ki: KeybdInput,
}

#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy)]
struct Input {
    r#type: u32,
    u: InputUnion,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterHotKey(h_wnd: *mut c_void, id: i32, fs_modifiers: u32, vk: u32) -> i32;
    fn UnregisterHotKey(h_wnd: *mut c_void, id: i32) -> i32;
    fn GetMessageW(
        lp_msg: *mut Msg,
        h_wnd: *mut c_void,
        w_msg_filter_min: u32,
        w_msg_filter_max: u32,
    ) -> i32;
    fn GetForegroundWindow() -> *mut c_void;
    fn SetForegroundWindow(h_wnd: *mut c_void) -> i32;
    fn GetWindowThreadProcessId(h_wnd: *mut c_void, lpdw_process_id: *mut u32) -> u32;
    fn GetAsyncKeyState(v_key: i32) -> i16;
    fn SendInput(c_inputs: u32, p_inputs: *const Input, cb_size: i32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        h_process: *mut c_void,
        dw_flags: u32,
        lp_exe_name: *mut u16,
        lpdw_size: *mut u32,
    ) -> i32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
    fn GetLastError() -> u32;
}

fn last_error() -> u32 {
    unsafe { GetLastError() }
}

struct ProcessHandleGuard {
    handle: *mut c_void,
}

impl ProcessHandleGuard {
    fn open_limited(pid: u32) -> Result<Self, String> {
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return Err(format!(
                "gagal cek proses target (error {}); jika target Admin, jalankan clipcli sebagai Administrator",
                last_error()
            ));
        }
        Ok(Self { handle })
    }
}

impl Drop for ProcessHandleGuard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

struct HotkeyGuard {
    hwnd: *mut c_void,
    id: i32,
}

impl HotkeyGuard {
    fn register(
        hwnd: *mut c_void,
        id: i32,
        modifiers: u32,
        vk: u32,
        label: &str,
    ) -> Result<Self, String> {
        if unsafe { RegisterHotKey(hwnd, id, modifiers, vk) } == 0 {
            return Err(format!(
                "gagal daftar hotkey {label} (error {}); mungkin sudah dipakai aplikasi lain",
                last_error()
            ));
        }
        Ok(Self { hwnd, id })
    }
}

impl Drop for HotkeyGuard {
    fn drop(&mut self) {
        unsafe {
            UnregisterHotKey(self.hwnd, self.id);
        }
    }
}

pub struct HotkeySet {
    _safe: HotkeyGuard,
    _single: HotkeyGuard,
    _copy: HotkeyGuard,
}

impl HotkeySet {
    pub fn register(hwnd: *mut c_void) -> Result<Self, String> {
        let safe = HotkeyGuard::register(
            hwnd,
            HOTKEY_PASTE_SAFE,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_V,
            "Ctrl+Alt+V",
        )?;
        let single = HotkeyGuard::register(
            hwnd,
            HOTKEY_PASTE_SINGLE_LINE,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            VK_V,
            "Ctrl+Alt+Shift+V",
        )?;
        let copy = HotkeyGuard::register(
            hwnd,
            HOTKEY_COPY_UNIVERSAL,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            VK_C,
            "Ctrl+Alt+C",
        )?;
        Ok(Self {
            _safe: safe,
            _single: single,
            _copy: copy,
        })
    }
}

pub fn hotkey_action_from_id(id: i32) -> Option<HotkeyAction> {
    match id {
        HOTKEY_PASTE_SAFE => Some(HotkeyAction::PasteSafe),
        HOTKEY_PASTE_SINGLE_LINE => Some(HotkeyAction::PasteSingleLine),
        HOTKEY_COPY_UNIVERSAL => Some(HotkeyAction::CopyUniversal),
        _ => None,
    }
}

fn extract_exe_name(path: &str) -> Option<&str> {
    let name = path.rsplit(['\\', '/']).next()?;
    if name.is_empty() { None } else { Some(name) }
}

fn is_allowed_terminal(exe_name: &str) -> bool {
    ALLOWED_TERMINALS
        .iter()
        .any(|allowed| exe_name.eq_ignore_ascii_case(allowed))
}

pub fn check_foreground_terminal() -> Result<ForegroundTerminal, String> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return Err("tidak ada jendela aktif".into());
    }

    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 {
        return Err("gagal baca PID jendela aktif".into());
    }

    let proc = ProcessHandleGuard::open_limited(pid)?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(proc.handle, 0, buf.as_mut_ptr(), &mut len) } == 0 {
        return Err(format!("gagal baca path proses target (error {})", last_error()));
    }

    let full_path = String::from_utf16_lossy(&buf[..len as usize]);
    let exe_name = extract_exe_name(&full_path)
        .ok_or_else(|| "nama proses target tidak valid".to_string())?;

    if !is_allowed_terminal(exe_name) {
        return Err(format!("ditolak: `{exe_name}` bukan terminal di allowlist"));
    }
    Ok(ForegroundTerminal {
        hwnd,
        pid,
        exe_name: exe_name.to_string(),
    })
}

fn modifiers_held() -> bool {
    const MOD_KEYS: [i32; 5] = [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN];
    MOD_KEYS
        .iter()
        .any(|&vk| unsafe { GetAsyncKeyState(vk) } < 0)
}

pub fn wait_modifiers_released() -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(MODIFIER_WAIT_TIMEOUT_MS);
    while modifiers_held() {
        if Instant::now() >= deadline {
            return Err("dibatalkan: tombol modifier (Ctrl/Alt/Shift) masih ditahan".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

pub fn restore_foreground_window(hwnd: *mut c_void) -> Result<(), String> {
    unsafe {
        SetForegroundWindow(hwnd);
    }
    let deadline = Instant::now() + Duration::from_millis(FOCUS_WAIT_TIMEOUT_MS);
    loop {
        if unsafe { GetForegroundWindow() } == hwnd {
            thread::sleep(Duration::from_millis(FOCUS_SETTLE_DELAY_MS));
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("fokus gagal kembali ke terminal target; paste dibatalkan".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn validate_paste_len(text: &str) -> Result<usize, String> {
    let count = text.chars().count();
    if count > MAX_PASTE_CHARS {
        return Err(format!(
            "teks terlalu panjang ({count} karakter, batas {MAX_PASTE_CHARS})"
        ));
    }
    Ok(count)
}

pub fn validate_lines_len(lines: &[String]) -> Result<usize, String> {
    let total_chars: usize = lines.iter().map(|line| line.chars().count()).sum();
    let effective_len = total_chars.saturating_add(lines.len().saturating_sub(1));
    if effective_len > MAX_PASTE_CHARS {
        return Err(format!(
            "teks terlalu panjang ({effective_len} karakter, batas {MAX_PASTE_CHARS})"
        ));
    }
    Ok(total_chars)
}

fn build_unicode_inputs(text: &str) -> Vec<Input> {
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let mut inputs = Vec::with_capacity(utf16.len() * 2);
    for unit in utf16 {
        inputs.push(Input {
            r#type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: 0,
                    w_scan: unit,
                    dw_flags: KEYEVENTF_UNICODE,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        });
        inputs.push(Input {
            r#type: INPUT_KEYBOARD,
            u: InputUnion {
                ki: KeybdInput {
                    w_vk: 0,
                    w_scan: unit,
                    dw_flags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                    time: 0,
                    dw_extra_info: 0,
                },
            },
        });
    }
    inputs
}

fn send_inputs_checked(inputs: &[Input], label: &str) -> Result<(), String> {
    let cb_size = mem::size_of::<Input>() as i32;
    let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), cb_size) };
    if sent != inputs.len() as u32 {
        return Err(format!(
            "gagal kirim {label} ({sent}/{} terkirim, error {}); jika target terminal Admin, jalankan clipcli sebagai Administrator",
            inputs.len(),
            last_error()
        ));
    }
    Ok(())
}

pub fn send_unicode_text(text: &str) -> Result<usize, String> {
    let count = validate_paste_len(text)?;
    let inputs = build_unicode_inputs(text);
    if inputs.is_empty() {
        return Ok(0);
    }

    for (idx, chunk) in inputs.chunks(INPUT_CHUNK_LEN).enumerate() {
        if idx > 0 {
            thread::sleep(Duration::from_millis(CHUNK_DELAY_MS));
        }
        send_inputs_checked(chunk, "input")?;
    }
    Ok(count)
}

fn key_vk_event(vk: u16, flags: u32) -> Input {
    Input {
        r#type: INPUT_KEYBOARD,
        u: InputUnion {
            ki: KeybdInput {
                w_vk: vk,
                w_scan: 0,
                dw_flags: flags,
                time: 0,
                dw_extra_info: 0,
            },
        },
    }
}

fn build_enter_inputs() -> [Input; 2] {
    [
        key_vk_event(VK_RETURN, 0),
        key_vk_event(VK_RETURN, KEYEVENTF_KEYUP),
    ]
}

fn send_enter() -> Result<(), String> {
    send_inputs_checked(&build_enter_inputs(), "Enter")
}

pub fn send_command_lines(expected_hwnd: *mut c_void, lines: &[String]) -> Result<(usize, usize), String> {
    let total_chars = validate_lines_len(lines)?;
    if lines.is_empty() {
        return Ok((0, 0));
    }

    // shortcut: fixed 100ms delay between lines without shell prompt detection; fails if a line needs interactive input or kills clipcli
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            thread::sleep(Duration::from_millis(LINE_DELAY_MS));
        }
        if unsafe { GetForegroundWindow() } != expected_hwnd {
            return Err(format!(
                "fokus terminal berubah di baris {}/{}; sisa perintah dibatalkan",
                idx + 1,
                lines.len()
            ));
        }
        send_unicode_text(line)?;
        if unsafe { GetForegroundWindow() } != expected_hwnd {
            return Err(format!(
                "fokus terminal berubah di baris {}/{}; sisa perintah dibatalkan",
                idx + 1,
                lines.len()
            ));
        }
        send_enter()?;
    }

    Ok((lines.len(), total_chars))
}

fn build_ctrl_shift_c_inputs() -> [Input; 6] {
    [
        key_vk_event(VK_CONTROL as u16, 0),
        key_vk_event(VK_SHIFT as u16, 0),
        key_vk_event(VK_C as u16, 0),
        key_vk_event(VK_C as u16, KEYEVENTF_KEYUP),
        key_vk_event(VK_SHIFT as u16, KEYEVENTF_KEYUP),
        key_vk_event(VK_CONTROL as u16, KEYEVENTF_KEYUP),
    ]
}

pub fn send_ctrl_shift_c() -> Result<(), String> {
    send_inputs_checked(&build_ctrl_shift_c_inputs(), "Ctrl+Shift+C")
}

pub fn run_watch_loop<F: FnMut(HotkeyAction)>(mut on_hotkey: F) -> Result<(), String> {
    let _hotkeys = HotkeySet::register(ptr::null_mut())?;

    // shortcut: foreground blocking loop without custom Ctrl+C handler; OS releases thread hotkeys on exit
    let mut msg: Msg = unsafe { mem::zeroed() };
    loop {
        let status = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
        if status == -1 {
            return Err(format!("GetMessageW gagal (error {})", last_error()));
        }
        if status == 0 {
            return Ok(());
        }
        if msg.message == WM_HOTKEY
            && let Some(action) = hotkey_action_from_id(msg.w_param as i32)
        {
            on_hotkey(action);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn win32_struct_sizes_match_x64_abi() {
        assert_eq!(mem::size_of::<MouseInput>(), 32);
        assert_eq!(mem::size_of::<KeybdInput>(), 24);
        assert_eq!(mem::size_of::<Input>(), 40);
        assert_eq!(mem::size_of::<Msg>(), 48);
    }

    #[test]
    fn allowlist_accepts_terminals_and_rejects_other_apps() {
        assert!(is_allowed_terminal("WindowsTerminal.exe"));
        assert!(is_allowed_terminal("conhost.exe"));
        assert!(is_allowed_terminal("CMD.EXE"));
        assert!(is_allowed_terminal("pwsh.exe"));
        assert!(is_allowed_terminal("Code.exe"));

        assert!(!is_allowed_terminal("chrome.exe"));
        assert!(!is_allowed_terminal("KeePass.exe"));
        assert!(!is_allowed_terminal("consent.exe"));
        assert!(!is_allowed_terminal(""));
    }

    #[test]
    fn extracts_exe_name_from_windows_path() {
        assert_eq!(
            extract_exe_name(r"C:\Windows\System32\conhost.exe"),
            Some("conhost.exe")
        );
        assert_eq!(extract_exe_name("WindowsTerminal.exe"), Some("WindowsTerminal.exe"));
        assert_eq!(extract_exe_name(""), None);
        assert_eq!(extract_exe_name(r"C:\trailing\"), None);
    }

    #[test]
    fn builds_unicode_keydown_keyup_pairs_including_surrogate_pairs() {
        let inputs = build_unicode_inputs("A😀");
        // 'A' = 1 UTF-16 unit, '😀' (U+1F600) = 2 UTF-16 units => 3 units => 6 INPUT events.
        assert_eq!(inputs.len(), 6);
        unsafe {
            assert_eq!(inputs[0].r#type, INPUT_KEYBOARD);
            assert_eq!(inputs[0].u.ki.w_scan, b'A' as u16);
            assert_eq!(inputs[0].u.ki.dw_flags, KEYEVENTF_UNICODE);
            assert_eq!(inputs[1].u.ki.w_scan, b'A' as u16);
            assert_eq!(inputs[1].u.ki.dw_flags, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
            assert_eq!(inputs[2].u.ki.w_scan, 0xD83D);
            assert_eq!(inputs[4].u.ki.w_scan, 0xDE00);
        }
    }

    #[test]
    fn rejects_text_exceeding_max_paste_chars() {
        assert_eq!(validate_paste_len("halo"), Ok(4));
        let oversized = "a".repeat(MAX_PASTE_CHARS + 1);
        assert!(validate_paste_len(&oversized).is_err());
    }

    #[test]
    fn builds_ctrl_shift_c_shortcut_symmetrically() {
        let inputs = build_ctrl_shift_c_inputs();
        assert_eq!(inputs.len(), 6);
        unsafe {
            assert_eq!(inputs[0].u.ki.w_vk, VK_CONTROL as u16);
            assert_eq!(inputs[0].u.ki.dw_flags, 0);
            assert_eq!(inputs[1].u.ki.w_vk, VK_SHIFT as u16);
            assert_eq!(inputs[1].u.ki.dw_flags, 0);
            assert_eq!(inputs[2].u.ki.w_vk, VK_C as u16);
            assert_eq!(inputs[2].u.ki.dw_flags, 0);
            assert_eq!(inputs[3].u.ki.w_vk, VK_C as u16);
            assert_eq!(inputs[3].u.ki.dw_flags, KEYEVENTF_KEYUP);
            assert_eq!(inputs[4].u.ki.w_vk, VK_SHIFT as u16);
            assert_eq!(inputs[4].u.ki.dw_flags, KEYEVENTF_KEYUP);
            assert_eq!(inputs[5].u.ki.w_vk, VK_CONTROL as u16);
            assert_eq!(inputs[5].u.ki.dw_flags, KEYEVENTF_KEYUP);
        }
    }

    #[test]
    fn maps_hotkey_ids_to_actions() {
        assert_eq!(
            hotkey_action_from_id(HOTKEY_PASTE_SAFE),
            Some(HotkeyAction::PasteSafe)
        );
        assert_eq!(
            hotkey_action_from_id(HOTKEY_PASTE_SINGLE_LINE),
            Some(HotkeyAction::PasteSingleLine)
        );
        assert_eq!(
            hotkey_action_from_id(HOTKEY_COPY_UNIVERSAL),
            Some(HotkeyAction::CopyUniversal)
        );
        assert_eq!(hotkey_action_from_id(99), None);
    }

    #[test]
    fn builds_enter_keydown_keyup_pair() {
        let inputs = build_enter_inputs();
        assert_eq!(inputs.len(), 2);
        unsafe {
            assert_eq!(inputs[0].r#type, INPUT_KEYBOARD);
            assert_eq!(inputs[0].u.ki.w_vk, VK_RETURN);
            assert_eq!(inputs[0].u.ki.dw_flags, 0);
            assert_eq!(inputs[1].r#type, INPUT_KEYBOARD);
            assert_eq!(inputs[1].u.ki.w_vk, VK_RETURN);
            assert_eq!(inputs[1].u.ki.dw_flags, KEYEVENTF_KEYUP);
        }
    }

    #[test]
    fn validates_multiline_total_length_against_max_paste_chars() {
        let ok_lines = vec!["echo satu".to_string(), "echo dua".to_string()];
        assert_eq!(validate_lines_len(&ok_lines), Ok(17));

        let exact_max_lines = vec!["a".repeat(MAX_PASTE_CHARS)];
        assert_eq!(validate_lines_len(&exact_max_lines), Ok(MAX_PASTE_CHARS));

        // 4097 single-char lines => 4097 + 4096 = 8193 > MAX_PASTE_CHARS (8192).
        let many_short_lines = vec!["a".to_string(); 4097];
        assert!(validate_lines_len(&many_short_lines).is_err());
    }
}
