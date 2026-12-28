//! Per-user Explorer preferences. A switch has two known DWORD values, so
//! the first backup alone also tells us exactly what Sill wrote.

use anyhow::{Context as _, Result, ensure};

use crate::changes::{Change, Id, State};
use crate::sys::registry::{self, Hive::User, Value};
use crate::sys::shell;

const EXPLORER: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const BACKUP: &str = r"Software\Sill\Backup\Folders";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Extensions,
    Hidden,
    ThisPc,
    Recent,
}

impl Setting {
    pub const ALL: [Self; 4] = [Self::Extensions, Self::Hidden, Self::ThisPc, Self::Recent];

    pub fn id(self) -> &'static str {
        match self {
            Self::Extensions => "extensions",
            Self::Hidden => "hidden",
            Self::ThisPc => "this-pc",
            Self::Recent => "recent",
        }
    }

    fn key(self) -> &'static str {
        if self == Self::Recent {
            EXPLORER
        } else {
            ADVANCED
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Extensions => "HideFileExt",
            Self::Hidden => "Hidden",
            Self::ThisPc => "LaunchTo",
            Self::Recent => "ShowRecent",
        }
    }

    fn number(self, on: bool) -> u32 {
        match self {
            Self::Extensions => u32::from(!on),
            Self::Hidden | Self::ThisPc => {
                if on {
                    1
                } else {
                    2
                }
            }
            Self::Recent => u32::from(on),
        }
    }

    // Don't map a different launch target (e.g. OneDrive) or an unexpected
    // registry type to a known position of a two-way switch.
    fn decode(self, value: Option<&Value>) -> Option<bool> {
        let Some(value) = value else {
            return Some(self == Self::Recent);
        };
        let n = value.as_dword()?;
        [true, false].into_iter().find(|&on| self.number(on) == n)
    }

    /// None means the current value isn't one of the supported choices.
    pub fn status(self) -> Result<Option<bool>> {
        Ok(self.decode(registry::read(User, self.key(), self.name())?.as_ref()))
    }

    pub fn set(self, on: bool) -> Result<()> {
        let changed = self.status()? != Some(on);
        self.apply(self.key(), BACKUP, Some(on))?;
        if changed {
            crate::home::record(self.id(), if on { "on" } else { "off" });
        }
        shell::folders_changed();
        Ok(())
    }

    pub fn restore(self) -> Result<()> {
        self.apply(self.key(), BACKUP, None)?;
        crate::home::record(self.id(), "restore");
        shell::folders_changed();
        Ok(())
    }

    fn change(self, key: &str, backup: &str) -> Result<Option<Change>> {
        let Some(saved) = registry::read(User, backup, self.name())? else {
            return Ok(None);
        };
        let original = original(&saved);
        let before = self.decode(original).context("invalid Explorer backup")?;
        let current = registry::read(User, key, self.name())?;
        let expected = Value::dword(self.number(!before));
        Ok(Some(Change {
            id: Id::Folder(self),
            before: State::switch(Some(before)),
            current: State::switch(self.decode(current.as_ref())),
            conflict: current.as_ref() != Some(&expected) && current.as_ref() != original,
        }))
    }

    /// Either set the switch, or restore exactly what was there (including
    /// an absent DWORD). A repeated request never replaces the first copy.
    fn apply(self, key: &str, backup: &str, requested: Option<bool>) -> Result<()> {
        let name = self.name();
        let now = registry::read(User, key, name)?;
        let on = self
            .decode(now.as_ref())
            .context("unsupported Explorer value")?;
        let saved = registry::read(User, backup, name)?;
        if let Some(saved) = saved.as_ref() {
            let was = original(saved);
            let before = self.decode(was).context("invalid Explorer backup")?;
            ensure!(
                now.as_ref() == was || now == Some(Value::dword(self.number(!before))),
                "Explorer setting changed outside Sill"
            );
            if requested.is_none_or(|want| want == before) {
                if now.as_ref() != was {
                    match was {
                        Some(value) => registry::write(User, key, name, value)?,
                        None => registry::delete_value(User, key, name)?,
                    }
                }
                ensure!(
                    registry::read(User, key, name)?.as_ref() == was,
                    "restore failed"
                );
                registry::delete_value(User, backup, name)?;
                registry::delete_key_if_empty(User, backup)?;
                return Ok(());
            }
        }
        let Some(want) = requested.filter(|&want| want != on) else {
            return Ok(());
        };
        if saved.is_none() {
            // Only DWORDs are accepted as input. A string therefore records
            // absence unambiguously, even when the original DWORD was zero.
            let copy = now.unwrap_or_else(|| Value::text("missing"));
            registry::write(User, backup, name, &copy)?;
            ensure!(
                registry::read(User, backup, name)? == Some(copy),
                "backup failed"
            );
        }
        let value = Value::dword(self.number(want));
        registry::write(User, key, name, &value)?;
        ensure!(
            registry::read(User, key, name)? == Some(value),
            "Explorer kept its setting"
        );
        Ok(())
    }
}

fn original(saved: &Value) -> Option<&Value> {
    (saved != &Value::text("missing")).then_some(saved)
}

pub(crate) fn change(setting: Setting) -> Result<Option<Change>> {
    setting.change(setting.key(), BACKUP)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_values_are_editable() {
        for setting in Setting::ALL {
            assert_eq!(setting.decode(None), Some(setting == Setting::Recent));
            for on in [true, false] {
                assert_eq!(
                    setting.decode(Some(&Value::dword(setting.number(on)))),
                    Some(on)
                );
            }
            assert_eq!(setting.decode(Some(&Value::text("1"))), None);
            assert_eq!(setting.decode(Some(&Value::dword(4))), None);
        }
        assert_eq!(Setting::Extensions.number(true), 0);
        assert_eq!(Setting::Hidden.number(false), 2);
        assert_eq!(Setting::ThisPc.number(true), 1);
        assert_eq!(Setting::Recent.number(false), 0);
    }

    #[test]
    fn repeated_sets_restore_both_missing_and_present_values() -> Result<()> {
        let root = format!(r"Software\SillTest\folders-{}", std::process::id());
        let key = format!(r"{root}\settings");
        let backup = format!(r"{root}\backup");
        for s in Setting::ALL {
            for was in [
                None,
                Some(Value::dword(s.number(false))),
                Some(Value::dword(s.number(true))),
            ] {
                let name = s.name();
                let read = || registry::read(User, &key, name);
                if let Some(value) = &was {
                    registry::write(User, &key, name, value)?;
                }
                let initial = s.decode(was.as_ref()).unwrap();
                s.apply(&key, &backup, Some(initial))?;
                assert_eq!(s.change(&key, &backup)?, None);
                for _ in 0..2 {
                    s.apply(&key, &backup, Some(!initial))?;
                    assert_eq!(read()?, Some(Value::dword(s.number(!initial))));
                    assert!(!s.change(&key, &backup)?.unwrap().conflict);
                }
                registry::write(User, &key, name, &Value::dword(99))?;
                assert!(s.change(&key, &backup)?.unwrap().conflict);
                assert!(s.apply(&key, &backup, None).is_err());
                assert_eq!(read()?, Some(Value::dword(99)));
                registry::write(User, &key, name, &Value::dword(s.number(!initial)))?;
                s.apply(&key, &backup, None)?;
                assert_eq!(read()?, was);
                assert_eq!(s.change(&key, &backup)?, None);
                s.apply(&key, &backup, Some(!initial))?;
                s.apply(&key, &backup, Some(initial))?;
                assert_eq!(read()?, was);
                registry::delete_value(User, &key, name)?;
            }
        }
        registry::delete_key(User, &key)?;
        registry::delete_key(User, &root)?;
        registry::delete_key_if_empty(User, r"Software\SillTest")
    }
}
