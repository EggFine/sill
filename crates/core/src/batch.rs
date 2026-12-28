//! Same-directory renames with a write-ahead undo journal, plus read-only folder analysis.
use crate::{files, local, sys};
use anyhow::{Context, Result, ensure};
use regex::{NoExpand, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

const KEY: &str = "RenameUndo-v1";
const MAX: usize = 256;
const WALK: usize = 20000;
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Row {
    pub old: String,
    pub new: String,
    hash: String,
}
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Plan {
    pub root: PathBuf,
    pub rows: Vec<Row>,
}
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct History {
    pub batches: Vec<Plan>,
}
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub files: usize,
    pub bytes: u64,
    pub skipped: usize,
    pub truncated: bool,
    pub sizes: Vec<(String, u64)>,
    pub duplicates: Vec<(u64, Vec<PathBuf>)>,
}
pub fn history() -> Result<History> {
    Ok(local::get(KEY)?.unwrap_or_default())
}

fn safe_name(s: &str) -> bool {
    let base = s
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_uppercase();
    !s.is_empty()
        && !s.ends_with([' ', '.'])
        && s.encode_utf16().count() <= 255
        && !s
            .chars()
            .any(|c| c.is_control() || r#"<>:"/\|?*"#.contains(c))
        && !matches!(
            base.as_str(),
            "AUX" | "NUL" | "CON" | "PRN" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix)
                .is_some_and(|tail| tail.chars().count() == 1 && "123456789¹²³".contains(tail))
        })
}
fn folder(root: &Path) -> Result<()> {
    ensure!(
        root.is_absolute() && root.to_str().is_some(),
        "choose an absolute folder"
    );
    #[cfg(windows)]
    {
        let path = root.as_os_str().to_string_lossy();
        ensure!(
            path.get(1..3) == Some(":\\")
                && path.as_bytes()[0].is_ascii_alphabetic()
                && !path[3..].contains(':'),
            "select a drive folder"
        );
    }
    ensure!(
        !root
            .components()
            .any(|p| matches!(p, std::path::Component::ParentDir)),
        "choose a folder without .."
    );
    for p in root.ancestors() {
        let m = fs::symlink_metadata(p)?;
        ensure!(
            m.is_dir() && !files::link(&m),
            "links and junctions are skipped"
        );
    }
    Ok(())
}
fn digest(p: &Path) -> Result<String> {
    let m = fs::symlink_metadata(p)?;
    ensure!(m.is_file() && !files::link(&m), "not a regular file");
    files::hash(p)
}
fn check(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Relaxed), "cancelled");
    Ok(())
}
pub fn preview(
    root: &Path,
    pattern: &str,
    replacement: &str,
    regex: bool,
    stop: &AtomicBool,
) -> Result<Plan> {
    folder(root)?;
    ensure!(
        !pattern.is_empty() && pattern.len() <= 256 && replacement.len() <= 256,
        "use a pattern and replacement up to 256 bytes"
    );
    let query = if regex {
        pattern.to_string()
    } else {
        regex::escape(pattern)
    };
    let re = RegexBuilder::new(&query).size_limit(1024 * 1024).build()?;
    let mut rows = vec![];
    let mut targets = HashSet::new();
    for (count, item) in fs::read_dir(root)?.enumerate() {
        check(stop)?;
        ensure!(count < WALK, "choose a smaller directory");
        let item = item?;
        let meta = fs::symlink_metadata(item.path())?;
        if !meta.is_file() || files::link(&meta) {
            continue;
        }
        let old = item
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("unsupported file name"))?;
        let new = if regex {
            re.replace_all(&old, replacement)
        } else {
            re.replace_all(&old, NoExpand(replacement))
        }
        .into_owned();
        if new == old {
            continue;
        }
        ensure!(safe_name(&old) && safe_name(&new), "invalid name for {old}");
        ensure!(rows.len() < MAX, "up to {MAX} files per rename");
        ensure!(
            targets.insert(new.to_lowercase())
                && old.to_lowercase() != new.to_lowercase()
                && !root.join(&new).try_exists()?,
            "name already in use: {new}"
        );
        rows.push(Row {
            old,
            new,
            hash: digest(&item.path())?,
        });
    }
    rows.sort_by(|a, b| a.old.cmp(&b.old));
    Ok(Plan {
        root: root.to_owned(),
        rows,
    })
}
fn paths(plan: &Plan, r: &Row, reverse: bool) -> Result<(PathBuf, PathBuf)> {
    ensure!(safe_name(&r.old) && safe_name(&r.new), "invalid file name");
    let a = plan.root.join(&r.old);
    let b = plan.root.join(&r.new);
    Ok(if reverse { (b, a) } else { (a, b) })
}
fn checked(plan: &Plan, r: &Row, reverse: bool) -> Result<Option<(PathBuf, PathBuf)>> {
    let (a, b) = paths(plan, r, reverse)?;
    if reverse && !a.try_exists()? && digest(&b)? == r.hash {
        return Ok(None);
    }
    ensure!(
        !b.try_exists()? && digest(&a)? == r.hash,
        "file changed or destination in use: {}",
        a.display()
    );
    Ok(Some((a, b)))
}
fn move_one(plan: &Plan, row: &Row, reverse: bool) -> Result<()> {
    folder(&plan.root)?;
    if let Some((a, b)) = checked(plan, row, reverse)? {
        sys::batch::rename(&a, &b).with_context(|| format!("{} → {}", a.display(), b.display()))?;
    }
    Ok(())
}
#[derive(Clone, Debug)]
pub enum Change {
    Rename(Plan),
    Undo,
    Forget,
}
pub fn apply(expected: &History, command: Change) -> Result<()> {
    // Serialize writers across Sill processes on the same desktop.
    let _guard = sys::batch::lock()?;
    ensure!(history()? == *expected, "history changed, refresh");
    let mut h = expected.clone();
    match command {
        Change::Rename(plan) => {
            ensure!(
                !plan.rows.is_empty() && plan.rows.len() <= MAX && h.batches.len() < 12,
                "no files or history full"
            );
            folder(&plan.root)?;
            for r in &plan.rows {
                checked(&plan, r, false)?;
            }
            h.batches.push(plan.clone());
            local::put(KEY, &h)?;
            for r in &plan.rows {
                move_one(&plan, r, false)?;
            }
        }
        Change::Undo => {
            let plan = h.batches.last().context("nothing to undo")?;
            folder(&plan.root)?;
            for r in plan.rows.iter().rev() {
                checked(plan, r, true)?;
            }
            for r in plan.rows.iter().rev() {
                move_one(plan, r, true)?;
            }
            h.batches.pop();
            local::put(KEY, &h)?;
        }
        Change::Forget => {
            ensure!(h.batches.pop().is_some(), "nothing to forget");
            local::put(KEY, &h)?;
        }
    }
    Ok(())
}
pub fn analyze(root: &Path, duplicates: bool, stop: &AtomicBool) -> Result<Report> {
    folder(root)?;
    let mut report = Report::default();
    let mut children = BTreeMap::<String, u64>::new();
    let mut by_size = BTreeMap::<u64, Vec<PathBuf>>::new();
    let mut todo = VecDeque::from([(root.to_path_buf(), String::new())]);
    let mut visited = 0;
    'walk: while let Some((dir, group)) = todo.pop_front() {
        check(stop)?;
        let it = match fs::read_dir(&dir) {
            Ok(v) => v,
            Err(e) if dir == root => return Err(e.into()),
            Err(_) => {
                report.skipped += 1;
                continue;
            }
        };
        for child in it {
            check(stop)?;
            visited += 1;
            if visited > WALK {
                report.truncated = true;
                break 'walk;
            }
            let Some((path, m)) = child
                .ok()
                .and_then(|i| Some((i.path(), fs::symlink_metadata(i.path()).ok()?)))
            else {
                report.skipped += 1;
                continue;
            };
            if files::link(&m) {
                report.skipped += 1;
                continue;
            }
            if m.is_dir() {
                todo.push_back((
                    path.clone(),
                    if dir == root {
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    } else {
                        group.clone()
                    },
                ));
                continue;
            }
            if !m.is_file() {
                report.skipped += 1;
                continue;
            }
            report.files += 1;
            report.bytes = report.bytes.saturating_add(m.len());
            let bucket = children.entry(group.clone()).or_default();
            *bucket = bucket.saturating_add(m.len());
            if duplicates {
                by_size.entry(m.len()).or_default().push(path);
            }
        }
    }
    report.sizes = children.into_iter().collect();
    report.sizes.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    for (size, paths) in by_size.into_iter().rev().filter(|(_, p)| p.len() > 1) {
        let mut map = BTreeMap::<String, Vec<PathBuf>>::new();
        for path in paths {
            check(stop)?;
            match digest(&path) {
                Ok(s) => map.entry(s).or_default().push(path),
                Err(_) => report.skipped += 1,
            }
        }
        for mut group in map.into_values().filter(|g| g.len() > 1) {
            group.sort();
            report.duplicates.push((size, group));
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Temp {
        fn make() -> Self {
            let p = std::env::temp_dir().join(format!(
                "sill-batch-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn windows_names_are_one_safe_component() {
        for n in [
            r"..\out",
            "x:y",
            "CON.txt",
            "a.",
            "a ",
            "NUL",
            "COM¹.txt",
            "lpt9",
            "a/b",
            r#"a"b"#,
        ] {
            assert!(!safe_name(n), "{n}");
        }
        assert!(safe_name("照片 01.jpg"));
    }
    #[test]
    fn same_size_is_not_same_content_and_cancel_is_read_only() -> Result<()> {
        let tmp = Temp::make();
        let p = &tmp.0;
        let token = AtomicBool::new(false);
        fs::create_dir(p.join("sub"))?;
        for (name, body) in [("hello", "123"), ("sub/test", "123"), ("abc", "456")] {
            fs::write(p.join(name), body)?;
        }
        let r = analyze(p, true, &token)?;
        assert_eq!(
            (
                r.files,
                r.bytes,
                r.duplicates.len(),
                r.duplicates[0].1.len()
            ),
            (3, 9, 1, 2)
        );
        assert_eq!(r.sizes[0].1, 6);
        token.store(true, Ordering::Relaxed);
        assert!(analyze(p, true, &token).is_err());
        Ok(())
    }
    #[test]
    fn collision_stale_content_partial_rollback_and_idempotency() -> Result<()> {
        let tmp = Temp::make();
        let p = &tmp.0;
        let token = AtomicBool::new(false);
        for s in ["IMG_1.txt", "IMG_2.txt"] {
            fs::write(p.join(s), s)?
        }
        assert!(preview(p, "[12]", "x", true, &token).is_err());
        assert!(preview(p, "IMG", "../other", false, &token).is_err());
        let plan = preview(p, r"IMG_(\d+)", "Photo-$1", true, &token)?;
        assert_eq!(plan.rows.len(), 2);
        assert_eq!(plan.rows[0].new, "Photo-1.txt");
        let a = &plan.rows[0];
        fs::write(p.join(&a.new), "later")?;
        assert!(move_one(&plan, a, false).is_err());
        fs::remove_file(p.join(&a.new))?;
        move_one(&plan, a, false)?;
        fs::write(p.join(&a.new), "user edited")?;
        assert!(move_one(&plan, a, true).is_err());
        fs::write(p.join(&a.new), &a.old)?;
        for r in plan.rows.iter().rev() {
            move_one(&plan, r, true)?;
            move_one(&plan, r, true)?;
        }
        assert_eq!(fs::read_to_string(p.join("IMG_1.txt"))?, "IMG_1.txt");
        Ok(())
    }
}
