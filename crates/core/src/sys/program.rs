//! Read local shortcut and version data without starting any program.
use anyhow::{Result, ensure};
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Shell::{
    FOLDERID_CommonStartup, FOLDERID_Startup, IShellLinkW, KF_FLAG_DONT_VERIFY,
    SHGetKnownFolderPath, SLGP_RAWPATH, ShellLink,
};
use windows::core::{HSTRING, Interface};

pub fn startup_dir(common: bool) -> Result<PathBuf> {
    let id = if common {
        FOLDERID_CommonStartup
    } else {
        FOLDERID_Startup
    };
    // SAFETY: Known folder GUID is valid. The shell returns an allocated
    // NUL-terminated string which is copied and freed exactly once.
    let path = unsafe {
        let p = SHGetKnownFolderPath(&id, KF_FLAG_DONT_VERIFY, None)?;
        let text = p.to_string();
        CoTaskMemFree(Some(p.as_ptr().cast_const().cast()));
        text?
    };
    Ok(path.into())
}

pub fn fixed(path: &str) -> bool {
    let Some(root) = path.get(..3) else {
        return false;
    };
    if !root.as_bytes()[0].is_ascii_alphabetic() || !root.ends_with(":\\") {
        return false;
    }
    // SAFETY: root is a terminated drive root. DRIVE_FIXED is 3.
    unsafe { GetDriveTypeW(&HSTRING::from(root)) == 3 }
}

pub fn expand(text: &str) -> Result<String> {
    let mut buffer = vec![0u16; 32768];
    // SAFETY: both the source and the output slice live through the call.
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(text), Some(&mut buffer)) } as usize;
    ensure!(
        n > 0 && n <= buffer.len(),
        "unavailable environment variable"
    );
    Ok(String::from_utf16(&buffer[..n - 1])?)
}

pub fn shortcut(path: &Path) -> Result<String> {
    super::process::on_com_thread(|| {
        let mut buffer = vec![0u16; 32768];
        // SAFETY: COM is initialized on this thread. The shell link is
        // read-only, GetPath receives the full slice and no find-data
        // pointer. Never call Resolve or execute a target.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
            link.GetPath(&mut buffer, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        }
        let n = buffer.iter().position(|&c| c == 0).unwrap_or_default();
        ensure!(n > 0, "shortcut has no local target");
        expand(&String::from_utf16(&buffer[..n])?)
    })
}

pub fn info(path: &str) -> (Option<String>, Option<String>) {
    let path = HSTRING::from(path);
    // SAFETY: path is a terminated string. Allocate the exact number of
    // bytes Windows requests, bounded to avoid oversized version resources.
    let size = unsafe { GetFileVersionInfoSizeW(&path, None) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return (None, None);
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: writable allocation covers size bytes.
    if unsafe { GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()) }.is_err() {
        return (None, None);
    }
    let query = |key: &str, scale: usize| -> Option<&[u8]> {
        let mut ptr = std::ptr::null_mut();
        let mut len = 0;
        // SAFETY: data was filled by GetFileVersionInfoW. Return only a
        // checked subslice of that owned buffer, never dereference ptr.
        if !unsafe {
            VerQueryValueW(
                data.as_ptr().cast(),
                &HSTRING::from(key),
                &mut ptr,
                &mut len,
            )
        }
        .as_bool()
        {
            return None;
        }
        let offset = (ptr as usize).checked_sub(data.as_ptr() as usize)?;
        data.get(offset..)?
            .get(..(len as usize).checked_mul(scale)?)
    };
    let Some(translations) = query(r"\VarFileInfo\Translation", 1) else {
        return (None, None);
    };
    let text = |name: &str| {
        translations
            .as_chunks::<4>()
            .0
            .iter()
            .take(16)
            .find_map(|entry| {
                let lang = u16::from_le_bytes([entry[0], entry[1]]);
                let page = u16::from_le_bytes([entry[2], entry[3]]);
                let bytes = query(&format!(r"\StringFileInfo\{lang:04X}{page:04X}\{name}"), 2)?;
                let units = bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .take_while(|&x| x != 0)
                    .take(192)
                    .collect::<Vec<_>>();
                let value = String::from_utf16(&units).ok()?;
                let v = value.trim();
                (!v.is_empty() && !v.contains(char::is_control)).then(|| v.to_string())
            })
    };
    (text("CompanyName"), text("FileDescription"))
}
