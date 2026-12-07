use std::cell::{Cell, RefCell};
use std::io::{self, Write};
use std::mem;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW, GetWindowLongPtrW, HMENU,
    IDI_APPLICATION, IDNO, IDYES, LoadIconW, MB_DEFBUTTON3, MB_ICONERROR, MB_ICONINFORMATION,
    MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNOCANCEL, MESSAGEBOX_RESULT,
    MESSAGEBOX_STYLE, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SetForegroundWindow,
    SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND, WM_DESTROY, WM_HOTKEY,
    WM_LBUTTONDBLCLK, WM_NULL, WM_RBUTTONUP, WM_USER, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use crate::paste::{HotkeyAction, HotkeySet, hotkey_action_from_id};

const WM_TRAYICON: u32 = WM_USER + 1;
const TRAY_ICON_ID: u32 = 1;

const IDM_STATUS: usize = 1000;
const IDM_HINT_COPY: usize = 1001;
const IDM_HINT_PASTE: usize = 1002;
const IDM_HINT_SINGLE: usize = 1003;
const IDM_HELP: usize = 1004;
const IDM_TOGGLE_PAUSE: usize = 1005;
const IDM_EXIT: usize = 1006;

const PREVIEW_MAX_LINES: usize = 8;
const PREVIEW_MAX_LINE_CHARS: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultilinePasteChoice {
    RunLineByLine,
    PasteSingleLine,
    Cancel,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_standalone_console() -> bool {
    let mut pids = [0u32; 2];
    unsafe { GetConsoleProcessList(&mut pids) == 1 }
}

fn show_dialog(title: PCWSTR, message: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let wide = to_wide_null(message);
    unsafe { MessageBoxW(None, PCWSTR(wide.as_ptr()), title, style) }
}

pub fn show_error_dialog(message: &str) {
    let _ = show_dialog(w!("clipcli - Error"), message, MB_OK | MB_ICONERROR);
}

pub fn show_info_dialog(message: &str) {
    let _ = show_dialog(w!("clipcli"), message, MB_OK | MB_ICONINFORMATION);
}

fn truncate_preview_line(line: &str) -> String {
    let mut chars = line.chars();
    let prefix: String = chars.by_ref().take(PREVIEW_MAX_LINE_CHARS).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn format_multiline_confirm_text(lines: &[String], target_exe: &str) -> String {
    let mut text = if lines.len() == 1 {
        format!("Clipboard berisi 1 baris perintah (dengan Enter) untuk `{target_exe}`:\n\n")
    } else {
        format!(
            "Clipboard berisi {} baris perintah untuk `{target_exe}`:\n\n",
            lines.len()
        )
    };

    for (idx, line) in lines.iter().take(PREVIEW_MAX_LINES).enumerate() {
        text.push_str(&format!("{}. {}\n", idx + 1, truncate_preview_line(line)));
    }
    if lines.len() > PREVIEW_MAX_LINES {
        text.push_str(&format!(
            "... (+{} baris lainnya)\n",
            lines.len() - PREVIEW_MAX_LINES
        ));
    }

    text.push_str(
        "\nYes    : Jalankan satu per satu (kirim Enter tiap baris)\n\
         No     : Paste jadi 1 baris tanpa Enter (aman untuk agy CLI / edit dulu)\n\
         Cancel : Batal\n\
         Catatan: jangan pilih Yes di prompt chat/agy CLI.",
    );
    text
}

pub fn confirm_multiline_paste(lines: &[String], target_exe: &str) -> MultilinePasteChoice {
    let body = format_multiline_confirm_text(lines, target_exe);
    match show_dialog(
        w!("clipcli - Konfirmasi Paste Multi-baris"),
        &body,
        MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3 | MB_SETFOREGROUND | MB_TOPMOST,
    ) {
        IDYES => MultilinePasteChoice::RunLineByLine,
        IDNO => MultilinePasteChoice::PasteSingleLine,
        _ => MultilinePasteChoice::Cancel,
    }
}

fn status_label(elevated: bool, paused: bool) -> &'static str {
    match (elevated, paused) {
        (true, false) => "clipcli [Admin] - Aktif",
        (true, true) => "clipcli [Admin] - Dijeda",
        (false, false) => "clipcli [User] - Aktif",
        (false, true) => "clipcli [User] - Dijeda",
    }
}

fn build_tooltip_utf16(elevated: bool, paused: bool) -> [u16; 128] {
    let text = format!(
        "{}\nCtrl+Alt+C Copy | Ctrl+Alt+V Paste",
        status_label(elevated, paused)
    );
    let mut buf = [0u16; 128];
    for (slot, unit) in buf.iter_mut().take(127).zip(text.encode_utf16()) {
        *slot = unit;
    }
    buf
}

fn build_usage_dialog_text(elevated: bool, paused: bool) -> String {
    let mode = if elevated {
        "Administrator (tembus terminal Admin & biasa)"
    } else {
        "User biasa (terminal Admin butuh Run as Administrator)"
    };
    let state = if paused { "Dijeda" } else { "Aktif" };
    format!(
        "Status: {state} | Mode: {mode}\n\n\
         Kombinasi Hotkey (khusus di terminal):\n\
         - Ctrl+Alt+C : Copy teks seleksi atau isi layar terminal\n\
         - Ctrl+Alt+V : Paste aman (1 baris langsung paste; multi-baris muncul konfirmasi jalankan per baris / 1 baris / batal)\n\
         - Ctrl+Alt+Shift+V : Paste cepat 1 baris tanpa Enter (aman untuk prompt agy CLI)\n\n\
         Cara Pakai:\n\
         - Di app biasa (browser/Notepad): tetap pakai Ctrl+C / Ctrl+V\n\
         - Di terminal: pakai Ctrl+Alt+C / Ctrl+Alt+V\n\
         - Semua memakai clipboard Windows yang sama (bisa lintas app <-> terminal)\n\n\
         Tips agy CLI & Riwayat Clipboard:\n\
         - Ctrl+V di agy CLI dipakai cek gambar/video; untuk paste teks pakai Ctrl+Shift+V, Shift+Insert, klik kanan, atau hotkey clipcli\n\
         - Copyan lama (riwayat): tekan Win+V -> pilih teks lama (abaikan cek media) -> tempel lewat Ctrl+Shift+V, klik kanan, atau clipcli\n\
         - Di prompt agy CLI, pilih No saat dialog multi-baris muncul atau pakai Ctrl+Alt+Shift+V (jangan pilih Yes)\n\n\
         Terminal didukung: CMD, PowerShell, Windows Terminal, VS Code.\n\
         Tips: tekan hotkey lalu segera lepaskan tombolnya."
    )
}

struct WindowGuard(HWND);

impl Drop for WindowGuard {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.0, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.0);
        }
    }
}

struct MenuGuard(HMENU);

impl Drop for MenuGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

struct TrayIconGuard {
    hwnd: HWND,
}

impl TrayIconGuard {
    fn build_data(hwnd: HWND, elevated: bool, paused: bool) -> Result<NOTIFYICONDATAW, String> {
        let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }
            .map_err(|e| format!("gagal muat ikon tray: {e}"))?;
        Ok(NOTIFYICONDATAW {
            cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: icon,
            szTip: build_tooltip_utf16(elevated, paused),
            ..Default::default()
        })
    }

    fn add(hwnd: HWND, elevated: bool, paused: bool) -> Result<Self, String> {
        let data = Self::build_data(hwnd, elevated, paused)?;
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return Err("gagal pasang ikon di System Tray".into());
        }
        Ok(Self { hwnd })
    }

    fn update_tooltip(&self, elevated: bool, paused: bool) {
        if let Ok(data) = Self::build_data(self.hwnd, elevated, paused) {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
            }
        }
    }

    fn re_add(&self, elevated: bool, paused: bool) {
        if let Ok(data) = Self::build_data(self.hwnd, elevated, paused) {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &data);
            }
        }
    }
}

impl Drop for TrayIconGuard {
    fn drop(&mut self) {
        let data = NOTIFYICONDATAW {
            cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }
}

struct TrayState {
    elevated: bool,
    taskbar_created: u32,
    help_open: Cell<bool>,
    hotkeys: RefCell<Option<HotkeySet>>,
    tray_icon: RefCell<Option<TrayIconGuard>>,
    on_hotkey: RefCell<Box<dyn FnMut(HotkeyAction)>>,
}

struct BoolResetGuard<'a>(&'a Cell<bool>);

impl Drop for BoolResetGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

fn open_usage_dialog(state: &TrayState) {
    if state.help_open.replace(true) {
        return;
    }
    let _reset = BoolResetGuard(&state.help_open);
    let paused = state.hotkeys.borrow().is_none();
    show_dialog(
        w!("clipcli - Cara Pakai"),
        &build_usage_dialog_text(state.elevated, paused),
        MB_OK | MB_ICONINFORMATION,
    );
}

fn show_context_menu(hwnd: HWND, elevated: bool, paused: bool) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let _guard = MenuGuard(menu);

    let status = to_wide_null(status_label(elevated, paused));
    let hint_copy = to_wide_null("Ctrl+Alt+C : Copy terminal");
    let hint_paste = to_wide_null("Ctrl+Alt+V : Paste / jalankan multi-baris");
    let hint_single = to_wide_null("Ctrl+Alt+Shift+V : Paste 1 baris (tanpa Enter)");
    let help = to_wide_null("Cara Pakai...");
    let toggle = to_wide_null(if paused {
        "Lanjutkan Hotkey"
    } else {
        "Jeda Hotkey"
    });
    let exit = to_wide_null("Keluar");

    unsafe {
        let _ = AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            IDM_STATUS,
            PCWSTR(status.as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            IDM_HINT_COPY,
            PCWSTR(hint_copy.as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            IDM_HINT_PASTE,
            PCWSTR(hint_paste.as_ptr()),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING | MF_GRAYED,
            IDM_HINT_SINGLE,
            PCWSTR(hint_single.as_ptr()),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, IDM_HELP, PCWSTR(help.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, IDM_TOGGLE_PAUSE, PCWSTR(toggle.as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, IDM_EXIT, PCWSTR(exit.as_ptr()));

        let mut pt = POINT::default();
        if GetCursorPos(&mut pt).is_ok() {
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                0,
                hwnd,
                None,
            );
            // Required per KB135788 so the popup menu closes cleanly when clicking outside.
            let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const TrayState;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // Shared reference only; mutable fields use RefCell and drop borrows before modal Win32 calls.
    let state = unsafe { &*ptr };

    if msg == WM_TRAYICON {
        match lparam.0 as u32 {
            WM_RBUTTONUP => {
                let paused = state.hotkeys.borrow().is_none();
                show_context_menu(hwnd, state.elevated, paused);
            }
            WM_LBUTTONDBLCLK => open_usage_dialog(state),
            _ => {}
        }
        return LRESULT(0);
    }

    if msg == WM_COMMAND {
        let cmd_id = wparam.0 & 0xFFFF;
        match cmd_id {
            IDM_HELP => open_usage_dialog(state),
            IDM_TOGGLE_PAUSE => {
                let now_paused = {
                    let mut slot = state.hotkeys.borrow_mut();
                    if slot.is_some() {
                        *slot = None;
                        let _ = writeln!(io::stdout(), "[tray] hotkey dijeda");
                        true
                    } else {
                        match HotkeySet::register(hwnd.0) {
                            Ok(set) => {
                                *slot = Some(set);
                                let _ = writeln!(io::stdout(), "[tray] hotkey aktif");
                                false
                            }
                            Err(err) => {
                                let _ = writeln!(
                                    io::stderr(),
                                    "[tray] gagal aktifkan ulang hotkey: {err}"
                                );
                                true
                            }
                        }
                    }
                };
                if let Some(icon) = state.tray_icon.borrow().as_ref() {
                    icon.update_tooltip(state.elevated, now_paused);
                }
            }
            IDM_EXIT => unsafe {
                PostQuitMessage(0);
            },
            _ => {}
        }
        return LRESULT(0);
    }

    if msg == WM_HOTKEY {
        let active = state.hotkeys.borrow().is_some();
        if active
            && let Some(action) = hotkey_action_from_id(wparam.0 as i32)
            && let Ok(mut cb) = state.on_hotkey.try_borrow_mut()
        {
            cb(action);
        }
        return LRESULT(0);
    }

    if state.taskbar_created != 0 && msg == state.taskbar_created {
        let paused = state.hotkeys.borrow().is_none();
        if let Some(icon) = state.tray_icon.borrow().as_ref() {
            icon.re_add(state.elevated, paused);
        }
        return LRESULT(0);
    }

    if msg == WM_DESTROY {
        unsafe {
            PostQuitMessage(0);
        }
        return LRESULT(0);
    }

    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

pub fn run_tray_loop<F: FnMut(HotkeyAction) + 'static>(
    elevated: bool,
    detach_console: bool,
    on_hotkey: F,
) -> Result<(), String> {
    let hmodule = unsafe { GetModuleHandleW(None) }
        .map_err(|e| format!("gagal baca module handle: {e}"))?;
    let hinstance = HINSTANCE(hmodule.0);

    let class_name = w!("clipcli_tray_window");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        lpszClassName: class_name,
        ..Default::default()
    };
    // RegisterClassW may return 0 if class is already registered in this process; CreateWindowExW verifies usability.
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("clipcli"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        )
    }
    .map_err(|e| format!("gagal buat window tray: {e}"))?;
    let _window = WindowGuard(hwnd);

    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let hotkeys = HotkeySet::register(hwnd.0)?;
    let tray_icon = TrayIconGuard::add(hwnd, elevated, false)?;

    let state = Box::new(TrayState {
        elevated,
        taskbar_created,
        help_open: Cell::new(false),
        hotkeys: RefCell::new(Some(hotkeys)),
        tray_icon: RefCell::new(Some(tray_icon)),
        on_hotkey: RefCell::new(Box::new(on_hotkey)),
    });
    let state_ptr = Box::into_raw(state);
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
    }

    if detach_console {
        unsafe {
            let _ = FreeConsole();
        }
    }

    let mut msg = MSG::default();
    let result = loop {
        let status = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if status.0 == -1 {
            break Err("GetMessageW di tray loop gagal".into());
        }
        if status.0 == 0 {
            break Ok(());
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    };

    // Detach and drop TrayState before WindowGuard destroys hwnd so NIM_DELETE/UnregisterHotKey use a valid HWND.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        drop(Box::from_raw(state_ptr));
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_tray_tooltip_and_null_terminates() {
        for (elevated, paused, expected_header) in [
            (true, false, "clipcli [Admin] - Aktif"),
            (true, true, "clipcli [Admin] - Dijeda"),
            (false, false, "clipcli [User] - Aktif"),
            (false, true, "clipcli [User] - Dijeda"),
        ] {
            let expected = format!("{expected_header}\nCtrl+Alt+C Copy | Ctrl+Alt+V Paste");
            let buf = build_tooltip_utf16(elevated, paused);
            assert_eq!(*buf.last().unwrap(), 0);
            let nul_pos = buf.iter().position(|&c| c == 0).unwrap();
            assert_eq!(String::from_utf16_lossy(&buf[..nul_pos]), expected);
        }
    }

    #[test]
    fn formats_usage_dialog_with_hotkeys_and_mode() {
        let admin_active = build_usage_dialog_text(true, false);
        assert!(admin_active.contains("Status: Aktif"));
        assert!(admin_active.contains("Administrator"));
        assert!(admin_active.contains("Ctrl+Alt+C"));
        assert!(admin_active.contains("Ctrl+Alt+V"));
        assert!(admin_active.contains("Ctrl+Alt+Shift+V"));
        assert!(admin_active.contains("Ctrl+C / Ctrl+V"));
        assert!(admin_active.contains("agy CLI"));
        assert!(admin_active.contains("Win+V"));
        assert!(admin_active.contains("Ctrl+Shift+V"));

        let user_paused = build_usage_dialog_text(false, true);
        assert!(user_paused.contains("Status: Dijeda"));
        assert!(user_paused.contains("User biasa"));
    }

    #[test]
    fn formats_multiline_confirm_preview_with_truncation_and_overflow() {
        let single = vec!["cargo build".to_string()];
        let single_msg = format_multiline_confirm_text(&single, "pwsh.exe");
        assert!(single_msg.contains("1 baris perintah (dengan Enter) untuk `pwsh.exe`"));
        assert!(single_msg.contains("1. cargo build"));

        let long_unicode = "é".repeat(85);
        let mut lines: Vec<String> = (1..=9).map(|i| format!("cmd {i}")).collect();
        lines.push(long_unicode);
        lines[0] = "é".repeat(85);
        let multi_msg = format_multiline_confirm_text(&lines, "WindowsTerminal.exe");
        assert!(multi_msg.contains("10 baris perintah untuk `WindowsTerminal.exe`"));
        assert!(multi_msg.contains(&format!("1. {}...", "é".repeat(PREVIEW_MAX_LINE_CHARS))));
        assert!(multi_msg.contains("8. cmd 8"));
        assert!(!multi_msg.contains("9. cmd 9"));
        assert!(multi_msg.contains("... (+2 baris lainnya)"));
        assert!(multi_msg.contains("Yes    :"));
        assert!(multi_msg.contains("No     :"));
        assert!(multi_msg.contains("Cancel :"));
    }

    #[test]
    fn encodes_wide_null_string() {
        let wide = to_wide_null("OK");
        assert_eq!(wide, vec![b'O' as u16, b'K' as u16, 0]);
    }
}
