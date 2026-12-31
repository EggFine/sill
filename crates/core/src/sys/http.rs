//! Synchronous HTTPS on a worker thread. The caller validates each redirect.
//! No bearer token, cookies, inherited server credentials or relaxed TLS flags.
use anyhow::{Result, ensure};
use std::{
    ffi::c_void,
    ptr,
    time::{Duration, Instant},
};
use windows::{
    Win32::Networking::WinHttp::*,
    core::{Error, PCWSTR, w},
};

struct Handle(*mut c_void);
impl Handle {
    fn own(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            return Err(Error::from_thread().into());
        }
        Ok(Self(raw))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: unique non-null WinHTTP handle, released in reverse order.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}
pub fn get(host: &str, path: &str, limit: usize) -> Result<(u32, Vec<u8>, Option<String>)> {
    let host = host.encode_utf16().chain([0]).collect::<Vec<_>>();
    let path = path.encode_utf16().chain([0]).collect::<Vec<_>>();
    let started = Instant::now();
    // SAFETY: all string parameters are NUL-terminated and live for the
    // entire synchronous request. No body, handlers or async callbacks.
    unsafe {
        let session = Handle::own(WinHttpOpen(
            w!("Sill-Update/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 6000, 10000, 15000)?;
        let connection = Handle::own(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
        let request = Handle::own(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
        )?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&(WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION).to_ne_bytes()),
        )?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(request.0, ptr::null_mut())?;
        let mut status = 0u32;
        let mut bytes = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(ptr::from_mut(&mut status).cast()),
            &mut bytes,
            ptr::null_mut(),
        )?;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let mut buffer = vec![0u16; 8192];
            let mut len = (buffer.len() * 2) as u32;
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_LOCATION,
                PCWSTR::null(),
                Some(buffer.as_mut_ptr().cast()),
                &mut len,
                ptr::null_mut(),
            )?;
            let location = String::from_utf16(&buffer[..len as usize / 2])?;
            return Ok((status, Vec::new(), Some(location)));
        }
        let mut out = Vec::new();
        if status == 200 {
            let mut block = vec![0u8; 64 * 1024];
            loop {
                ensure!(
                    started.elapsed() < Duration::from_secs(120),
                    "download timeout"
                );
                let mut n = 0;
                WinHttpReadData(
                    request.0,
                    block.as_mut_ptr().cast(),
                    block.len() as u32,
                    &mut n,
                )?;
                if n == 0 {
                    break;
                }
                ensure!(
                    out.len() + n as usize <= limit,
                    "download exceeds size limit"
                );
                out.extend_from_slice(&block[..n as usize]);
            }
        }
        Ok((status, out, None))
    }
}
