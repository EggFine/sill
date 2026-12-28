//! Processes and what they may do: elevation, privileges, exit codes.

use std::ffi::c_void;

use anyhow::{Context as _, Error, Result};
use windows::Win32::Foundation::{
    E_FAIL, ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE,
    HLOCAL, LUID, LocalFree,
};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{
    AdjustTokenPrivileges, CheckTokenMembership, CreateWellKnownSid, GetSidSubAuthority,
    GetSidSubAuthorityCount, GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, PSID,
    SE_PRIVILEGE_ENABLED, SECURITY_MAX_SID_SIZE, TOKEN_ADJUST_PRIVILEGES, TOKEN_MANDATORY_LABEL,
    TOKEN_PRIVILEGES, TOKEN_PRIVILEGES_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenIntegrityLevel,
    TokenUser, WinBuiltinAdministratorsSid,
};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::SystemServices::SECURITY_MANDATORY_HIGH_RID;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{BOOL, HRESULT, HSTRING, PCWSTR, PWSTR, w};

use super::Owned;

/// Whether this process has administrator rights: whether the group counts
/// in its token. `TokenElevation` says yes for a restricted token as well,
/// where the group is there only to be denied.
pub fn elevated() -> Result<bool> {
    let mut sid = [0u64; SECURITY_MAX_SID_SIZE.div_ceil(8) as usize];
    let mut length = size_of_val(&sid) as u32;
    let sid = PSID(sid.as_mut_ptr().cast::<c_void>());
    let mut member = BOOL::default();
    // SAFETY: the buffer holds any SID, is aligned for one and outlives both
    // calls; without a token the second asks about this thread's own.
    unsafe {
        CreateWellKnownSid(WinBuiltinAdministratorsSid, None, Some(sid), &mut length)
            .context("name the Administrators group")?;
        CheckTokenMembership(None, sid, &mut member)
    }
    .context("look for administrator rights")?;
    Ok(member.as_bool())
}

/// Whether the process `pid` runs above the user's normal rights.
pub fn runs_elevated(pid: u32) -> Result<bool> {
    match token_of(pid)? {
        Some(token) => Ok(integrity_level(&token)? >= SECURITY_MANDATORY_HIGH_RID as u32),
        // Only a process above this one keeps its token from the same user.
        None => Ok(true),
    }
}

/// The token of the process `pid`; `None` when it is kept from this one.
fn token_of(pid: u32) -> Result<Option<Owned>> {
    // SAFETY: the handle is owned by `Owned`, which closes it.
    let process = Owned(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .with_context(|| format!("open process {pid}"))?,
    );
    let mut token = HANDLE::default();
    // SAFETY: `process` is open, and `token` is written only on success.
    match unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) } {
        Ok(()) => Ok(Some(Owned(token))),
        Err(err) if err.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(None),
        Err(err) => Err(err).with_context(|| format!("open the token of process {pid}")),
    }
}

/// The SID of the account the process `pid` runs as, as the registry names
/// it; this program's own without a `pid`, or when it may not look.
pub fn account(pid: Option<u32>) -> Result<String> {
    let token = match pid.map(token_of).transpose()?.flatten() {
        Some(token) => token,
        None => own_token(TOKEN_QUERY.0)?,
    };
    // Room for the struct and the SID it points at; u64 keeps it aligned.
    let mut buffer = [0u64; 32];
    let mut length = 0;
    let mut text = PWSTR::null();
    // SAFETY: the buffer is as large as said and aligned for the struct,
    // whose SID the system puts in the same buffer; the text is freed once,
    // after its last use.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            size_of_val(&buffer) as u32,
            &mut length,
        )
        .context("read a process's account")?;
        let sid = (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        ConvertSidToStringSidW(sid, &mut text).context("name an account")?;
        let sid = text.to_string();
        LocalFree(Some(HLOCAL(text.as_ptr().cast())));
        Ok(sid?)
    }
}

fn integrity_level(token: &Owned) -> Result<u32> {
    // Room for the label and the SID it points at; u64 keeps it aligned.
    let mut buffer = [0u64; 32];
    let mut length = 0;
    // SAFETY: the buffer is as large as said and aligned for the label,
    // whose SID the system puts in the same buffer.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            size_of_val(&buffer) as u32,
            &mut length,
        )
        .context("read an integrity level")?;
        let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).saturating_sub(1);
        Ok(*GetSidSubAuthority(sid, last))
    }
}

fn own_token(access: u32) -> Result<Owned> {
    let mut token = HANDLE::default();
    // SAFETY: `token` is written only on success, and owned from then on.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            windows::Win32::Security::TOKEN_ACCESS_MASK(access),
            &mut token,
        )
    }
    .context("open this program's token")?;
    Ok(Owned(token))
}

/// Runs `work` with the privileges `names` on, and turns them off after.
pub fn with_privileges<T>(names: &[PCWSTR], work: impl FnOnce() -> Result<T>) -> Result<T> {
    let token = own_token(TOKEN_ADJUST_PRIVILEGES.0 | TOKEN_QUERY.0)?;
    let turn = |on: bool| -> Result<()> {
        for name in names {
            let mut luid = LUID::default();
            // SAFETY: the name is a constant, and `luid` outlives the call.
            unsafe { LookupPrivilegeValueW(None, *name, &mut luid) }
                .context("look up a privilege")?;
            let wanted = TOKEN_PRIVILEGES {
                PrivilegeCount: 1,
                Privileges: [LUID_AND_ATTRIBUTES {
                    Luid: luid,
                    Attributes: if on {
                        SE_PRIVILEGE_ENABLED
                    } else {
                        TOKEN_PRIVILEGES_ATTRIBUTES(0)
                    },
                }],
            };
            // SAFETY: the token is open for this, and `wanted` holds the one
            // privilege it counts. The last error is read right after.
            let code = unsafe {
                AdjustTokenPrivileges(token.0, false, Some(&wanted), 0, None, None)
                    .context("turn a privilege on or off")?;
                GetLastError()
            };
            // The call succeeds even when the token has no such privilege.
            if code == ERROR_NOT_ALL_ASSIGNED {
                return Err(code.to_hresult().ok().unwrap_err())
                    .context("this program may not restore backups");
            }
        }
        Ok(())
    };
    turn(true)?;
    let done = work();
    turn(false).and(done)
}

/// Runs this program again as administrator with `parameters`, and waits for
/// it to end: its exit code, or `None` when the user declined.
pub fn run_elevated(parameters: &str) -> Result<Option<i32>> {
    let program = std::env::current_exe().context("find this program's file")?;
    let (program, parameters) = (HSTRING::from(program.as_path()), HSTRING::from(parameters));
    on_com_thread(move || {
        let mut launch = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        // SAFETY: the strings outlive the call, and the size is the struct's.
        match unsafe { ShellExecuteExW(&mut launch) } {
            Ok(()) => {}
            Err(err) if err.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            Err(err) => return Err(err).context("ask for administrator rights"),
        }
        let process = Owned(launch.hProcess);
        let mut code = 0;
        // SAFETY: the process handle is open until `process` is dropped.
        unsafe {
            WaitForSingleObject(process.0, INFINITE);
            GetExitCodeProcess(process.0, &mut code)
        }
        .context("wait for the elevated program")?;
        Ok(Some(code as i32))
    })
}

/// The exit code that says what `err` was: Windows' own code where it has one.
pub fn error_code(err: &Error) -> i32 {
    err.downcast_ref::<windows::core::Error>()
        .map_or(E_FAIL.0, |err| err.code().0)
}

/// What [`error_code`] said.
pub fn error_from_code(code: i32) -> Error {
    windows::core::Error::from_hresult(HRESULT(code)).into()
}

/// Runs `work` on a thread of its own with COM set up for the shell, which
/// wants an apartment the pool's threads do not have.
pub fn on_com_thread<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    let run = move || {
        // SAFETY: a new thread, which has no other apartment; undone below.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .context("set up COM")?;
        let done = work();
        // SAFETY: undoes the one above, after `work` let go of its objects.
        unsafe { CoUninitialize() };
        done
    };
    std::thread::scope(|scope| match scope.spawn(run).join() {
        Ok(done) => done,
        Err(panic) => std::panic::resume_unwind(panic),
    })
}
pub fn image_name(pid: u32) -> Option<String> {
    image_path(pid)?.rsplit('\\').next().map(str::to_owned)
}
pub fn image_path(pid: u32) -> Option<String> {
    use windows::Win32::System::Threading::{PROCESS_NAME_WIN32, QueryFullProcessImageNameW};
    let mut text = vec![0u16; 32768];
    let mut n = text.len() as u32;
    // SAFETY: request limited query access only, keep the owned process
    // handle and the sized path buffer alive for the entire query.
    unsafe {
        let h = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, PWSTR(text.as_mut_ptr()), &mut n)
            .ok()?;
    }
    String::from_utf16(&text[..n as usize]).ok()
}

pub fn started(pid: u32) -> Option<u64> {
    use windows::Win32::{Foundation::FILETIME, System::Threading::GetProcessTimes};
    let [mut start, mut end, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the process is open only for a time query, all four
    // writable FILETIME values stay alive through the call.
    unsafe {
        let h = Owned(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        GetProcessTimes(h.0, &mut start, &mut end, &mut kernel, &mut user).ok()?;
    }
    Some((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
}
