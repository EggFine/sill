//! Physical pixel work areas and normal, visible, responsive app windows.
use super::process;
use crate::layouts::{Desktop, Identity, Rect, Screen, Window};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW,
    MonitorFromWindow,
};
use windows::Win32::UI::{
    HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext},
    WindowsAndMessaging::*,
};
use windows::core::BOOL;

fn physical<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    // SAFETY: only change the worker thread for the duration of this
    // operation and return it to the same DPI mode before returning.
    let old = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    ensure!(!old.0.is_null(), "per-monitor coordinates unavailable");
    let result = f();
    // SAFETY: old was returned by the matching call on this thread.
    unsafe {
        SetThreadDpiAwarenessContext(old);
    }
    result
}
fn rect(r: RECT) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        w: r.right.saturating_sub(r.left),
        h: r.bottom.saturating_sub(r.top),
    }
}
fn screen(h: HMONITOR) -> Option<Screen> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: extended struct starts with MONITORINFO, cbSize describes
    // its full size. GetMonitorInfoW initializes the device name.
    unsafe { GetMonitorInfoW(h, &mut info.monitorInfo) }
        .ok()
        .ok()?;
    let n = info.szDevice.iter().position(|&u| u == 0)?;
    let id = String::from_utf16(&info.szDevice[..n]).ok()?;
    Some(Screen {
        id,
        work: rect(info.monitorInfo.rcWork),
        primary: info.monitorInfo.dwFlags & 1 != 0,
    })
}
unsafe extern "system" fn collect_screen(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    if let Some(s) = screen(h) {
        // SAFETY: EnumDisplayMonitors synchronously receives our
        // exclusively borrowed Vec, live until enumeration finishes.
        unsafe { &mut *(data.0 as *mut Vec<Screen>) }.push(s);
    }
    BOOL(1)
}
fn describe(h: HWND) -> Option<Window> {
    let mut pid = 0;
    let mut bounds = RECT::default();
    let mut cloak = 0u32;
    let mut class = [0u16; 256];
    // SAFETY: every Win32 query accepts a transient HWND and all writable
    // buffers stay valid. Ignore disappeared, child and tool windows.
    let (screen, len) = unsafe {
        if !IsWindowVisible(h).as_bool()
            || IsIconic(h).as_bool()
            || IsZoomed(h).as_bool()
            || IsHungAppWindow(h).as_bool()
            || GetWindow(h, GW_OWNER).is_ok()
            || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
            || GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 != WS_CAPTION.0
            || GetWindowTextLengthW(h) <= 0
        {
            return None;
        }
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        DwmGetWindowAttribute(
            h,
            DWMWA_CLOAKED,
            (&mut cloak as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
        .ok()?;
        if cloak != 0 {
            return None;
        }
        GetWindowRect(h, &mut bounds).ok()?;
        (
            screen(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST))?,
            GetClassNameW(h, &mut class),
        )
    };
    if len <= 0 {
        return None;
    }
    let frame = rect(bounds);
    if !frame.valid() {
        return None;
    }
    let path = process::image_path(pid)?;
    let title = path.rsplit('\\').next()?.to_owned();
    let key = Sha256::digest(format!(
        "{}\0{}",
        path.to_lowercase(),
        String::from_utf16_lossy(&class[..len as usize])
    ))
    .into();
    let identity = Identity {
        hwnd: h.0 as usize,
        pid,
        start: process::started(pid)?,
        key,
    };
    Some(Window {
        identity,
        title,
        screen,
        frame,
    })
}
unsafe extern "system" fn collect_window(h: HWND, data: LPARAM) -> BOOL {
    if let Some(window) = describe(h) {
        // SAFETY: EnumWindows receives our exclusively borrowed Vec
        // and returns after the final callback.
        unsafe { &mut *(data.0 as *mut Vec<Window>) }.push(window);
    }
    BOOL(1)
}
pub fn scan() -> Result<Desktop> {
    physical(|| {
        let mut desktop = Desktop::default();
        // SAFETY: synchronous callbacks, typed vectors are not otherwise accessed.
        unsafe {
            EnumDisplayMonitors(
                None,
                None,
                Some(collect_screen),
                LPARAM(std::ptr::from_mut(&mut desktop.screens) as isize),
            )
            .ok()?;
            EnumWindows(
                Some(collect_window),
                LPARAM(std::ptr::from_mut(&mut desktop.windows) as isize),
            )?;
        }
        desktop
            .screens
            .sort_by_cached_key(|s| (!s.primary, s.id.clone()));
        Ok(desktop)
    })
}
pub fn belongs_to_process(id: &Identity) -> bool {
    let mut pid = 0;
    // SAFETY: a stale HWND is valid for this query, and the process
    // id output stays writable for the duration of the call.
    let tid = unsafe { GetWindowThreadProcessId(HWND(id.hwnd as *mut _), Some(&mut pid)) };
    tid != 0 && pid == id.pid && process::started(pid).is_none_or(|time| time == id.start)
}
pub fn place(before: &Window, target: Rect) -> Result<Rect> {
    physical(|| {
        let h = HWND(before.identity.hwnd as *mut _);
        ensure!(
            describe(h).as_ref() == Some(before) && target.valid(),
            "window changed since preview"
        );
        // SAFETY: revalidated the handle, owning process and original bounds.
        // No z-order change, focus change, application activation or close.
        unsafe {
            SetWindowPos(
                h,
                None,
                target.x,
                target.y,
                target.w,
                target.h,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
            )?;
        }
        let mut constrained = None;
        for _ in 0..30 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let Some(actual) = describe(h).filter(|w| w.identity == before.identity) else {
                break;
            };
            let frame = actual.frame;
            if frame == target {
                return Ok(frame);
            }
            // Some apps enforce a minimum width or height. Record the actual
            // size only for a stable result at the requested position.
            if frame.x == target.x && frame.y == target.y && frame != before.frame {
                if constrained == Some(frame) {
                    return Ok(frame);
                }
                constrained = Some(frame);
            } else {
                constrained = None;
            }
        }
        anyhow::bail!("window did not accept requested bounds")
    })
}
