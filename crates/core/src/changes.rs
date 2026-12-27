//! Only records with a Sill backup appear here. No registry path, value or
//! command is accepted from the caller when a record is restored.

use anyhow::{Result, ensure};

use crate::context_menu::{self, Presenter, Scope};
use crate::{Outcome, folders, open_warning};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Id {
    Folder(folders::Setting),
    Menu(Presenter, Scope),
    Warning,
}

impl Id {
    pub fn name(self) -> &'static str {
        match self {
            Self::Folder(setting) => setting.id(),
            Self::Menu(Presenter::V1, Scope::User) => "menu-v1-user",
            Self::Menu(Presenter::V2, Scope::User) => "menu-v2-user",
            Self::Menu(Presenter::V1, Scope::Machine) => "menu-v1-machine",
            Self::Menu(Presenter::V2, Scope::Machine) => "menu-v2-machine",
            Self::Warning => "open-warning",
        }
    }

    pub fn needs_admin(self) -> bool {
        matches!(self, Self::Menu(_, Scope::Machine) | Self::Warning)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    Off,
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
            Self::On => "on",
            Self::Off => "off",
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

pub fn list() -> Result<Vec<Change>> {
    let mut items = Vec::new();
    folders::changes(&mut items)?;
    context_menu::changes(&mut items)?;
    items.extend(open_warning::change()?);
    Ok(items)
}

/// Restore only the items the user saw, in order. Stop on the first failure
/// or cancellation. Completed steps have already cleared their own backups.
pub fn restore(items: &[Change]) -> Result<Outcome> {
    ensure!(
        !items.iter().any(|item| item.conflict),
        "setting changed outside Sill"
    );
    let current = list()?;
    ensure!(
        items.iter().all(|item| current.contains(item)),
        "settings changed after the list was opened, review them again"
    );
    for item in items {
        let result = match item.id {
            Id::Folder(setting) => {
                setting.restore()?;
                Outcome::Set
            }
            Id::Menu(presenter, scope) => context_menu::restore(presenter, scope)?,
            Id::Warning => open_warning::restore()?,
        };
        if result == Outcome::Declined {
            return Ok(result);
        }
    }
    Ok(Outcome::Set)
}
