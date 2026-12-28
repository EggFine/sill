//! Read bounded CF_UNICODETEXT only after explicit consent. Unknown owners and
//! formats requesting exclusion from Windows history are not read.
use super::process;
use crate::clipboard::Policy;
use windows::{
    Win32::{
        Foundation::{HGLOBAL, HWND, LPARAM, WPARAM},
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
        UI::{Controls::EM_REPLACESEL, WindowsAndMessaging::*},
    },
    core::w,
};
pub fn sequence() -> u32 {
    // SAFETY: no arguments, does not open or read clipboard data.
    unsafe { GetClipboardSequenceNumber() }
}
struct Open;
impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this thread opened it and owns exactly this guard.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
fn permitted(h: HWND, p: &Policy) -> bool {
    let mut pid = 0;
    // SAFETY: process-id out parameter is live for the duration of this call.
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    pid != 0
        && pid != std::process::id()
        && process::image_path(pid)
            .and_then(|s| s.rsplit('\\').next().map(|n| p.allows(n)))
            .unwrap_or(false)
}
pub fn read(seq: u32, p: &Policy) -> Option<String> {
    if seq == 0 || sequence() != seq {
        return None;
    }
    // SAFETY: the guard closes the clipboard on every return. The locked
    // global memory is read only within GlobalSize, up to the first UTF-16
    // terminator. Copy to owned memory before unlocking it on this thread.
    unsafe {
        OpenClipboard(None).ok()?;
        let _open = Open;
        if sequence() != seq || !permitted(GetClipboardOwner().ok()?, p) {
            return None;
        }
        for name in [
            w!("ExcludeClipboardContentFromMonitorProcessing"),
            w!("CanIncludeInClipboardHistory"),
            w!("CanUploadToCloudClipboard"),
            w!("Clipboard Viewer Ignore"),
            w!("DisableClipboardHistory"),
        ] {
            let id = RegisterClipboardFormatW(name);
            if id == 0 || IsClipboardFormatAvailable(id).is_ok() {
                return None;
            }
        }
        let fmt = u32::from(CF_UNICODETEXT.0);
        IsClipboardFormatAvailable(fmt).ok()?;
        let mem = HGLOBAL(GetClipboardData(fmt).ok()?.0);
        let bytes = GlobalSize(mem);
        if !(2..=65538).contains(&bytes) {
            return None;
        }
        let ptr = GlobalLock(mem).cast::<u16>();
        if ptr.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(ptr, bytes / 2);
        let text = data
            .iter()
            .position(|&c| c == 0)
            .and_then(|n| String::from_utf16(&data[..n]).ok());
        let _ = GlobalUnlock(mem);
        text.filter(|s| s.len() <= 32768 && sequence() == seq)
    }
}
fn editing(p: &Policy) -> Option<HWND> {
    let mut g = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    let mut name = [0u16; 64];
    // SAFETY: all buffers are sized, supplied by us and live throughout these queries.
    unsafe {
        GetGUIThreadInfo(0, &mut g).ok()?;
        if g.hwndActive != GetForegroundWindow() || !permitted(g.hwndFocus, p) {
            return None;
        }
        let n = GetClassNameW(g.hwndFocus, &mut name);
        if n <= 0 {
            return None;
        }
        let class = String::from_utf16(&name[..n as usize])
            .ok()?
            .to_ascii_lowercase();
        if !matches!(
            class.as_str(),
            "edit" | "richedit" | "richedit20w" | "richedit50w" | "richeditd2d" | "richeditd2dpt"
        ) || GetWindowLongW(g.hwndFocus, GWL_STYLE) & (ES_PASSWORD | ES_READONLY) != 0
        {
            return None;
        }
        Some(g.hwndFocus)
    }
}
/// User-requested plain paste. Windows marshals this system message to a
/// native text control. No simulated input, no clipboard replacement.
pub fn paste(p: &Policy) -> bool {
    let Some(target) = editing(p) else {
        return false;
    };
    let seq = sequence();
    let Some(text) = read(seq, p) else {
        return false;
    };
    let buffer = text.encode_utf16().chain([0]).collect::<Vec<_>>();
    if text.is_empty() || editing(p) != Some(target) || sequence() != seq {
        return false;
    }
    // SAFETY: EM_REPLACESEL is a synchronous system message. The terminated
    // buffer remains alive until return. TRUE requests an undoable edit.
    unsafe {
        SendMessageTimeoutW(
            target,
            EM_REPLACESEL,
            WPARAM(1),
            LPARAM(buffer.as_ptr() as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK,
            750,
            None,
        )
        .0 != 0
    }
}
