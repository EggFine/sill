//! What Sill asks of Windows itself, and the only place with `unsafe`.

pub mod audio;
pub mod batch;
pub mod clipboard;
pub mod controls;
pub mod feature;
pub mod files;
pub mod hotkey;
pub mod http;
pub mod layouts;
pub mod preferences;
pub mod process;
pub mod program;
pub mod registry;
pub mod rules;
pub mod shell;

use windows::Win32::Foundation::{CloseHandle, HANDLE};

/// A handle closed when dropped.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is owned here and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
