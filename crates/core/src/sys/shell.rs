//! Explorer: its processes, its folder windows, and ending it.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree, IServiceProvider,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
    WaitForSingleObject,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    IFolderView, IPersistFolder2, IShellBrowser, IShellWindows, SHGetNameFromIDList,
    SID_STopLevelBrowser, SIGDN_DESKTOPABSOLUTEPARSING, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetShellWindow, GetWindowThreadProcessId, HWND_BROADCAST, IsWindowVisible,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};
use windows::core::{Interface as _, PCWSTR, w};

use super::Owned;

/// The process that shows the desktop; `None` when there is none.
pub fn desktop_process() -> Option<u32> {
    let mut pid = 0;
    // SAFETY: a null window gives no process id, which is checked below.
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// Every Explorer process of this sign-in session.
pub fn explorer_processes() -> Result<Vec<u32>> {
    // SAFETY: reads this process's own id.
    let session = session_of(unsafe { GetCurrentProcessId() })?;
    // SAFETY: the snapshot is owned by `Owned`, which closes it.
    let snapshot = Owned(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.context("list the processes")?,
    );
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: the entry carries its own size, as both calls require.
    let mut next = unsafe { Process32FirstW(snapshot.0, &mut entry) };
    while next.is_ok() {
        let end = entry.szExeFile.iter().position(|unit| *unit == 0);
        let name = String::from_utf16_lossy(&entry.szExeFile[..end.unwrap_or(0)]);
        if name.eq_ignore_ascii_case("explorer.exe")
            && session_of(entry.th32ProcessID).is_ok_and(|its| its == session)
        {
            found.push(entry.th32ProcessID);
        }
        // SAFETY: as above.
        next = unsafe { Process32NextW(snapshot.0, &mut entry) };
    }
    match next {
        Err(err) if err.code() != ERROR_NO_MORE_FILES.to_hresult() => {
            Err(err).context("list the processes")
        }
        _ => Ok(found),
    }
}

fn session_of(pid: u32) -> Result<u32> {
    let mut session = 0;
    // SAFETY: `session` outlives the call.
    unsafe { ProcessIdToSessionId(pid, &mut session) }.context("find a process's session")?;
    Ok(session)
}

/// Ends the process `pid` and waits until it is gone.
pub fn end_process(pid: u32) -> Result<()> {
    // SAFETY: the handle is owned by `Owned`, which closes it.
    let process = Owned(
        unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) }
            .with_context(|| format!("open process {pid} to end it"))?,
    );
    // SAFETY: the handle is open for both. A code other than 0 has Windows
    // start the desktop's Explorer again by itself.
    let waited = unsafe {
        TerminateProcess(process.0, 1).with_context(|| format!("end process {pid}"))?;
        WaitForSingleObject(process.0, 5_000)
    };
    if waited != WAIT_OBJECT_0 {
        bail!("process {pid} did not end");
    }
    Ok(())
}

/// Waits for a desktop shown by none of `old`: whether it came in time.
pub fn wait_for_desktop(old: &[u32], timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if desktop_process().is_some_and(|pid| !old.contains(&pid)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// The folders open in Explorer's windows, a tab each, by the names the shell
/// opens them by: paths, or `::{…}` for places such as This PC. Runs on a
/// thread with COM ([`super::process::on_com_thread`]).
pub fn open_folders() -> Result<Vec<String>> {
    // SAFETY: COM calls on interfaces this thread made and keeps to itself.
    let (windows, count) = unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)
            .context("ask Explorer for its windows")?;
        let count = windows.Count().context("count Explorer's windows")?;
        (windows, count)
    };
    // One that closes meanwhile, or shows no folder, is left out.
    Ok((0..count)
        .filter_map(|ix| folder_of(&windows, ix).ok())
        .collect())
}

fn folder_of(windows: &IShellWindows, ix: i32) -> windows::core::Result<String> {
    // SAFETY: as in `open_folders`; the shell's allocations are freed once,
    // after their last use.
    unsafe {
        let browser: IShellBrowser = windows
            .Item(&VARIANT::from(ix))?
            .cast::<IServiceProvider>()?
            .QueryService(&SID_STopLevelBrowser)?;
        let view: IFolderView = browser.QueryActiveShellView()?.cast()?;
        let folder: IPersistFolder2 = view.GetFolder()?;
        let id = folder.GetCurFolder()?;
        let name = SHGetNameFromIDList(id, SIGDN_DESKTOPABSOLUTEPARSING);
        CoTaskMemFree(Some(id.cast_const().cast()));
        let name = name?;
        let text = name.to_string();
        CoTaskMemFree(Some(name.as_ptr().cast_const().cast()));
        Ok(text?)
    }
}

/// Whether Explorer shows the progress of copying, moving or deleting files.
pub fn file_operation_running() -> bool {
    let class = w!("OperationStatusWindow");
    // SAFETY: only looks a window up; the class name is a constant.
    let next = |after| unsafe { FindWindowExW(None, after, class, PCWSTR::null()) };
    let mut after = None;
    while let Ok(window) = next(after) {
        // SAFETY: a window that closed meanwhile is simply not visible.
        if unsafe { IsWindowVisible(window) }.as_bool() {
            return true;
        }
        after = Some(window);
    }
    false
}

/// Tells the programs that are running that policies changed: Explorer keeps
/// the ones it has read until it hears so.
pub fn policies_changed() {
    settings_changed(w!("Policy"));
}

/// Ask existing Explorer windows to reload their view preferences. New
/// windows pick up the saved launch destination when they open.
pub fn folders_changed() {
    settings_changed(w!("ShellState"));
}

fn settings_changed(section: PCWSTR) {
    // SAFETY: the text is a constant and outlives the call, which passes
    // over windows that hang.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(section.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1_000,
            None,
        )
    };
}

/// `C:\Windows\System32`, from Windows rather than from the environment,
/// which the user can change.
pub fn system_directory() -> PathBuf {
    // SAFETY: the call fills at most the buffer it is given.
    directory(|buffer| unsafe { GetSystemDirectoryW(Some(buffer)) })
}

/// `C:\Windows`, as [`system_directory`].
pub fn windows_directory() -> PathBuf {
    // SAFETY: the call fills at most the buffer it is given.
    directory(|buffer| unsafe { GetWindowsDirectoryW(Some(buffer)) })
}

fn directory(ask: impl Fn(&mut [u16]) -> u32) -> PathBuf {
    let mut buffer = [0; 512];
    let length = ask(&mut buffer) as usize;
    PathBuf::from(String::from_utf16_lossy(
        buffer.get(..length).unwrap_or_default(),
    ))
}

/// Notify Explorer about its desktop namespace without restarting it.
pub fn desktop_changed() {
    use windows::Win32::UI::Shell::{SHCNE_UPDATEDIR, SHCNF_IDLIST, SHChangeNotify};
    let desktop = [0u16; 2];
    // SAFETY: a zero-length item terminates the desktop's empty absolute PIDL.
    // SHCNE_UPDATEDIR takes one such list and copies it during this call.
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEDIR,
            SHCNF_IDLIST,
            Some(desktop.as_ptr().cast()),
            None,
        );
    }
}

pub fn taskbar_changed() {
    settings_changed(w!("TraySettings"));
}

pub fn colors_changed() {
    settings_changed(w!("ImmersiveColorSet"));
}
