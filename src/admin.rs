use std::ffi::c_void;
use std::mem;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, MUTEX_MODIFY_STATE, OpenMutexW, OpenProcessToken,
};
use windows::core::PCWSTR;

const INSTANCE_MUTEX_NAME: &str = r"Local\clipcli_single_instance";

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum InstanceLockError {
    AlreadyRunning { likely_admin: bool },
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonStatus {
    Running { likely_admin: bool },
    NotRunning,
}

pub struct SingleInstanceGuard(HANDLE);

impl SingleInstanceGuard {
    pub fn acquire() -> Result<Self, InstanceLockError> {
        Self::acquire_named(INSTANCE_MUTEX_NAME)
    }

    fn acquire_named(name: &str) -> Result<Self, InstanceLockError> {
        let wide = to_wide_null(name);
        match unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) } {
            Ok(handle) => {
                if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                    unsafe {
                        let _ = CloseHandle(handle);
                    }
                    return Err(InstanceLockError::AlreadyRunning {
                        likely_admin: false,
                    });
                }
                Ok(Self(handle))
            }
            Err(err) => {
                if err.code() == ERROR_ACCESS_DENIED.to_hresult() {
                    Err(InstanceLockError::AlreadyRunning { likely_admin: true })
                } else {
                    Err(InstanceLockError::Failed(format!(
                        "gagal buat kunci single-instance: {err}"
                    )))
                }
            }
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn daemon_status() -> DaemonStatus {
    daemon_status_for(INSTANCE_MUTEX_NAME)
}

fn daemon_status_for(name: &str) -> DaemonStatus {
    let wide = to_wide_null(name);
    match unsafe { OpenMutexW(MUTEX_MODIFY_STATE, false, PCWSTR(wide.as_ptr())) } {
        Ok(handle) => {
            unsafe {
                let _ = CloseHandle(handle);
            }
            DaemonStatus::Running {
                likely_admin: false,
            }
        }
        Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => DaemonStatus::Running {
            likely_admin: true,
        },
        Err(_) => DaemonStatus::NotRunning,
    }
}

struct TokenHandleGuard(HANDLE);

impl Drop for TokenHandleGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn is_elevated() -> bool {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let _guard = TokenHandleGuard(token);

    let mut elevation = TOKEN_ELEVATION::default();
    let mut ret_len: u32 = 0;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast::<c_void>()),
            mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
    };
    ok.is_ok() && elevation.TokenIsElevated != 0
}

fn is_under_dir(normalized_path: &str, base_dir: &str) -> bool {
    let base = base_dir.trim_end_matches('\\');
    if normalized_path.len() <= base.len() {
        return false;
    }
    let Some((prefix, rest)) = normalized_path.split_at_checked(base.len()) else {
        return false;
    };
    prefix.eq_ignore_ascii_case(base) && rest.starts_with('\\')
}

pub fn is_safe_admin_install_path(path: &str) -> bool {
    let normalized = path.replace('/', "\\");
    let stripped = normalized.strip_prefix(r"\\?\").unwrap_or(&normalized);
    if stripped.split('\\').any(|seg| seg == "..") {
        return false;
    }
    is_under_dir(stripped, r"C:\Program Files")
        || is_under_dir(stripped, r"C:\Program Files (x86)")
}

pub fn current_exe_display() -> String {
    std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "<tidak diketahui>".into())
}

pub fn warn_if_unsafe_admin_path(elevated: bool) {
    if !elevated {
        return;
    }
    let exe = current_exe_display();
    if !is_safe_admin_install_path(&exe) {
        eprintln!(
            "[peringatan] berjalan sebagai Admin dari lokasi writable ({exe}); untuk auto-start, salin release binary ke C:\\Program Files\\clipcli\\clipcli.exe"
        );
    }
}

pub fn print_status() {
    let elevated = is_elevated();
    let exe = current_exe_display();
    let safe_path = is_safe_admin_install_path(&exe);
    let daemon = match daemon_status() {
        DaemonStatus::Running {
            likely_admin: false,
        } => "Aktif",
        DaemonStatus::Running { likely_admin: true } => "Aktif (kemungkinan Administrator)",
        DaemonStatus::NotRunning => "Tidak berjalan",
    };

    println!("Status daemon : {daemon}");
    println!(
        "Mode saat ini : {}",
        if elevated {
            "Administrator (tembus terminal Admin & biasa)"
        } else {
            "User biasa (terminal Admin butuh Run as Administrator)"
        }
    );
    println!("Lokasi binary : {exe}");
    println!(
        "Keamanan path : {}",
        if safe_path {
            "Aman (folder Program Files)"
        } else {
            "Writable (aman untuk uji manual; jangan dipakai auto-start Admin)"
        }
    );
    println!();
    println!("Pasang aman untuk mode Admin (jalankan di PowerShell Administrator):");
    println!(r#"  New-Item -ItemType Directory -Force "C:\Program Files\clipcli""#);
    println!(
        r#"  Copy-Item "C:\AI\clipcli\target\release\clipcli.exe" "C:\Program Files\clipcli\clipcli.exe" -Force"#
    );
    println!(
        r#"  Start-Process "C:\Program Files\clipcli\clipcli.exe" -ArgumentList tray -WindowStyle Hidden"#
    );
    println!();
    println!("Opsional auto-start saat login (PowerShell Administrator):");
    println!(
        r#"  schtasks /Create /TN "clipcli" /TR "\"C:\Program Files\clipcli\clipcli.exe\" tray" /SC ONLOGON /RL HIGHEST /F"#
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_program_files_paths() {
        assert!(is_safe_admin_install_path(
            r"C:\Program Files\clipcli\clipcli.exe"
        ));
        assert!(is_safe_admin_install_path(
            r"c:\program files (x86)\clipcli\clipcli.exe"
        ));
        assert!(is_safe_admin_install_path(
            r"\\?\C:\Program Files\clipcli\clipcli.exe"
        ));
    }

    #[test]
    fn rejects_writable_prefix_spoof_and_traversal_paths() {
        assert!(!is_safe_admin_install_path(
            r"C:\AI\clipcli\target\release\clipcli.exe"
        ));
        assert!(!is_safe_admin_install_path(
            r"C:\Users\ACER\Downloads\clipcli.exe"
        ));
        assert!(!is_safe_admin_install_path(
            r"C:\Program Files Evil\clipcli.exe"
        ));
        assert!(!is_safe_admin_install_path(
            r"C:\Program Files\..\AI\clipcli.exe"
        ));
        assert!(!is_safe_admin_install_path(""));
    }

    #[test]
    fn single_instance_mutex_blocks_duplicate_and_releases_on_drop() {
        let name = format!(r"Local\clipcli_test_single_instance_{}", std::process::id());
        assert_eq!(daemon_status_for(&name), DaemonStatus::NotRunning);

        let guard = SingleInstanceGuard::acquire_named(&name).expect("kunci pertama harus sukses");
        assert_eq!(
            daemon_status_for(&name),
            DaemonStatus::Running {
                likely_admin: false
            }
        );
        assert_eq!(
            SingleInstanceGuard::acquire_named(&name).err(),
            Some(InstanceLockError::AlreadyRunning {
                likely_admin: false
            })
        );

        drop(guard);
        assert_eq!(daemon_status_for(&name), DaemonStatus::NotRunning);
        let _reacquired =
            SingleInstanceGuard::acquire_named(&name).expect("harus bisa dikunci ulang");
    }
}
