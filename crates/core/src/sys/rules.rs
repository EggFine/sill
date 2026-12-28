use std::collections::BTreeSet;
use windows::Win32::{
    Foundation::{HWND, LPARAM},
    System::SystemInformation::GetLocalTime,
    UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
};
use windows::core::BOOL;
pub fn minute() -> u16 {
    // SAFETY: Win32 returns a local time snapshot by value.
    let t = unsafe { GetLocalTime() };
    t.wHour * 60 + t.wMinute
}
unsafe extern "system" fn collect(w: HWND, arg: LPARAM) -> BOOL {
    // SAFETY: EnumWindows is synchronous. arg points to our live, exclusive set.
    unsafe {
        if IsWindowVisible(w).as_bool() {
            let mut pid = 0;
            GetWindowThreadProcessId(w, Some(&mut pid));
            if pid != 0 && pid != std::process::id() {
                (*(arg.0 as *mut BTreeSet<u32>)).insert(pid);
            }
        }
    }
    BOOL(1)
}
/// Return only configured executables. No paths, titles or activity history.
pub fn visible(wanted: &[String]) -> Option<Vec<String>> {
    if wanted.is_empty() {
        return Some(Vec::new());
    }
    let mut pids = BTreeSet::<u32>::new();
    // SAFETY: exclusive, nonescaping pointer to a local set during this call.
    unsafe {
        EnumWindows(
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut pids) as isize),
        )
        .ok()?;
    }
    Some(
        pids.into_iter()
            .filter_map(super::process::image_name)
            .map(|s| s.to_lowercase())
            .filter(|name| wanted.contains(name))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
    )
}
