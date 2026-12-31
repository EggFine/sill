//! Reversible Explorer operations that don't fit a portable preference.
use crate::special::{Status, check};
use crate::sys::{
    registry::{
        self,
        Hive::{self, Machine, User},
        Value,
    },
    shell::{self, Grouping},
};
use anyhow::{Context as _, Result, ensure};

const DEVICE: &str = "{F5FB2C77-0E2F-4A16-A381-3E560C68BC83}";
const PARKED: &str = "Sill.Disabled.{F5FB2C77-0E2F-4A16-A381-3E560C68BC83}";
const MARK: &str = "RemovableDrives";
pub(crate) const DRIVES: Drives = Drives {
    hive: Machine,
    parent: r"Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace\DelegateFolders",
    backup: r"Software\Sill\Backup\ExplorerDrives",
};

pub(crate) struct Drives<'a> {
    hive: Hive,
    parent: &'a str,
    backup: &'a str,
}

impl Drives<'_> {
    pub(crate) fn status(&self) -> Result<Status> {
        use Status::*;
        let exists =
            |name: &str| registry::key_exists(self.hive, &format!(r"{}\{name}", self.parent));
        let saved = registry::read(self.hive, self.backup, MARK)?;
        let old = exists(DEVICE)?;
        let new = exists(PARKED)?;
        Ok(match saved {
            None if old && !new => Available,
            None => Unsupported,
            Some(b) if b == Value::text(DEVICE) => match (old, new) {
                (false, true) => Active,
                (true, false) => Interrupted,
                _ => Conflict,
            },
            _ => Conflict,
        })
    }
    fn clear(&self) -> Result<()> {
        registry::delete_value(self.hive, self.backup, MARK)?;
        registry::delete_key_if_empty(self.hive, self.backup)
    }
    pub(crate) fn run(&self, restore: bool) -> Result<()> {
        let state = self.status()?;
        check(state, restore)?;
        if restore {
            if state == Status::Active {
                registry::rename(self.hive, self.parent, PARKED, DEVICE)?;
            }
            ensure!(
                self.status()? == Status::Interrupted,
                "could not restore device registration"
            );
            self.clear()
        } else {
            registry::write(self.hive, self.backup, MARK, &Value::text(DEVICE))?;
            ensure!(
                self.status()? == Status::Interrupted,
                "registration changed before rename"
            );
            if let Err(e) = registry::rename(self.hive, self.parent, DEVICE, PARKED) {
                if self.status()? == Status::Interrupted {
                    self.clear()?;
                }
                return Err(e);
            }
            ensure!(
                self.status()? == Status::Active,
                "could not verify device registration"
            );
            Ok(())
        }
    }
}

const VIEW: &str = r"Software\Sill\Backup\Downloads";
const GROUP: &str = "Grouping";
const NONE: Grouping = (0, 0, false);
fn encoded(group: Grouping) -> Value {
    Value::text(&format!("v1:{:032x}:{}:{}", group.0, group.1, group.2))
}
fn backup(path: &str) -> Result<Option<Grouping>> {
    registry::read(User, path, GROUP)?
        .map(|value| {
            let text = value.to_text();
            let mut pieces = text.split(':').skip(1);
            let id = u128::from_str_radix(pieces.next().context("missing view identifier")?, 16)?;
            let column = pieces.next().context("missing column")?.parse()?;
            let ascending = pieces.next().context("missing order")?.parse()?;
            let v = (id, column, ascending);
            ensure!(id != 0 && encoded(v) == value, "invalid grouping backup");
            Ok(v)
        })
        .transpose()
}

fn resolve(view: Option<Grouping>, saved: Option<Grouping>) -> Status {
    match (view, saved) {
        (None, None) => Status::OpenDownloads,
        (None, Some(_)) => Status::ReopenDownloads,
        (Some(NONE), None) => Status::Ungrouped,
        (Some(NONE), Some(_)) => Status::Active,
        (Some(a), Some(b)) if a == b => Status::Interrupted,
        (Some(_), Some(_)) => Status::Conflict,
        (Some(_), None) => Status::Available,
    }
}
pub(crate) fn downloads() -> Result<Status> {
    Ok(resolve(shell::downloads_grouping(None)?, backup(VIEW)?))
}
pub(crate) fn tracked() -> Result<bool> {
    Ok(backup(VIEW)?.is_some())
}
pub(crate) fn ungroup(restore: bool) -> Result<()> {
    grouping(VIEW, restore, shell::downloads_grouping)
}

fn grouping(
    path: &str,
    restore: bool,
    mut view: impl FnMut(Option<(Grouping, Grouping)>) -> Result<Option<Grouping>>,
) -> Result<()> {
    let current = view(None)?.context("open Downloads in one Explorer tab")?;
    let saved = backup(path)?;
    let state = resolve(Some(current), saved);
    check(state, restore)?;
    if restore {
        let original = saved.context("missing Downloads backup")?;
        if current != original {
            ensure!(
                view(Some((current, original)))? == Some(original),
                "could not verify grouping"
            );
        }
        ensure!(
            backup(path)? == saved && view(None)? == saved,
            "view changed during restore"
        );
        registry::delete_value(User, path, GROUP)?;
        registry::delete_key_if_empty(User, path)
    } else {
        ensure!(current.0 != 0, "unknown grouping");
        registry::write(User, path, GROUP, &encoded(current))?;
        ensure!(backup(path)? == Some(current), "missing Downloads backup");
        ensure!(
            view(Some((current, NONE)))? == Some(NONE),
            "could not verify ungrouping"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grouping_restores_exact_column_order_and_skips_conflicts() -> Result<()> {
        let path = format!(
            r"Software\SillTest\group-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        ensure!(!registry::key_exists(User, &path)?, "test key in use");
        let original = (u128::MAX, 7, true);
        let mut current = original;
        let mut view = |edit: Option<(Grouping, Grouping)>| {
            if let Some((expected, target)) = edit {
                assert_eq!(current, expected);
                current = target;
            }
            Ok(Some(current))
        };
        grouping(&path, false, &mut view)?;
        assert_eq!(view(None)?, Some(NONE));
        assert_eq!(backup(&path)?, Some(original));
        assert!(grouping(&path, true, |_| Ok(Some((1, 2, false)))).is_err());
        assert_eq!(resolve(None, backup(&path)?), Status::ReopenDownloads);
        grouping(&path, true, &mut view)?;
        assert_eq!(view(None)?, Some(original));
        assert!(!registry::key_exists(User, &path)?);
        registry::delete_key_if_empty(User, r"Software\SillTest")
    }
    #[test]
    fn drive_registration_is_renamed_intact_and_never_overwritten() -> Result<()> {
        let parent = format!(
            r"Software\SillTest\drives-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        ensure!(!registry::key_exists(User, &parent)?, "test key in use");
        let d = Drives {
            hive: User,
            parent: &parent,
            backup: &format!(r"{parent}\backup"),
        };
        let source = format!(r"{parent}\{DEVICE}");
        let data = Value::binary(&[3, 0, 17, 25]);
        registry::write(User, &source, "x", &data)?;
        d.run(false)?;
        assert!(!registry::key_exists(User, &source)?);
        registry::write(User, &source, "x", &Value::dword(1))?;
        assert!(d.run(true).is_err());
        registry::delete_key(User, &source)?;
        d.run(true)?;
        assert_eq!(registry::read(User, &source, "x")?, Some(data));
        registry::delete_key(User, &source)?;
        registry::delete_key_if_empty(User, &parent)?;
        registry::delete_key_if_empty(User, r"Software\SillTest")
    }
}
