//! Only records with a Sill backup appear here. No registry path, value or
//! command is accepted from the caller when a record is restored.

use anyhow::Result;

use crate::context_menu::{self, Presenter, Scope};
use crate::{Outcome, folders, open_warning, personalization};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    Folder(folders::Setting),
    Personal(personalization::Setting),
    Menu(Presenter, Scope),
    Warning,
    Special(crate::special::Feature),
}

impl Id {
    pub fn name(self) -> &'static str {
        match self {
            Self::Folder(setting) => setting.id(),
            Self::Personal(setting) => setting.id(),
            Self::Menu(Presenter::V1, Scope::User) => "menu-v1-user",
            Self::Menu(Presenter::V2, Scope::User) => "menu-v2-user",
            Self::Menu(Presenter::V1, Scope::Machine) => "menu-v1-machine",
            Self::Menu(Presenter::V2, Scope::Machine) => "menu-v2-machine",
            Self::Warning => "open-warning",
            Self::Special(s) => s.id(),
        }
    }

    pub fn needs_admin(self) -> bool {
        matches!(
            self,
            Self::Menu(_, Scope::Machine)
                | Self::Warning
                | Self::Special(crate::special::Feature::Web | crate::special::Feature::Drives)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Details,
    List,
    Tiles,
    Content,
    Icons,
    On,
    Off,
    Left,
    Center,
    Hidden,
    Icon,
    Box,
    Label,
    Dark,
    Light,
    Inherited,
    Classic,
    Modern,
    Ask,
    Mixed,
    Quiet,
    Other,
}

impl State {
    pub fn switch(on: Option<bool>) -> Self {
        match on {
            Some(true) => Self::On,
            Some(false) => Self::Off,
            None => Self::Other,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Details => "details",
            Self::List => "list",
            Self::Tiles => "tiles",
            Self::Content => "content",
            Self::Icons => "icons",
            Self::On => "on",
            Self::Off => "off",
            Self::Left => "left",
            Self::Center => "center",
            Self::Hidden => "hidden",
            Self::Icon => "icon",
            Self::Box => "box",
            Self::Label => "label",
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Inherited => "inherited",
            Self::Classic => "classic",
            Self::Modern => "modern",
            Self::Ask => "ask",
            Self::Mixed => "mixed",
            Self::Quiet => "quiet",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub id: Id,
    pub before: State,
    pub current: State,
    /// A later change does not belong to us. Leave both it and the backup.
    pub conflict: bool,
}

/// Reading a damaged entry must not hide unrelated backups.
#[derive(Debug, Default)]
pub struct Inventory {
    pub items: Vec<Change>,
    pub errors: Vec<(Id, String)>,
}

impl Id {
    fn read(self) -> Result<Option<Change>> {
        match self {
            Self::Folder(s) => folders::change(s),
            Self::Personal(s) => s.change(),
            Self::Menu(p, scope) => context_menu::change(p, scope),
            Self::Warning => open_warning::change(),
            Self::Special(s) => s.change(),
        }
    }

    fn restore(self) -> Result<Outcome> {
        match self {
            Self::Folder(s) => s.restore().map(|()| Outcome::Set),
            Self::Personal(s) => s.restore().map(|()| Outcome::Set),
            Self::Menu(p, scope) => context_menu::restore(p, scope),
            Self::Warning => open_warning::restore(),
            Self::Special(s) => s.set(true),
        }
    }
}

pub fn list() -> Inventory {
    scan(Id::read)
}

fn scan(mut read: impl FnMut(Id) -> Result<Option<Change>>) -> Inventory {
    let menus = [Presenter::V1, Presenter::V2]
        .into_iter()
        .flat_map(|p| [Scope::User, Scope::Machine].map(|scope| Id::Menu(p, scope)));
    let mut inventory = Inventory::default();
    for id in folders::Setting::ALL
        .into_iter()
        .map(Id::Folder)
        .chain(personalization::Setting::catalog().map(Id::Personal))
        .chain(menus)
        .chain([Id::Warning])
        .chain(crate::special::Feature::ALL.map(Id::Special))
    {
        match read(id) {
            Ok(change) => inventory.items.extend(change),
            Err(e) => inventory.errors.push((id, format!("{e:#}"))),
        }
    }
    inventory
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResultKind {
    Restored,
    Skipped,
    Declined,
    Failed(String),
    NotRun,
}

pub type Report = Vec<(Id, ResultKind)>;

/// Preflight all selected entries. Recheck each immediately before writing,
/// since an earlier step may have waited for a permission prompt.
pub fn restore(items: &[Change]) -> Report {
    let report = execute(items, Id::read, Id::restore);
    for (id, result) in &report {
        if *result == ResultKind::Restored {
            match id {
                Id::Menu(..) => crate::home::record("context_menu", "restore"),
                Id::Warning => crate::home::record("open_warning", "restore"),
                _ => {}
            }
        }
    }
    report
}

fn execute(
    items: &[Change],
    mut read: impl FnMut(Id) -> Result<Option<Change>>,
    mut write: impl FnMut(Id) -> Result<Outcome>,
) -> Report {
    use ResultKind::*;
    let mut report: Report = items
        .iter()
        .map(|item| (item.id, if item.conflict { Skipped } else { NotRun }))
        .collect();
    let mut check = |item: &Change| match read(item.id) {
        Ok(Some(now)) if now == *item => Ok(()),
        Ok(_) => Err(Failed("setting changed since it was displayed".into())),
        Err(e) => Err(Failed(format!("{e:#}"))),
    };
    for (item, (_, result)) in items.iter().zip(&mut report) {
        if !item.conflict
            && let Err(error) = check(item)
        {
            *result = error;
            return report;
        }
    }
    for (item, (id, result)) in items.iter().zip(&mut report) {
        if item.conflict {
            continue;
        }
        *result = match check(item) {
            Err(error) => error,
            Ok(()) => match write(*id) {
                Ok(Outcome::Set) => Restored,
                Ok(Outcome::Declined) => Declined,
                Err(e) => Failed(format!("{e:#}")),
            },
        };
        if *result != Restored {
            break;
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::ResultKind::*;
    use super::*;
    use folders::Setting::*;

    fn entry(id: Id) -> Change {
        Change {
            id,
            before: State::Off,
            current: State::On,
            conflict: false,
        }
    }

    #[test]
    fn a_bad_backup_does_not_hide_its_neighbours() {
        let good = Id::Folder(Hidden);
        let broken = Id::Folder(Extensions);
        let inventory = scan(|id| {
            if id == broken {
                anyhow::bail!("invalid backup");
            }
            Ok((id == good).then(|| entry(id)))
        });
        assert_eq!(inventory.items, [entry(good)]);
        assert_eq!(inventory.errors, [(broken, "invalid backup".to_owned())]);
    }

    #[test]
    fn report_preserves_skips_and_stops_at_a_declined_or_failed_step() {
        let a = Id::Folder(Hidden);
        let b = Id::Folder(Recent);
        let c = Id::Menu(Presenter::V2, Scope::Machine);
        let d = Id::Warning;
        let mut items = [a, b, c, d].map(entry);
        items[1].conflict = true;
        for failure in [false, true] {
            let mut wrote = Vec::new();
            let results = execute(
                &items,
                |id| Ok(Some(entry(id))),
                |id| {
                    wrote.push(id);
                    if id == c {
                        if failure {
                            anyhow::bail!("busy");
                        }
                        return Ok(Outcome::Declined);
                    }
                    Ok(Outcome::Set)
                },
            );
            assert_eq!(wrote, [a, c]);
            let stop = if failure {
                Failed("busy".into())
            } else {
                Declined
            };
            assert_eq!(
                results,
                [(a, Restored), (b, Skipped), (c, stop), (d, NotRun)]
            );
        }
    }

    #[test]
    fn no_writes_on_stale_confirmation_and_no_overwriting_a_later_change() {
        let a = Id::Folder(Extensions);
        let b = Id::Folder(Hidden);
        for changed_at in [1, 2] {
            let mut reads = 0;
            let mut writes = Vec::new();
            let result = execute(
                &[entry(a), entry(b)],
                |id| {
                    if id == b {
                        reads += 1;
                        if reads == changed_at {
                            return Ok(None);
                        }
                    }
                    Ok(Some(entry(id)))
                },
                |id| {
                    writes.push(id);
                    Ok(Outcome::Set)
                },
            );
            assert_eq!(writes, if changed_at == 1 { vec![] } else { vec![a] });
            assert!(matches!(result[1].1, Failed(_)));
        }
    }
}
