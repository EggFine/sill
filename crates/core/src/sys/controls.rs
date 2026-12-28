use super::layouts::identify;
use crate::layouts::{Identity, Window};
use anyhow::{Result, ensure};
use windows::Win32::{Foundation::HWND, System::Power::*, UI::WindowsAndMessaging::*};
pub fn foreground() -> Option<Window> {
    // SAFETY: No parameters. identify rejects Sill's own windows and invalid handles.
    identify(unsafe { GetForegroundWindow() }, true)
}
pub fn pinned(id: &Identity) -> Option<bool> {
    let h = HWND(id.hwnd as *mut _);
    if identify(h, true)?.identity != *id {
        return None;
    }
    // SAFETY: Read-only style query on a validated window. Failure is unknown.
    let style = unsafe { GetWindowLongW(h, GWL_EXSTYLE) } as u32;
    if style == 0 {
        // SAFETY: The API reports zero for both an empty style and failure.
        unsafe {
            windows::Win32::Foundation::SetLastError(windows::Win32::Foundation::WIN32_ERROR(0));
            let style = GetWindowLongW(h, GWL_EXSTYLE);
            if style == 0 && windows::Win32::Foundation::GetLastError().is_err() {
                return None;
            }
            return Some(style as u32 & WS_EX_TOPMOST.0 != 0);
        }
    }
    Some(style & WS_EX_TOPMOST.0 != 0)
}
pub fn set(id: &Identity, on: bool) -> Result<()> {
    ensure!(pinned(id) == Some(!on), "window or pin changed");
    let h = HWND(id.hwnd as *mut _);
    // SAFETY: Check identity and previous state immediately above. Only the
    // requested topmost bit changes, no move, activation or size changes.
    unsafe {
        SetWindowPos(
            h,
            Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )?;
    }
    ensure!(pinned(id) == Some(on), "application did not accept pin");
    Ok(())
}
pub fn awake(on: bool) -> bool {
    let mut flags = ES_CONTINUOUS;
    if on {
        flags |= ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED;
    }
    // SAFETY: Changes only this dedicated thread's execution state. The state
    // also expires when the thread exits, even after abnormal shutdown.
    unsafe { SetThreadExecutionState(flags).0 != 0 }
}
