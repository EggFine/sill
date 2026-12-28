//! The "Open File - Security Warning" Windows shows before it runs a
//! program that came from the internet and has no valid signature.
//!
//! The policy `LowRiskFileTypes` lists the kinds of file Windows opens
//! without asking. It leaves the mark that says where a file came from, so
//! what else goes by that mark (SmartScreen, Office's protected view) still
//! does. The other ways are blunter: `SaveZoneInformation` stops marking
//! downloads and does nothing for those there are, and the internet zone's
//! 1806 covers every kind of file.
//!
//! The policy is the user's, under a key only administrators may write.

use anyhow::{Result, ensure};

use crate::changes::{Change, Id, State};
use crate::sys::registry::{self, Hive, Value};
use crate::sys::{process, shell};
use crate::{Outcome, run_step_elevated};

/// The programs people download and start themselves. Scripts and screen
/// savers (`.js`, `.vbs`, `.scr`…) are left out: they are rarely meant to be
/// opened, and are what a disguised attachment tends to be.
pub const KINDS: [&str; 4] = [".exe", ".msi", ".bat", ".cmd"];

const POLICIES: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Associations";
const LOW: &str = "LowRiskFileTypes";
/// The lists that count over [`LOW`] for a kind that is in both.
const STRICTER: [&str; 2] = ["HighRiskFileTypes", "ModRiskFileTypes"];

/// Where the list that was there and the one Sill put in its place are kept,
/// under the account's SID. In the machine's hive, which only administrators
/// may change: what is kept is written back with their rights.
const BACKUP_KEY: &str = r"Software\Sill\Backup\OpenFileWarning";
const WAS: &str = "Was";
const WRITTEN: &str = "Written";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    /// Whether Windows asks before it opens any of [`KINDS`].
    pub asks: bool,
    /// Some of the four kinds still prompt, others do not.
    pub partial: bool,
    /// A machine list or a stricter rule determines the outcome.
    pub managed: bool,
}

impl Status {
    pub fn state(self) -> State {
        if self.partial {
            State::Mixed
        } else if self.asks {
            State::Ask
        } else {
            State::Quiet
        }
    }
}

/// Reads whether Windows asks. Changes nothing.
pub fn status() -> Result<Status> {
    let user = user_policies()?;
    let read = |name| -> Result<[Option<String>; 2]> {
        let text = |hive, key: &str| -> Result<Option<String>> {
            Ok(registry::read(hive, key, name)?.map(|value| value.to_text()))
        };
        Ok([text(Hive::Machine, POLICIES)?, text(Hive::Accounts, &user)?])
    };
    let mut stricter = Vec::new();
    for name in STRICTER {
        stricter.extend(read(name)?.into_iter().flatten());
    }
    Ok(resolve(read(LOW)?, &stricter))
}

/// Sets whether Windows asks, with administrator rights. Shows at once.
pub fn set(asks: bool) -> Result<Outcome> {
    let current = status()?;
    if current.asks == asks && !(asks && change()?.is_some()) {
        return Ok(Outcome::Set);
    }
    ensure!(
        !current.managed,
        "another policy on this computer decides this"
    );
    let step = if asks { Step::Ask } else { Step::Quiet };
    if run_step_elevated(step.name())? == Outcome::Declined {
        return Ok(Outcome::Declined);
    }
    ensure!(
        status()?.asks == asks,
        "another policy on this computer decides this"
    );
    crate::home::record("open_warning", if asks { "ask" } else { "quiet" });
    Ok(Outcome::Set)
}

/// The policies of the account whose desktop this is. An elevated copy may
/// run as another account, the administrator's who gave the permission.
fn user_policies() -> Result<String> {
    Ok(format!(r"{}\{POLICIES}", desktop_account()?))
}

fn desktop_account() -> Result<String> {
    process::account(shell::desktop_process())
}

/// The kinds in a list, in lower case.
fn kinds(list: &str) -> impl Iterator<Item = String> {
    list.split(';')
        .map(|kind| kind.trim().to_ascii_lowercase())
        .filter(|kind| !kind.is_empty())
}

/// Whether Windows asks, by the machine's and the user's low-risk lists (the
/// machine's counts where there is one) and the lists that count over them.
fn resolve([machine, user]: [Option<String>; 2], stricter: &[String]) -> Status {
    let machine_list = machine.is_some();
    let low: Vec<String> = kinds(&machine.or(user).unwrap_or_default()).collect();
    let strict: Vec<String> = stricter.iter().flat_map(|list| kinds(list)).collect();
    let covered = |kind: &str| strict.iter().any(|each| each == kind);
    let quiet = KINDS
        .iter()
        .filter(|kind| low.iter().any(|each| each == **kind) && !covered(kind))
        .count();
    Status {
        asks: quiet != KINDS.len(),
        partial: quiet > 0 && quiet < KINDS.len(),
        managed: machine_list || KINDS.iter().any(|kind| covered(kind)),
    }
}

pub(crate) fn change() -> Result<Option<Change>> {
    let account = desktop_account()?;
    let backup = format!(r"{BACKUP_KEY}\{account}");
    let Some(written) = registry::read(Hive::Machine, &backup, WRITTEN)? else {
        return Ok(None);
    };
    let was = registry::read(Hive::Machine, &backup, WAS)?;
    let now = registry::read(Hive::Accounts, &format!(r"{account}\{POLICIES}"), LOW)?;
    Ok(Some(Change {
        id: Id::Warning,
        before: resolve([None, was.as_ref().map(Value::to_text)], &[]).state(),
        current: status()?.state(),
        conflict: now.as_ref() != Some(&written) && now != was,
    }))
}

pub(crate) fn restore() -> Result<Outcome> {
    ensure!(
        change()?.is_some_and(|item| !item.conflict),
        "warning backup changed"
    );
    run_step_elevated(Step::Restore.name())
}

/// `list` with [`KINDS`] in it, after what it had.
fn with_kinds(list: &str) -> String {
    let had: Vec<String> = kinds(list).collect();
    let new = KINDS.iter().filter(|kind| !had.iter().any(|h| h == *kind));
    let old = list
        .split(';')
        .map(str::trim)
        .filter(|kind| !kind.is_empty());
    old.chain(new.copied()).collect::<Vec<_>>().join(";")
}

/// `list` without those of [`KINDS`] that `was` did not have.
fn without_kinds(list: &str, was: &str) -> String {
    let was: Vec<String> = kinds(was).collect();
    let ours = |kind: &str| {
        let kind = kind.to_ascii_lowercase();
        KINDS.contains(&kind.as_str()) && !was.contains(&kind)
    };
    let kept = list
        .split(';')
        .map(str::trim)
        .filter(|kind| !kind.is_empty() && !ours(kind));
    kept.collect::<Vec<_>>().join(";")
}

/// What putting the list back takes, by the one there is now, the one there
/// was, and the one Sill wrote: `None` for no list at all.
fn put_back(now: &Value, was: Option<Value>, written: Option<&Value>) -> Option<Value> {
    // Untouched since: exactly what was there.
    if written == Some(now) || was.as_ref() == Some(now) {
        return was;
    }
    // Changed since, or never Sill's: only the kinds go.
    let was = was.map(|was| was.to_text()).unwrap_or_default();
    let list = without_kinds(&now.to_text(), &was);
    (!list.is_empty()).then(|| Value::text(&list))
}

/// One change to the policy, made with administrator rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Quiet,
    Ask,
    Restore,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Step::Quiet => "open-warning-quiet",
            Step::Ask => "open-warning-ask",
            Step::Restore => "open-warning-restore",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        [Step::Quiet, Step::Ask, Step::Restore]
            .into_iter()
            .find(|step| step.name() == name)
    }

    pub(crate) fn run(self) -> Result<()> {
        let account = desktop_account()?;
        let policies = format!(r"{account}\{POLICIES}");
        let backup = format!(r"{BACKUP_KEY}\{account}");
        // Check again after the UAC prompt. Restoring our own unchanged
        // entry remains possible when a machine policy now takes precedence.
        if self == Step::Restore {
            ensure!(
                change()?.is_some_and(|item| !item.conflict),
                "warning backup changed"
            );
        } else {
            ensure!(
                !status()?.managed,
                "another policy on this computer decides this"
            );
        }
        match self {
            Step::Quiet => quiet(Hive::Accounts, &policies, Hive::Machine, &backup)?,
            Step::Ask | Step::Restore => ask(Hive::Accounts, &policies, Hive::Machine, &backup)?,
        }
        for key in [BACKUP_KEY, r"Software\Sill\Backup", r"Software\Sill"] {
            registry::delete_key_if_empty(Hive::Machine, key)?;
        }
        shell::policies_changed();
        Ok(())
    }
}

fn quiet(hive: Hive, policies: &str, backup_hive: Hive, backup: &str) -> Result<()> {
    let now = registry::read(hive, policies, LOW)?;
    let list = with_kinds(&now.as_ref().map(Value::to_text).unwrap_or_default());
    let list = Value::text(&list);
    if let Some(written) = registry::read(backup_hive, backup, WRITTEN)? {
        if now.as_ref() == Some(&written) {
            return Ok(());
        }
        ensure!(
            now == registry::read(backup_hive, backup, WAS)?,
            "warning policy changed outside Sill"
        );
    } else {
        // WRITTEN commits the snapshot, including an originally absent WAS.
        if let Some(now) = &now {
            registry::write(backup_hive, backup, WAS, now)?;
        } else {
            registry::delete_value(backup_hive, backup, WAS)?;
        }
        ensure!(
            registry::read(backup_hive, backup, WAS)? == now,
            "warning backup failed"
        );
        registry::write(backup_hive, backup, WRITTEN, &list)?;
    }
    registry::write(hive, policies, LOW, &list)
}

fn ask(hive: Hive, policies: &str, backup_hive: Hive, backup: &str) -> Result<()> {
    if let Some(now) = registry::read(hive, policies, LOW)? {
        let was = registry::read(backup_hive, backup, WAS)?;
        let written = registry::read(backup_hive, backup, WRITTEN)?;
        let restored = put_back(&now, was, written.as_ref());
        match &restored {
            Some(list) => registry::write(hive, policies, LOW, list)?,
            None => {
                registry::delete_value(hive, policies, LOW)?;
                registry::delete_key_if_empty(hive, policies)?;
            }
        }
        ensure!(
            registry::read(hive, policies, LOW)? == restored,
            "warning restore failed"
        );
    }
    registry::delete_key(backup_hive, backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OURS: &str = ".exe;.msi;.bat;.cmd";

    fn list(text: &str) -> Option<String> {
        Some(text.into())
    }

    fn asks(lists: [Option<String>; 2], stricter: &[String]) -> bool {
        resolve(lists, stricter).asks
    }

    #[test]
    fn mixed_and_managed_settings_are_distinct() {
        let some = resolve([None, list(".cmd")], &[]);
        assert_eq!(some.state(), State::Mixed);
        assert!(!some.managed);
        let stricter = resolve([None, list(OURS)], &[".exe".into()]);
        assert!(stricter.managed && stricter.partial);
        assert!(resolve([list(""), list(OURS)], &[]).managed);
        assert!(!resolve([None, list(OURS)], &[".js".into()]).managed);
    }

    #[test]
    fn windows_asks_unless_every_kind_is_low_risk() {
        assert!(asks([None, None], &[]));
        assert!(asks([None, list(".exe")], &[]));
        assert!(!asks([None, list(OURS)], &[]));
        assert!(!asks([None, list(" .CMD; .Exe;.txt;.bat ;.msi;")], &[]));
    }

    #[test]
    fn other_policies_count_over_the_users_list() {
        assert!(asks([list(".txt"), list(OURS)], &[]));
        assert!(!asks([list(OURS), None], &[]));
        assert!(asks([None, list(OURS)], &[".js;.EXE".into()]));
        assert!(!asks([None, list(OURS)], &[".js".into()]));
    }

    #[test]
    fn a_list_that_was_there_keeps_its_kinds() {
        assert_eq!(with_kinds(""), OURS);
        assert_eq!(with_kinds(".txt;.EXE;"), ".txt;.EXE;.msi;.bat;.cmd");
        assert_eq!(with_kinds(OURS), OURS);
    }

    #[test]
    fn putting_back_an_untouched_list_gives_exactly_what_was_there() {
        let ours = Value::text(OURS);
        assert_eq!(put_back(&ours, None, Some(&ours)), None);
        let was = Some(Value::text(".txt; .EXE;"));
        assert_eq!(put_back(&ours, was.clone(), Some(&ours)), was);
    }

    #[test]
    fn putting_back_a_list_changed_since_takes_out_only_sills_kinds() {
        let written = Value::text(".txt;.EXE;.msi;.bat;.cmd");
        let now = Value::text(".txt;.EXE;.msi;.bat;.cmd;.zip");
        let was = Some(Value::text(".txt;.EXE"));
        assert_eq!(
            put_back(&now, was, Some(&written)),
            Some(Value::text(".txt;.EXE;.zip"))
        );
        // Without a backup, as when something else wrote the list.
        assert_eq!(put_back(&Value::text(OURS), None, None), None);
    }

    #[test]
    fn the_registry_ends_as_it_began() {
        let root = format!(r"Software\SillTest\warning-{}", std::process::id());
        let (policies, backup) = (format!(r"{root}\policies"), format!(r"{root}\backup"));
        let hive = Hive::User;
        let read = || registry::read(hive, &policies, LOW).unwrap();
        for was in [None, Some(Value::text(".TXT;.exe;"))] {
            if let Some(was) = &was {
                registry::write(hive, &policies, LOW, was).unwrap();
            }
            quiet(hive, &policies, hive, &backup).unwrap();
            quiet(hive, &policies, hive, &backup).unwrap();
            assert_eq!(registry::read(hive, &backup, WAS).unwrap(), was);
            assert!(!asks([None, read().map(|v| v.to_text())], &[]));
            ask(hive, &policies, hive, &backup).unwrap();
            assert_eq!(read(), was);
            assert!(!registry::key_exists(hive, &backup).unwrap());
        }
        registry::delete_key(hive, &policies).unwrap();
        registry::delete_key(hive, &root).unwrap();
        registry::delete_key_if_empty(hive, r"Software\SillTest").unwrap();
    }

    #[test]
    fn an_elevated_copy_knows_both_steps() {
        for step in [Step::Quiet, Step::Ask, Step::Restore] {
            assert_eq!(Step::from_name(step.name()), Some(step));
        }
        assert_eq!(Step::from_name("open-warning"), None);
    }
}
