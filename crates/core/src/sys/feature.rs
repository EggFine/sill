//! Windows' staged features.

use windows::Win32::Foundation::NTSTATUS;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

/// Whether Windows has the staged feature `id` turned on or off; `None` when
/// it leaves it to each program's default, or cannot say.
pub fn enabled(id: u32) -> Option<bool> {
    /// `RTL_FEATURE_CONFIGURATION`: bits 4 and 5 of `flags` are the state.
    #[repr(C)]
    #[derive(Default)]
    struct FeatureConfiguration {
        id: u32,
        flags: u32,
        payload: u32,
    }
    type Query =
        unsafe extern "system" fn(u32, u32, *mut u64, *mut FeatureConfiguration) -> NTSTATUS;
    /// The state in use now, over the one from the last start.
    const RUNTIME: u32 = 1;

    // SAFETY: ntdll is in every process; the export, looked up because older
    // Windows lacks it, has this signature.
    let query = unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        let export = GetProcAddress(ntdll, s!("RtlQueryFeatureConfiguration"))?;
        std::mem::transmute::<unsafe extern "system" fn() -> isize, Query>(export)
    };
    let (mut stamp, mut found) = (0, FeatureConfiguration::default());
    // SAFETY: both pointers are to locals that outlive the call.
    unsafe { query(id, RUNTIME, &mut stamp, &mut found) }
        .ok()
        .ok()?;
    match (found.flags >> 4) & 0b11 {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}
