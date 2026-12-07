use std::ffi::c_void;
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::core::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextRangeArray, TreeScope_Subtree, UIA_IsTextPatternAvailablePropertyId,
    UIA_TextPatternId,
};

use crate::clipboard;
use crate::paste::{self, ForegroundTerminal};

const FALLBACK_POLL_TIMEOUT_MS: u64 = 250;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopySource {
    Selection,
    VisibleScreen,
    FallbackShortcut,
}

impl CopySource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Selection => "seleksi",
            Self::VisibleScreen => "layar",
            Self::FallbackShortcut => "Ctrl+Shift+C",
        }
    }
}

pub struct CopyOutcome {
    pub char_count: Option<usize>,
    pub source: CopySource,
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!("gagal inisialisasi COM ({hr:?})"))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn join_ranges(parts: &[String]) -> String {
    let mut combined = String::new();
    for part in parts {
        if part.is_empty() {
            continue;
        }
        if !combined.is_empty() && !combined.ends_with(['\n', '\r']) {
            combined.push('\n');
        }
        combined.push_str(part);
    }
    combined
}

pub fn clean_terminal_text(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let filtered: String = normalized
        .chars()
        .filter(|&c| c == '\t' || c == '\n' || !c.is_control())
        .collect();

    let lines: Vec<&str> = filtered.lines().map(str::trim_end).collect();
    let start = match lines.iter().position(|line| !line.is_empty()) {
        Some(idx) => idx,
        None => return String::new(),
    };
    let end = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .unwrap_or(start);

    lines[start..=end].join("\n")
}

fn extract_ranges_text(ranges: &IUIAutomationTextRangeArray) -> Result<String, String> {
    let len = unsafe { ranges.Length() }.map_err(|e| format!("UIA Length gagal: {e}"))?;
    let mut parts = Vec::new();
    for i in 0..len {
        let range =
            unsafe { ranges.GetElement(i) }.map_err(|e| format!("UIA GetElement gagal: {e}"))?;
        let text = unsafe { range.GetText(-1) }
            .map_err(|e| format!("UIA GetText gagal: {e}"))?
            .to_string();
        if !text.is_empty() {
            parts.push(text);
        }
    }
    Ok(join_ranges(&parts))
}

fn text_pattern_of(element: &IUIAutomationElement) -> Option<IUIAutomationTextPattern> {
    unsafe { element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }.ok()
}

fn find_text_pattern(
    automation: &IUIAutomation,
    hwnd: *mut c_void,
    pid: u32,
) -> Option<IUIAutomationTextPattern> {
    if let Ok(focused) = unsafe { automation.GetFocusedElement() }
        && unsafe { focused.CurrentProcessId() }.ok() == Some(pid as i32)
        && let Some(pattern) = text_pattern_of(&focused)
    {
        return Some(pattern);
    }

    let root = unsafe { automation.ElementFromHandle(HWND(hwnd)) }.ok()?;
    if let Some(pattern) = text_pattern_of(&root) {
        return Some(pattern);
    }

    let cond = unsafe {
        automation.CreatePropertyCondition(
            UIA_IsTextPatternAvailablePropertyId,
            &VARIANT::from(true),
        )
    }
    .ok()?;
    let child = unsafe { root.FindFirst(TreeScope_Subtree, &cond) }.ok()?;
    text_pattern_of(&child)
}

fn read_terminal_text_uia(
    hwnd: *mut c_void,
    pid: u32,
) -> Result<Option<(String, CopySource)>, String> {
    let _com = ComGuard::init()?;
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("gagal buat CUIAutomation: {e}"))?;

    let Some(pattern) = find_text_pattern(&automation, hwnd, pid) else {
        return Ok(None);
    };

    if let Ok(selection) = unsafe { pattern.GetSelection() }
        && let Ok(raw) = extract_ranges_text(&selection)
    {
        let cleaned = clean_terminal_text(&raw);
        if !cleaned.is_empty() {
            return Ok(Some((cleaned, CopySource::Selection)));
        }
    }

    if let Ok(visible) = unsafe { pattern.GetVisibleRanges() }
        && let Ok(raw) = extract_ranges_text(&visible)
    {
        let cleaned = clean_terminal_text(&raw);
        if !cleaned.is_empty() {
            return Ok(Some((cleaned, CopySource::VisibleScreen)));
        }
    }

    Ok(None)
}

pub fn copy_from_terminal(target: &ForegroundTerminal) -> Result<CopyOutcome, String> {
    // shortcut: falls back to Ctrl+Shift+C when UIA returns no text (e.g. VS Code without accessibility mode)
    if let Ok(Some((text, source))) = read_terminal_text_uia(target.hwnd, target.pid) {
        clipboard::write_text(&text)?;
        return Ok(CopyOutcome {
            char_count: Some(text.chars().count()),
            source,
        });
    }

    let before = clipboard::sequence_number();
    paste::wait_modifiers_released()?;
    paste::send_ctrl_shift_c()?;

    let deadline = Instant::now() + Duration::from_millis(FALLBACK_POLL_TIMEOUT_MS);
    while Instant::now() < deadline {
        if clipboard::sequence_number() != before {
            return Ok(CopyOutcome {
                char_count: None,
                source: CopySource::FallbackShortcut,
            });
        }
        thread::sleep(Duration::from_millis(15));
    }

    Err(
        "tidak ada teks yang bisa disalin (di VS Code, blok teks dulu atau aktifkan accessibility mode)"
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_right_padding_and_outer_blank_lines_preserving_indent() {
        let raw = "   \r\n  fn main() {   \r\n\r\n    println!(\"hi\");   \r\n  }   \r\n   \r\n";
        assert_eq!(
            clean_terminal_text(raw),
            "  fn main() {\n\n    println!(\"hi\");\n  }"
        );
    }

    #[test]
    fn returns_empty_for_whitespace_only_screen() {
        assert_eq!(clean_terminal_text("   \r\n\t \n  "), "");
    }

    #[test]
    fn strips_control_chars_from_terminal_text() {
        assert_eq!(
            clean_terminal_text("ok \x1b[32mgreen\x07\u{009B}   "),
            "ok [32mgreen"
        );
    }

    #[test]
    fn joins_ranges_without_doubling_existing_newlines() {
        let with_nl = vec!["baris 1\r\n".into(), "baris 2\r\n".into()];
        assert_eq!(join_ranges(&with_nl), "baris 1\r\nbaris 2\r\n");

        let without_nl = vec!["bagian A".into(), "bagian B".into()];
        assert_eq!(join_ranges(&without_nl), "bagian A\nbagian B");
    }
}
