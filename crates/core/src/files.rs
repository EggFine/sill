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
    pub folder: Option<Coverage>,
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

/// Accept a single pasted path, including Explorer's "Copy as path".
/// Never interpret shell syntax, options or environment variables.
pub fn pasted(text: &str) -> Result<PathBuf> {
    let value = text.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(value);
    ensure!(
        !value.is_empty() && !value.chars().any(|c| c.is_control() || c == '"'),
        "expected one path"
    );
    Ok(PathBuf::from(value))
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    pub checked: usize,
    pub skipped: usize,
    pub limited: bool,
}
const FILE_LIMIT: usize = 512;
const ENTRY_LIMIT: usize = 2048;
pub(crate) fn link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}
fn collect(root: &Path, report: &mut Coverage) -> Vec<String> {
    let mut files = Vec::new();
    let mut dirs = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut visited = 0;
    'walk: while let Some(path) = dirs.pop_front() {
        if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && !link(&m)) {
            report.skipped += 1;
            continue;
        }
        let Ok(entries) = fs::read_dir(&path) else {
            report.skipped += 1;
            continue;
        };
        for entry in entries {
            if visited >= ENTRY_LIMIT || files.len() >= FILE_LIMIT {
                report.limited = true;
                break 'walk;
            }
            visited += 1;
            let Ok(entry) = entry else {
                report.skipped += 1;
                continue;
            };
            let path = entry.path();
            let Some(plain) = path
                .to_str()
                .and_then(|s| names(s).ok())
                .map(|p| p.0)
                .filter(|s| s.encode_utf16().count() < 260)
            else {
                report.skipped += 1;
                continue;
            };
            let Ok(m) = entry.metadata() else {
                report.skipped += 1;
                continue;
            };
            if link(&m) {
                report.skipped += 1;
            } else if m.is_dir() {
                dirs.push_back(path);
            } else if m.is_file() {
                files.push(plain);
            } else {
                report.skipped += 1;
            }
        }
    }
    files
}
fn query_folder(
    files: &[String],
    coverage: &mut Coverage,
    mut query: impl FnMut(&[String]) -> Result<Vec<Holder>>,
) -> Locks {
    let mut found = std::collections::BTreeMap::new();
    let mut last_error = None;
    for group in files.chunks(64) {
        match query(group) {
            Ok(holders) => {
                coverage.checked += group.len();
                for h in holders {
                    found.insert(h.pid, h);
                }
            }
            Err(e) => {
                coverage.skipped += group.len();
                last_error = Some(e);
            }
        }
    }
    if coverage.checked == 0
        && let Some(e) = last_error
    {
        return Locks::Unavailable(format!("{e:#}"));
    }
    Locks::Report(found.into_values().collect())
}
fn inspect_with(
    path: &Path,
    mut query: impl FnMut(&[String]) -> Result<Vec<Holder>>,
) -> Result<Info> {
    let source = std::path::absolute(path)?;
    let (normal, extended) = names(source.to_str().context("path contains invalid Unicode")?)?;
    let meta = fs::metadata(&source)?;
    ensure!(meta.is_file() || meta.is_dir(), "select a file or folder");
    let units = normal.encode_utf16().count();
    let mut folder = meta.is_dir().then(Coverage::default);
    let locks = if units >= 260 {
        Locks::LongPath
    } else if let Some(report) = folder.as_mut() {
        // Verify access to the selected directory before reporting an empty result.
        ensure!(
            !link(&fs::symlink_metadata(&source)?),
            "select the original directory, not a reparse point"
        );
        fs::read_dir(&source)?;
        let files = collect(&source, report);
        query_folder(&files, report, query)
    } else {
        match query(std::slice::from_ref(&normal)) {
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
        folder,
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
    fn parse_one_quoted_or_plain_path_without_running_commands() {
        assert_eq!(
            pasted(r#"  "C:\user name\demo.txt"  "#).unwrap(),
            PathBuf::from(r"C:\user name\demo.txt")
        );
        assert!(pasted("\"one\"\n\"two\"").is_err());
        assert!(pasted("\"unclosed").is_err());
        assert!(pasted(" ").is_err());
        assert_eq!(
            pasted(r"%TEMP%\hello").unwrap(),
            PathBuf::from(r"%TEMP%\hello")
        );
    }
    #[test]
    fn folder_batches_deduplicate_processes_and_count_failed_files() {
        let files = vec!["mock".to_string(); 131];
        let mut count = Coverage::default();
        let locks = query_folder(&files, &mut count, |batch| {
            if batch.len() != 64 {
                anyhow::bail!("test failure");
            }
            Ok(vec![Holder {
                pid: 7,
                name: "app".into(),
            }])
        });
        assert!(matches!(locks,Locks::Report(rows) if rows.len()==1));
        assert_eq!(count.checked, 128);
        assert_eq!(count.skipped, 3);
        assert!(matches!(
            query_folder(&files, &mut Coverage::default(), |_| anyhow::bail!(
                "denied"
            )),
            Locks::Unavailable(_)
        ));
    }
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
