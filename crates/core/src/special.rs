//! Explicit, non-portable actions. No elevated process accepts a path, an
//! account, a registry value or any part of an imported profile from its caller.
use crate::changes::{Change, Id, State};
use crate::enhancements;
use crate::sys::{
    process,
    registry::{
        self,
        Hive::{self, Accounts, Machine},
        Value,
    },
    shell,
};
use crate::{Outcome, run_step_elevated};
use anyhow::{Result, ensure};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Web,
    Drives,
    Downloads,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Available,
    Managed,
    Unsupported,
    OpenDownloads,
    ReopenDownloads,
    Ungrouped,
    Active,
    Interrupted,
    Conflict,
}

impl Status {
    pub fn can_restore(self) -> bool {
        matches!(self, Self::Active | Self::Interrupted)
    }
}

impl Feature {
    pub const ALL: [Self; 3] = [Self::Web, Self::Drives, Self::Downloads];
    pub fn id(self) -> &'static str {
        match self {
            Self::Web => "web-suggestions",
            Self::Drives => "duplicate-drives",
            Self::Downloads => "downloads-grouping",
        }
    }
    fn step(self, restore: bool) -> &'static str {
        match (self, restore) {
            (Self::Drives, false) => "hide-duplicate-drives",
            (Self::Drives, true) => "restore-duplicate-drives",
            (Self::Downloads, _) => unreachable!("not elevated"),
            (Self::Web, false) => "hide-web-suggestions",
            (Self::Web, true) => "restore-web-suggestions",
        }
    }
    pub fn status(self) -> Result<Status> {
        match self {
            Self::Web => web()?.status(),
            Self::Drives => enhancements::DRIVES.status(),
            Self::Downloads => enhancements::downloads(),
        }
    }
    pub(crate) fn change(self) -> Result<Option<Change>> {
        if self == Self::Web && !registry::key_exists(Machine, r"Software\Sill\Backup\WebSearch")? {
            return Ok(None);
        }
        if self == Self::Downloads && !enhancements::tracked()? {
            return Ok(None);
        }
        let status = self.status()?;
        Ok(match status {
            Status::ReopenDownloads | Status::Active | Status::Interrupted | Status::Conflict => {
                Some(Change {
                    id: Id::Special(self),
                    before: if self == Self::Web {
                        State::Inherited
                    } else {
                        State::On
                    },
                    current: match status {
                        Status::Active => State::Off,
                        Status::Interrupted => State::Inherited,
                        _ => State::Other,
                    },
                    conflict: matches!(status, Status::Conflict | Status::ReopenDownloads),
                })
            }
            _ => None,
        })
    }
    pub fn set(self, restore: bool) -> Result<Outcome> {
        check(self.status()?, restore)?;
        if self == Self::Downloads {
            enhancements::ungroup(restore)?;
            crate::home::record(self.id(), if restore { "restore" } else { "off" });
            return Ok(Outcome::Set);
        }
        let result = run_step_elevated(self.step(restore))?;
        if result == Outcome::Set {
            ensure!(
                self.status()?
                    == if restore {
                        Status::Available
                    } else {
                        Status::Active
                    },
                "unexpected setting after write"
            );
            crate::home::record(self.id(), if restore { "restore" } else { "off" });
        }
        Ok(result)
    }
}

pub(crate) fn check(status: Status, restore: bool) -> Result<()> {
    ensure!(
        if restore {
            status.can_restore()
        } else {
            status == Status::Available
        },
        "setting unavailable or changed"
    );
    Ok(())
}

pub(crate) fn run_step(name: &str) -> Option<Result<()>> {
    for feature in [Feature::Web, Feature::Drives] {
        for restore in [true, false] {
            if feature.step(restore) == name {
                return Some(match feature {
                    Feature::Drives => enhancements::DRIVES
                        .run(restore)
                        .map(|()| shell::folders_changed()),
                    Feature::Downloads => unreachable!(),
                    Feature::Web => web()
                        .and_then(|w| w.run(restore))
                        .map(|()| shell::policies_changed()),
                });
            }
        }
    }
    None
}

const EXPLORER: &str = r"Software\Policies\Microsoft\Windows\Explorer";
const SEARCH: &str = r"Software\Policies\Microsoft\Windows\Windows Search";
const NAME: &str = "DisableSearchBoxSuggestions";

/// Only create a missing policy. The sole valid backup means the value was
/// absent, so restoration cannot inject data, even from a corrupted record.
struct Web {
    user: Hive,
    key: String,
    admin: Hive,
    backup: String,
    managed: bool,
    supported: bool,
}

fn web() -> Result<Web> {
    let sid = process::account(shell::desktop_process())?;
    let mut managed = registry::read(Machine, EXPLORER, NAME)?.is_some();
    for (h, key) in [
        (Machine, SEARCH.to_owned()),
        (Accounts, format!(r"{sid}\{SEARCH}")),
    ] {
        for name in ["DisableWebSearch", "ConnectedSearchUseWeb", "DisableSearch"] {
            managed |= registry::read(h, &key, name)?.is_some();
        }
    }
    let version = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let supported = registry::read(Machine, version, "InstallationType")?
        .is_some_and(|v| v.to_text() == "Client")
        && registry::read(Machine, version, "CurrentBuildNumber")?
            .and_then(|v| v.to_text().parse::<u32>().ok())
            .is_some_and(|n| n >= 22000);
    Ok(Web {
        user: Accounts,
        key: format!(r"{sid}\{EXPLORER}"),
        admin: Machine,
        backup: format!(r"Software\Sill\Backup\WebSearch\{sid}"),
        managed,
        supported,
    })
}

impl Web {
    fn status(&self) -> Result<Status> {
        use Status::*;
        let saved = registry::read(self.admin, &self.backup, NAME)?;
        let value = registry::read(self.user, &self.key, NAME)?;
        Ok(if let Some(b) = saved {
            if self.managed || b != Value::text("v1:absent:1") {
                Conflict
            } else if value.is_none() {
                Interrupted
            } else if value == Some(Value::dword(1)) {
                Active
            } else {
                Conflict
            }
        } else if self.managed || value.is_some() {
            Managed
        } else if !self.supported {
            Unsupported
        } else {
            Available
        })
    }
    fn run(&self, restore: bool) -> Result<()> {
        let status = self.status()?;
        check(status, restore)?;
        if restore {
            if status == Status::Active {
                registry::delete_value(self.user, &self.key, NAME)?;
            }
            ensure!(
                self.status()? == Status::Interrupted,
                "could not verify restored policy"
            );
            registry::delete_value(self.admin, &self.backup, NAME)?;
            registry::delete_key_if_empty(self.admin, &self.backup)?;
        } else {
            registry::write(self.admin, &self.backup, NAME, &Value::text("v1:absent:1"))?;
            ensure!(
                self.status()? == Status::Interrupted,
                "policy changed while backing up"
            );
            registry::write(self.user, &self.key, NAME, &Value::dword(1))?;
            ensure!(self.status()? == Status::Active, "could not verify policy");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Hive::User;

    #[test]
    fn web_policy_is_never_adopted_or_overwritten() -> Result<()> {
        let root = format!(
            r"Software\SillTest\web-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        ensure!(!registry::key_exists(User, &root)?, "occupied test key");
        let mut w = Web {
            user: User,
            admin: User,
            key: root.clone(),
            backup: format!(r"{root}\saved"),
            managed: false,
            supported: true,
        };
        w.run(false)?;
        assert_eq!(w.status()?, Status::Active);
        w.managed = true;
        assert!(w.run(true).is_err());
        w.managed = false;
        w.run(true)?;
        assert_eq!(registry::read(User, &root, NAME)?, None);
        registry::write(User, &root, NAME, &Value::dword(0))?;
        assert!(w.run(false).is_err());
        assert_eq!(registry::read(User, &root, NAME)?, Some(Value::dword(0)));
        registry::delete_value(User, &root, NAME)?;
        registry::delete_key_if_empty(User, &root)?;
        registry::delete_key_if_empty(User, r"Software\SillTest")?;
        assert!(run_step("hide-web-suggestions x").is_none());
        Ok(())
    }
}
