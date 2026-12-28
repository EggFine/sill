use super::Owned;
use anyhow::{Result, ensure};
use std::path::Path;
use windows::{
    Win32::{
        Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0},
        Storage::FileSystem::MoveFileW,
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    core::{HSTRING, w},
};
pub fn rename(a: &Path, b: &Path) -> Result<()> {
    // SAFETY: both buffers are valid for this call. MoveFileW never
    // replaces an existing destination, including concurrent creation.
    unsafe {
        MoveFileW(&HSTRING::from(a), &HSTRING::from(b))?;
    }
    Ok(())
}
pub struct Guard(Owned);
impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: guard exists only after successful acquisition on this thread.
        unsafe {
            let _ = ReleaseMutex(self.0.0);
        }
    }
}
pub fn lock() -> Result<Guard> {
    // SAFETY: own the returned handle and only release after acquiring.
    let h = Owned(unsafe { CreateMutexW(None, false, w!("Local\\EggFine.Sill.Rename"))? });
    // SAFETY: the mutex handle is live and owned by h.
    let status = unsafe { WaitForSingleObject(h.0, 0) };
    ensure!(
        matches!(status, WAIT_OBJECT_0 | WAIT_ABANDONED),
        "another file operation is active"
    );
    Ok(Guard(h))
}
