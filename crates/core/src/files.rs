//! Read-only file diagnostics. File contents stay local and hashing is opt-in.
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct Holder {
    pub pid: u32,
    pub name: String,
}
#[derive(Clone, Debug)]
pub enum Locks {
    Report(Vec<Holder>),
    LongPath,
    Unavailable(String),
}
#[derive(Clone, Debug)]
pub struct Info {
    pub source: PathBuf,
    pub normal: String,
    pub extended: String,
    pub units: usize,
    pub bytes: u64,
    pub locks: Locks,
}

fn names(raw: &str) -> Result<(String, String)> {
    ensure!(!raw.contains('\0'), "invalid path");
    let normal = if let Some(share) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else {
        raw.strip_prefix(r"\\?\").unwrap_or(raw).to_string()
    };
    let extended = if let Some(share) = normal.strip_prefix(r"\\") {
        ensure!(
            !share.starts_with(".\\") && !share.starts_with("?\\"),
            "device names are unsupported"
        );
        format!(r"\\?\UNC\{share}")
    } else {
        ensure!(
            normal
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphabetic)
                && normal.get(1..3) == Some(":\\"),
            "expected an absolute Windows file path"
        );
        format!(r"\\?\{normal}")
    };
    Ok((normal, extended))
}
fn inspect_with(path: &Path, query: impl FnOnce(&str) -> Result<Vec<Holder>>) -> Result<Info> {
    let source = std::path::absolute(path)?;
    let (normal, extended) = names(source.to_str().context("path contains invalid Unicode")?)?;
    let meta = fs::metadata(&source)?;
    ensure!(meta.is_file(), "select a regular file");
    let units = normal.encode_utf16().count();
    let locks = if units >= 260 {
        Locks::LongPath
    } else {
        match query(&normal) {
            Ok(list) => Locks::Report(list),
            Err(e) => Locks::Unavailable(format!("{e:#}")),
        }
    };
    Ok(Info {
        source,
        normal,
        extended,
        units,
        bytes: meta.len(),
        locks,
    })
}
pub fn inspect(path: &Path) -> Result<Info> {
    inspect_with(path, crate::sys::files::holders)
}
fn open(path: &Path) -> Result<File> {
    ensure!(fs::metadata(path)?.is_file(), "select a regular file");
    let mut options = File::options();
    options.read(true);
    // Reject concurrent writers and replacement while comparing the two streams.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ
    }
    Ok(options.open(path)?)
}
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(hex, "{b:02x}").unwrap();
    }
    hex
}
fn digest(mut source: impl Read) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut block = vec![0u8; 128 * 1024];
    loop {
        let n = source.read(&mut block)?;
        if n == 0 {
            break;
        }
        hasher.update(&block[..n]);
    }
    Ok(hex(&hasher.finalize()))
}
pub fn hash(path: &Path) -> Result<String> {
    digest(open(path)?)
}
pub fn compare(first: &Path, second: &Path) -> Result<bool> {
    let a = open(first)?;
    let b = open(second)?;
    Ok(a.metadata()?.len() == b.metadata()?.len() && digest(&a)? == digest(&b)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_forms_are_idempotent_and_unc_is_not_a_drive() {
        for normal in [r"C:\库\🍃.txt", r"\\share\folder\file.md"] {
            let (plain, long) = names(normal).unwrap();
            assert_eq!(plain, normal);
            assert_eq!(names(&long).unwrap(), (plain, long));
        }
        assert_eq!(names(r"C:\库\🍃.txt").unwrap().0.encode_utf16().count(), 11);
        assert_eq!(
            names(r"\\pc\files\test").unwrap().1,
            r"\\?\UNC\pc\files\test"
        );
        assert!(names(r"\\.\PhysicalDrive0").is_err());
        assert!(names("relative").is_err());
    }
    #[test]
    fn sha256_reads_full_blocks_and_propagates_errors() {
        assert_eq!(
            digest(&b"abc"[..]).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let input = vec![0x81; 256 * 1024 + 3];
        assert_eq!(digest(&input[..]).unwrap(), hex(&Sha256::digest(&input)));
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("file changed"))
            }
        }
        assert!(digest(Broken).is_err());
    }
    #[cfg(windows)]
    #[test]
    fn query_error_is_never_reported_as_no_holders() {
        let file = std::env::current_exe().unwrap();
        let info = inspect_with(&file, |_| anyhow::bail!("test")).unwrap();
        assert!(matches!(
            info.locks,
            Locks::Unavailable(_) | Locks::LongPath
        ));
    }
}
