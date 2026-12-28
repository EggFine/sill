//! Local, portable preferences. Never import commands, backups or registry paths.
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::changes::{Id, State};
use crate::folders;
use crate::personalization::{self, Access, Applied, Setting, Status};

const MAX_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: Id,
    pub value: State,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub choices: Vec<Choice>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    version: u32,
    name: String,
    settings: Vec<Item>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    id: String,
    value: String,
}

pub fn settings() -> impl Iterator<Item = Id> {
    folders::Setting::ALL
        .into_iter()
        .map(Id::Folder)
        .chain(Setting::ALL.into_iter().map(Id::Personal))
}

fn options(id: Id) -> &'static [State] {
    match id {
        Id::Folder(_) => &[State::Off, State::On],
        Id::Personal(s) => s.options(),
        _ => &[],
    }
}

fn valid_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.trim() == name
            && name.chars().count() <= 48
            && !name
                .chars()
                .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
            && !name.ends_with('.'),
        "invalid profile name"
    );
    Ok(())
}

impl Profile {
    pub fn new(name: String, choices: Vec<Choice>) -> Result<Self> {
        valid_name(&name)?;
        ensure!(
            !choices.is_empty() && choices.len() <= settings().count(),
            "invalid profile size"
        );
        for (i, c) in choices.iter().enumerate() {
            ensure!(
                settings().any(|id| id == c.id) && options(c.id).contains(&c.value),
                "invalid profile setting"
            );
            ensure!(
                !choices[..i].iter().any(|v| v.id == c.id),
                "duplicate setting {}",
                c.id.name()
            );
        }
        Ok(Self { name, choices })
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        Self::new(self.name.clone(), self.choices.clone())?;
        let settings = self
            .choices
            .iter()
            .map(|c| Item {
                id: c.id.name().into(),
                value: c.value.id().into(),
            })
            .collect();
        Ok(serde_json::to_vec_pretty(&Document {
            version: 1,
            name: self.name.clone(),
            settings,
        })?)
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(bytes.len() as u64 <= MAX_BYTES, "profile exceeds 64 KiB");
        let doc: Document =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))?;
        ensure!(
            doc.version == 1,
            "unsupported profile version {}",
            doc.version
        );
        let mut choices = Vec::new();
        for row in doc.settings {
            let id = settings()
                .find(|id| id.name() == row.id)
                .context("unknown or protected setting")?;
            let value = options(id)
                .iter()
                .find(|s| s.id() == row.value)
                .with_context(|| format!("invalid value for {}", id.name()))?;
            choices.push(Choice { id, value: *value });
        }
        Self::new(doc.name, choices)
    }

    pub fn load(path: &Path) -> Result<Self> {
        let mut data = Vec::new();
        let file = File::open(path)?;
        ensure!(file.metadata()?.is_file(), "expected a regular file");
        file.take(MAX_BYTES + 1).read_to_end(&mut data)?;
        Self::parse(&data)
    }

    /// Never overwrite a file from a dialog, or another profile of the same name.
    pub fn export(&self, path: &Path) -> Result<()> {
        let bytes = self.bytes()?;
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("json")),
            "choose a .json file"
        );
        let mut file = File::create_new(path)?;
        if let Err(e) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(path);
            return Err(e.into());
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        let path = local_path(&self.name)?;
        fs::create_dir_all(path.parent().context("invalid profile directory")?)?;
        self.export(&path)
    }

    pub fn local(name: &str) -> Result<Self> {
        let saved = Self::load(&local_path(name)?)?;
        ensure!(saved.name == name, "profile name mismatch");
        Ok(saved)
    }

    pub fn remove(&self) -> Result<()> {
        let path = local_path(&self.name)?;
        ensure!(Self::load(&path)? == *self, "profile changed");
        fs::remove_file(path)?;
        Ok(())
    }
}

fn directory() -> Result<PathBuf> {
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA unavailable")?);
    ensure!(root.is_absolute(), "invalid profile directory");
    Ok(root.join("Sill").join("Profiles"))
}

fn local_path(name: &str) -> Result<PathBuf> {
    valid_name(name)?;
    Ok(directory()?.join(format!("Sill-{name}.json")))
}

pub fn list() -> Result<Vec<String>> {
    let dir = match fs::read_dir(directory()?) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut names = Vec::new();
    for entry in dir {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && let Some(file) = entry.file_name().to_str()
            && let Some(name) = file
                .strip_prefix("Sill-")
                .and_then(|v| v.strip_suffix(".json"))
            && valid_name(name).is_ok()
        {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: Id,
    pub status: Result<Status, String>,
    pub target: Option<State>,
}

impl Row {
    pub fn difference(&self) -> bool {
        self.target.is_some_and(|value| {
            !self
                .status
                .as_ref()
                .is_ok_and(|s| s.value == value && s.access == Access::Ready)
        })
    }

    pub fn selectable(&self) -> bool {
        self.status.as_ref().is_ok_and(|s| {
            s.access == Access::Ready
                && match self.target {
                    Some(v) => options(self.id).contains(&v) && s.value != v,
                    None => options(self.id).contains(&s.value),
                }
        })
    }
}

fn status(id: Id) -> Result<Status> {
    match id {
        Id::Personal(s) => s.status(),
        Id::Folder(s) => {
            let value = State::switch(s.status()?);
            let access = if folders::change(s)?.is_some_and(|c| c.conflict) {
                Access::Conflict
            } else if value == State::Other {
                Access::Unsupported
            } else {
                Access::Ready
            };
            Ok(Status { value, access })
        }
        _ => bail!("protected setting"),
    }
}

pub fn scan(profile: Option<&Profile>) -> Vec<Row> {
    settings()
        .filter_map(|id| {
            let target = match profile {
                None => None,
                Some(p) => Some(p.choices.iter().find(|item| item.id == id)?.value),
            };
            Some(Row {
                id,
                status: status(id).map_err(|e| format!("{e:#}")),
                target,
            })
        })
        .collect()
}

pub fn capture(name: String, rows: &[Row]) -> Result<Profile> {
    let mut choices = Vec::new();
    for row in rows {
        ensure!(
            row.target.is_none() && row.selectable(),
            "setting cannot be saved"
        );
        choices.push(Choice {
            id: row.id,
            value: row.status.as_ref().unwrap().value,
        });
    }
    Profile::new(name, choices)
}

pub type Report = Vec<(Id, Applied)>;

pub fn apply(rows: &[Row]) -> Report {
    execute(rows, status, |id, before, after| match id {
        Id::Folder(s) => s.set(after == State::On),
        Id::Personal(setting) => match personalization::apply(&[personalization::Edit {
            setting,
            before,
            after,
        }])
        .pop()
        {
            Some((_, Applied::Done)) => Ok(()),
            Some((_, Applied::Failed(e))) => bail!("{e}"),
            _ => bail!("setting not applied"),
        },
        _ => bail!("protected setting"),
    })
}

fn execute(
    rows: &[Row],
    mut read: impl FnMut(Id) -> Result<Status>,
    mut write: impl FnMut(Id, State, State) -> Result<()>,
) -> Report {
    let mut report: Report = rows.iter().map(|r| (r.id, Applied::NotRun)).collect();
    let mut check = |i: usize, row: &Row| -> Result<(State, State)> {
        ensure!(
            !rows[..i].iter().any(|r| r.id == row.id) && row.selectable(),
            "invalid selection"
        );
        let target = row.target.context("no target")?;
        let now = read(row.id)?;
        ensure!(
            row.status.as_ref().ok() == Some(&now),
            "changed since preview"
        );
        Ok((now.value, target))
    };
    for (i, row) in rows.iter().enumerate() {
        if let Err(e) = check(i, row) {
            report[i].1 = Applied::Failed(format!("{e:#}"));
            return report;
        }
    }
    for (i, row) in rows.iter().enumerate() {
        match check(i, row).and_then(|(before, after)| write(row.id, before, after)) {
            Ok(()) => report[i].1 = Applied::Done,
            Err(e) => {
                report[i].1 = Applied::Failed(format!("{e:#}"));
                break;
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Setting as Folder;
    fn sample() -> Profile {
        Profile::new(
            "办公".into(),
            settings()
                .map(|id| Choice {
                    id,
                    value: options(id)[0],
                })
                .collect(),
        )
        .unwrap()
    }

    #[test]
    fn exported_document_contains_only_portable_choices() {
        let p = sample();
        let bytes = p.bytes().unwrap();
        assert_eq!(Profile::parse(&bytes).unwrap(), p);
        assert!(!String::from_utf8(bytes).unwrap().contains("Backup"));
        for name in ["../admin", r"folder\escape", "C:ads", "  ", "x.", "a\0b"] {
            assert!(valid_name(name).is_err());
        }
    }

    #[test]
    fn rejects_commands_unsupported_versions_bad_choices_and_duplicates() {
        for text in [
            r#"{"version":2,"name":"a","settings":[{"id":"hidden","value":"on"}]}"#,
            r#"{"version":1,"name":"a","settings":[{"id":"open-warning","value":"on"}]}"#,
            r#"{"version":1,"name":"a","settings":[{"id":"search","value":"on"}]}"#,
            r#"{"version":1,"name":"a","settings":[{"id":"hidden","value":"on","path":"x"}]}"#,
            r#"{"version":1,"name":"a","settings":[{"id":"hidden","value":"on"},{"id":"hidden","value":"off"}]}"#,
        ] {
            assert!(Profile::parse(text.as_bytes()).is_err());
        }
        assert!(Profile::parse(&vec![0; 65537]).is_err());
    }

    #[test]
    fn a_stale_selection_never_writes_and_a_partial_failure_stops() {
        let current = Status {
            value: State::Off,
            access: Access::Ready,
        };
        let rows = [
            Id::Folder(Folder::Extensions),
            Id::Personal(Setting::Network),
            Id::Personal(Setting::Animation),
        ]
        .map(|id| Row {
            id,
            status: Ok(current),
            target: Some(State::On),
        });
        for changed in [2, 5, 10] {
            let (mut reads, mut writes) = (0, 0);
            let r = execute(
                &rows,
                |_| {
                    reads += 1;
                    Ok(if reads == changed {
                        Status {
                            access: Access::Managed,
                            ..current
                        }
                    } else {
                        current
                    })
                },
                |_, _, _| {
                    writes += 1;
                    ensure!(writes < 2, "denied");
                    Ok(())
                },
            );
            assert_eq!(
                writes,
                if changed == 2 {
                    0
                } else if changed == 5 {
                    1
                } else {
                    2
                }
            );
            assert!(matches!(r[1].1, Applied::Failed(_)));
            assert_eq!(r[2].1, Applied::NotRun);
        }
    }

    #[test]
    fn only_changed_writable_rows_are_selectable() {
        let mut row = Row {
            id: Id::Folder(Folder::Recent),
            status: Ok(Status {
                value: State::Off,
                access: Access::Ready,
            }),
            target: Some(State::Off),
        };
        assert!(!row.difference() && !row.selectable());
        row.target = Some(State::On);
        assert!(row.selectable() && row.difference());
        row.status.as_mut().unwrap().access = Access::Conflict;
        assert!(!row.selectable() && row.difference());
    }
}
