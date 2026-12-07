mod admin;
mod clipboard;
mod copy;
mod paste;
mod tray;

use std::io::{self, Write};
use std::process::ExitCode;

fn log_info(msg: &str) {
    let _ = writeln!(io::stdout(), "{msg}");
}

fn log_err(msg: &str) {
    let _ = writeln!(io::stderr(), "{msg}");
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PasteMode {
    RejectMultiline,
    SafeSingleLine,
    AllowMultiline,
}

#[derive(Debug, PartialEq, Eq)]
enum SanitizeError {
    MultilineBlocked(usize),
}

fn sanitize_for_cli(input: &str, mode: PasteMode) -> Result<String, SanitizeError> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    // shortcut: strips Unicode control chars (C0/DEL/C1), add bidi filter if pasting untrusted code
    let clean: String = normalized
        .chars()
        .filter(|&c| c == '\t' || c == '\n' || !c.is_control())
        .collect();

    if !clean.contains('\n') {
        return Ok(clean);
    }

    match mode {
        PasteMode::RejectMultiline => {
            Err(SanitizeError::MultilineBlocked(clean.lines().count().max(1)))
        }
        PasteMode::SafeSingleLine => Ok(clean
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join(" ")),
        PasteMode::AllowMultiline => Ok(clean),
    }
}

fn extract_command_lines(input: &str) -> Vec<String> {
    let Ok(clean) = sanitize_for_cli(input, PasteMode::AllowMultiline) else {
        return Vec::new();
    };
    clean
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

fn print_hotkey_hints() {
    println!("  Ctrl+Alt+C       : copy universal (seleksi -> layar -> Ctrl+Shift+C)");
    println!("  Ctrl+Alt+V       : paste aman (multi-baris tanya eksekusi per baris / 1 baris)");
    println!("  Ctrl+Alt+Shift+V : paste cepat 1 baris tanpa Enter (aman untuk agy CLI)");
    println!(
        "  Tips agy CLI     : Ctrl+V cek media; tempel teks/riwayat (Win+V) pakai Ctrl+Shift+V / klik kanan / clipcli"
    );
}

fn print_usage() {
    println!("clipcli - helper clipboard CLI aman (Tahap 4)");
    println!();
    println!("Pemakaian:");
    println!("  clipcli [tray]   (default saat double-click)");
    println!("  clipcli watch");
    println!("  clipcli status");
    println!("  clipcli read [--single-line | --allow-multiline]");
    println!("  clipcli write <teks...>");
    println!("  clipcli help");
    println!();
    println!("Hotkey (khusus terminal):");
    print_hotkey_hints();
}

fn handle_hotkey(action: paste::HotkeyAction) {
    let target = match paste::check_foreground_terminal() {
        Ok(info) => info,
        Err(err) => {
            log_err(&format!("[skip] {err}"));
            return;
        }
    };

    if action == paste::HotkeyAction::CopyUniversal {
        match copy::copy_from_terminal(&target) {
            Ok(outcome) => match outcome.char_count {
                Some(count) => log_info(&format!(
                    "[copy] {count} karakter ({}) <- {}",
                    outcome.source.label(),
                    target.exe_name
                )),
                None => log_info(&format!(
                    "[copy] lewat {} <- {}",
                    outcome.source.label(),
                    target.exe_name
                )),
            },
            Err(err) => log_err(&format!("[skip] {err}")),
        }
        return;
    }

    let raw = match clipboard::read_text() {
        Ok(text) => text,
        Err(err) => {
            log_err(&format!("[skip] {err}"));
            return;
        }
    };

    let mode = match action {
        paste::HotkeyAction::PasteSafe => PasteMode::RejectMultiline,
        paste::HotkeyAction::PasteSingleLine => PasteMode::SafeSingleLine,
        paste::HotkeyAction::CopyUniversal => unreachable!(),
    };

    let clean = match sanitize_for_cli(&raw, mode) {
        Ok(text) => text,
        Err(SanitizeError::MultilineBlocked(_)) => {
            let lines = extract_command_lines(&raw);
            if lines.is_empty() {
                log_err("[skip] teks kosong setelah sanitasi");
                return;
            }
            if let Err(err) = paste::validate_lines_len(&lines) {
                log_err(&format!("[skip] {err}"));
                return;
            }
            if let Err(err) = paste::wait_modifiers_released() {
                log_err(&format!("[skip] {err}"));
                return;
            }
            match tray::confirm_multiline_paste(&lines, &target.exe_name) {
                tray::MultilinePasteChoice::Cancel => {
                    log_info("[batal] paste multi-baris dibatalkan");
                }
                tray::MultilinePasteChoice::PasteSingleLine => {
                    if let Err(err) = paste::restore_foreground_window(target.hwnd)
                        .and_then(|()| paste::wait_modifiers_released())
                    {
                        log_err(&format!("[skip] {err}"));
                        return;
                    }
                    match paste::send_unicode_text(&lines.join(" ")) {
                        Ok(count) => {
                            log_info(&format!("[paste] {count} karakter -> {}", target.exe_name));
                        }
                        Err(err) => log_err(&format!("[error] {err}")),
                    }
                }
                tray::MultilinePasteChoice::RunLineByLine => {
                    if let Err(err) = paste::restore_foreground_window(target.hwnd)
                        .and_then(|()| paste::wait_modifiers_released())
                    {
                        log_err(&format!("[skip] {err}"));
                        return;
                    }
                    match paste::send_command_lines(target.hwnd, &lines) {
                        Ok((line_count, char_count)) => log_info(&format!(
                            "[paste-exec] {line_count} baris ({char_count} karakter) -> {}",
                            target.exe_name
                        )),
                        Err(err) => log_err(&format!("[error] {err}")),
                    }
                }
            }
            return;
        }
    };

    if clean.is_empty() {
        log_err("[skip] teks kosong setelah sanitasi");
        return;
    }

    if let Err(err) = paste::wait_modifiers_released() {
        log_err(&format!("[skip] {err}"));
        return;
    }

    match paste::send_unicode_text(&clean) {
        Ok(count) => log_info(&format!("[paste] {count} karakter -> {}", target.exe_name)),
        Err(err) => log_err(&format!("[error] {err}")),
    }
}

fn already_running_message(likely_admin: bool) -> &'static str {
    if likely_admin {
        "clipcli sudah berjalan (kemungkinan sebagai Administrator). Cek ikon di System Tray (panah ^ di pojok kanan bawah)."
    } else {
        "clipcli sudah berjalan. Cek ikon di System Tray (panah ^ di pojok kanan bawah)."
    }
}

fn acquire_daemon_lock(show_popup: bool) -> Result<Option<admin::SingleInstanceGuard>, String> {
    match admin::SingleInstanceGuard::acquire() {
        Ok(guard) => Ok(Some(guard)),
        Err(admin::InstanceLockError::AlreadyRunning { likely_admin }) => {
            let msg = already_running_message(likely_admin);
            if show_popup {
                tray::show_info_dialog(msg);
            } else {
                log_info(msg);
            }
            Ok(None)
        }
        Err(admin::InstanceLockError::Failed(err)) => Err(err),
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    match args.first().map(String::as_str) {
        Some("help" | "--help" | "-h") => {
            print_usage();
            Ok(())
        }
        None | Some("tray") => {
            if args.len() > 1 {
                return Err("`tray` tidak menerima argumen tambahan".into());
            }
            let standalone = tray::is_standalone_console();
            let Some(_instance_lock) = acquire_daemon_lock(standalone)? else {
                return Ok(());
            };
            let elevated = admin::is_elevated();
            if !standalone {
                println!(
                    "clipcli tray aktif [{}]:",
                    if elevated { "Admin" } else { "User" }
                );
                print_hotkey_hints();
                println!("Klik kanan ikon di System Tray untuk Jeda atau Keluar.");
                admin::warn_if_unsafe_admin_path(elevated);
            }
            tray::run_tray_loop(elevated, standalone, handle_hotkey)
        }
        Some("watch") => {
            if args.len() > 1 {
                return Err("`watch` tidak menerima argumen tambahan".into());
            }
            let Some(_instance_lock) = acquire_daemon_lock(false)? else {
                return Ok(());
            };
            let elevated = admin::is_elevated();
            println!(
                "clipcli watch aktif [{}]:",
                if elevated { "Admin" } else { "User" }
            );
            print_hotkey_hints();
            println!("  Ctrl+C           : berhenti");
            admin::warn_if_unsafe_admin_path(elevated);
            paste::run_watch_loop(handle_hotkey)
        }
        Some("status") => {
            if args.len() > 1 {
                return Err("`status` tidak menerima argumen tambahan".into());
            }
            admin::print_status();
            Ok(())
        }
        Some("read") => {
            if args.len() > 2 {
                return Err("terlalu banyak argumen untuk `read`".into());
            }
            let mode = match args.get(1).map(String::as_str) {
                None => PasteMode::RejectMultiline,
                Some("--single-line") => PasteMode::SafeSingleLine,
                Some("--allow-multiline") => PasteMode::AllowMultiline,
                Some(flag) => return Err(format!("flag tidak dikenal: {flag}")),
            };
            let raw = clipboard::read_text()?;
            match sanitize_for_cli(&raw, mode) {
                Ok(clean) => {
                    println!("{clean}");
                    Ok(())
                }
                Err(SanitizeError::MultilineBlocked(lines)) => Err(format!(
                    "clipboard berisi {lines} baris / newline; pakai `--single-line` atau `--allow-multiline`"
                )),
            }
        }
        Some("write") => {
            if args.len() < 2 {
                return Err("masukkan teks setelah `write`".into());
            }
            let text = args[1..].join(" ");
            clipboard::write_text(&text)?;
            println!("Tersalin ke clipboard ({} karakter).", text.chars().count());
            Ok(())
        }
        Some(cmd) => Err(format!("perintah tidak dikenal: {cmd} (coba `clipcli help`)")),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            log_err(&format!("Error: {err}"));
            if tray::is_standalone_console() {
                tray::show_error_dialog(&err);
            }
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_normal_single_line() {
        assert_eq!(
            sanitize_for_cli("cargo run --release", PasteMode::RejectMultiline),
            Ok("cargo run --release".into())
        );
    }

    #[test]
    fn strips_control_and_escape_chars() {
        let raw = "echo \x1b[31mhi\x07\x00\u{009B}";
        assert_eq!(
            sanitize_for_cli(raw, PasteMode::RejectMultiline),
            Ok("echo [31mhi".into())
        );
    }

    #[test]
    fn blocks_multiline_and_trailing_newline_by_default() {
        assert_eq!(
            sanitize_for_cli("echo hi\nrm -rf /", PasteMode::RejectMultiline),
            Err(SanitizeError::MultilineBlocked(2))
        );
        assert_eq!(
            sanitize_for_cli("echo pwned\r\n", PasteMode::RejectMultiline),
            Err(SanitizeError::MultilineBlocked(1))
        );
    }

    #[test]
    fn collapses_multiline_in_single_line_mode() {
        assert_eq!(
            sanitize_for_cli("  baris 1 \r\n\r\n  baris 2  ", PasteMode::SafeSingleLine),
            Ok("baris 1 baris 2".into())
        );
    }

    #[test]
    fn normalizes_crlf_in_allow_multiline_mode() {
        assert_eq!(
            sanitize_for_cli("satu\r\ndua\rtiga", PasteMode::AllowMultiline),
            Ok("satu\ndua\ntiga".into())
        );
    }

    #[test]
    fn extracts_trimmed_non_empty_command_lines_and_strips_controls() {
        let raw = "  Stop-Process -Name clipcli -Force -ErrorAction SilentlyContinue\r\n\
                   \r\n\
                       Get-Process clipcli -ErrorAction SilentlyContinue  \r\n\
                       cd C:\\AI\\clipcli\x1b[0m\n\
                       cargo build --release --offline\x07\r\n   ";
        assert_eq!(
            extract_command_lines(raw),
            vec![
                "Stop-Process -Name clipcli -Force -ErrorAction SilentlyContinue",
                "Get-Process clipcli -ErrorAction SilentlyContinue",
                "cd C:\\AI\\clipcli[0m",
                "cargo build --release --offline",
            ]
        );
        assert!(extract_command_lines("  \r\n \t \n  ").is_empty());
    }
}
