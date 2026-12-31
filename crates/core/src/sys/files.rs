//! Ask Restart Manager about a bounded set of files. Never stop or restart its holders.
use crate::files::Holder;
use anyhow::{Result, bail, ensure};
use windows::Win32::{Foundation::ERROR_MORE_DATA, System::RestartManager::*};
use windows::core::{PCWSTR, PWSTR};

struct Session(u32);
impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: this handle came from RmStartSession and is ended once.
        let _ = unsafe { RmEndSession(self.0) };
    }
}
pub fn holders(paths: &[String]) -> Result<Vec<Holder>> {
    let mut session = 0;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    // SAFETY: writable session and documented key capacity including NUL.
    unsafe { RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr())) }.ok()?;
    let session = Session(session);
    ensure!(!paths.is_empty() && paths.len() <= 64, "invalid file batch");
    let buffers: Vec<Vec<u16>> = paths
        .iter()
        .map(|path| path.encode_utf16().chain([0]).collect())
        .collect();
    let names: Vec<_> = buffers.iter().map(|text| PCWSTR(text.as_ptr())).collect();
    // SAFETY: the NUL-terminated path buffers and the pointer array
    // remain live and unchanged until the registration call returns.
    unsafe { RmRegisterResources(session.0, Some(&names), None, None) }.ok()?;
    let mut rows = Vec::<RM_PROCESS_INFO>::new();
    for _ in 0..5 {
        let (mut needed, mut reason, mut count) = (0, 0, rows.len() as u32);
        let ptr = (!rows.is_empty()).then_some(rows.as_mut_ptr());
        // SAFETY: count is exactly the writable capacity supplied, or zero
        // for the initial sizing call. Never consume rows on an error.
        let result = unsafe { RmGetList(session.0, &mut needed, &mut count, ptr, &mut reason) };
        if result == ERROR_MORE_DATA {
            ensure!((1..=4096).contains(&needed), "unexpected holder count");
            rows.resize(needed as usize, RM_PROCESS_INFO::default());
            continue;
        }
        result.ok()?;
        ensure!(
            count as usize <= rows.len() && (count > 0 || reason == 0),
            "incomplete Restart Manager response ({reason})"
        );
        rows.truncate(count as usize);
        let mut found: Vec<_> = rows
            .into_iter()
            .map(|row| {
                let len = row
                    .strAppName
                    .iter()
                    .position(|&v| v == 0)
                    .unwrap_or(row.strAppName.len());
                let pid = row.Process.dwProcessId;
                let name = if len > 0 {
                    String::from_utf16_lossy(&row.strAppName[..len])
                } else {
                    super::process::image_name(pid).unwrap_or_default()
                };
                Holder { pid, name }
            })
            .collect();
        found.sort_by_key(|r| r.pid);
        found.dedup_by_key(|r| r.pid);
        return Ok(found);
    }
    bail!("holder list kept changing")
}
