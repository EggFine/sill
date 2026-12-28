//! The File Explorer context menu: Windows 11's own, or the classic one.
//!
//! Explorer asks COM for a "context menu presenter" and falls back to the
//! classic menu when it cannot be made. Blanking the component's
//! `InProcServer32` is what brings the classic menu back. Which component it
//! asks for depends on a Windows feature ([`PRESENTER_FEATURE`]):
//! [`Presenter::V1`] with the feature off, [`Presenter::V2`] with it on.
//!
//! COM ignores per-user registrations in an elevated process, so under an
//! account whose Explorer runs elevated (the built-in Administrator) only
//! the machine's registration counts. Elsewhere the user's is enough, and
//! needs no administrator rights.

use anyhow::{Context as _, Result, ensure};

use crate::changes::{Change, Id, State};
use crate::sys::registry::{self, Hive, Value};
use crate::sys::{feature, process, shell};
use crate::{Outcome, run_step_elevated};

/// The Windows feature that moves Explorer from [`Presenter::V1`] to
/// [`Presenter::V2`], as named in shell32 and explorerframe (build 26340).
const PRESENTER_FEATURE: u32 = 60_813_048;

/// Where the servers Sill blanked are kept, a value for each component. In
/// the registry rather than in a file because the machine's is written back
/// with administrator rights: only administrators may change it here.
const BACKUP_KEY: &str = r"Software\Sill\Backup\InProcServer32";

/// The COM component that draws Windows 11's context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presenter {
    /// The one Windows 11 came with.
    V1,
    /// The one newer builds use, whose menu ends in "Customize menu".
    V2,
}

impl Presenter {
    pub fn clsid(self) -> &'static str {
        match self {
            Presenter::V1 => "{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}",
            Presenter::V2 => "{51668040-5e31-4023-bbe3-149163bd80f1}",
        }
    }

    fn class_key(self) -> String {
        format!(r"Software\Classes\CLSID\{}", self.clsid())
    }

    fn server_key(self) -> String {
        format!(r"{}\InProcServer32", self.class_key())
    }

    /// The server this component has in an untouched Windows 11, for when
    /// there is no backup. Both have the same one, so the other's is copied,
    /// letter for letter, if it is still there.
    fn windows_own_server(self) -> Result<Value> {
        let path = shell::system_directory().join("Windows.UI.FileExplorer.dll");
        ensure!(
            path.is_file(),
            "there is no backup, and {} is not there",
            path.display()
        );
        let path = path.to_string_lossy();
        let other = match self {
            Presenter::V1 => Presenter::V2,
            Presenter::V2 => Presenter::V1,
        };
        let others = registry::read(Hive::Machine, &other.server_key(), "")?;
        Ok(others
            .filter(|server| server.to_text().eq_ignore_ascii_case(&path))
            .unwrap_or_else(|| Value::text(&path)))
    }
}

/// Which menu a right click opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Modern,
    Classic,
}

/// How the context menu is set, as the registry has it now. Explorer reads
/// it when it starts, so a change shows once Explorer has restarted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub style: Style,
    /// The component Explorer asks for; `None` on a Windows without the
    /// modern menu, which always shows the classic one.
    pub presenter: Option<Presenter>,
    /// Whether Explorer runs elevated, and so ignores per-user settings.
    pub explorer_elevated: bool,
    /// Switching back may need a machine restore even for a regular desktop.
    pub affects_machine: bool,
    pub restart_pending: bool,
}

/// Reads how the context menu is set. Changes nothing.
pub fn status() -> Result<Status> {
    let mut status = resolve(Facts::read()?);
    if let Some(pid) = shell::desktop_process() {
        let saved = registry::read(Hive::User, PENDING, "ContextMenu")?;
        status.restart_pending = pending(saved.as_ref(), pid, status.style);
    }
    Ok(status)
}

const PENDING: &str = r"Software\Sill\Pending";

// The PID limits this reminder to the desktop that actually needs a
// restart. Merely checking status never cleans up or writes a setting.
fn marker(pid: u32, style: Style) -> Value {
    Value::text(&format!("{pid}:{style:?}"))
}

fn pending(saved: Option<&Value>, pid: u32, style: Style) -> bool {
    saved == Some(&marker(pid, style))
}

fn apply(steps: &[Step]) -> Result<Outcome> {
    if steps.is_empty() {
        return Ok(Outcome::Set);
    }
    let desktop = shell::desktop_process();
    let before = status()?;
    for step in steps {
        if step.scope == Scope::User {
            step.run()?;
        } else if run_step_elevated(step.name())? == Outcome::Declined {
            return Ok(Outcome::Declined);
        }
        let now = status()?;
        if let Some(pid) = desktop
            && shell::desktop_process() == desktop
            && now.style != before.style
        {
            if before.restart_pending {
                registry::delete_value(Hive::User, PENDING, "ContextMenu")?;
                registry::delete_key_if_empty(Hive::User, PENDING)?;
            } else {
                registry::write(Hive::User, PENDING, "ContextMenu", &marker(pid, now.style))?;
            }
        }
    }
    Ok(Outcome::Set)
}

/// Sets which menu opens, asking for administrator rights when the machine's
/// registration has to change. Explorer has to restart to show it.
pub fn set(style: Style) -> Result<Outcome> {
    let facts = Facts::read()?;
    ensure!(
        style == Style::Classic || resolve(facts).presenter.is_some(),
        "this version of Windows has only the classic menu"
    );
    // The machine's first (see `plan`): declined there, nothing has changed.
    if apply(&plan(facts, style))? == Outcome::Declined {
        return Ok(Outcome::Declined);
    }
    ensure!(
        status()?.style == style,
        "Windows kept the menu it had; other software may be setting it"
    );
    if resolve(facts).style != style {
        crate::home::record(
            "context_menu",
            if style == Style::Classic {
                "classic"
            } else {
                "modern"
            },
        );
    }
    Ok(Outcome::Set)
}

/// Whose registration it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    User,
    Machine,
}

impl Scope {
    fn hive(self) -> Hive {
        match self {
            Scope::User => Hive::User,
            Scope::Machine => Hive::Machine,
        }
    }
}

/// How one hive registers a component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Registration {
    Missing,
    /// Registered with no server, so that it cannot be made.
    Blank,
    Present,
}

impl Registration {
    fn read(hive: Hive, presenter: Presenter) -> Result<Self> {
        let key = presenter.server_key();
        Ok(match registry::read(hive, &key, "")? {
            Some(server) if !server.is_blank() => Registration::Present,
            Some(_) => Registration::Blank,
            None if registry::key_exists(hive, &key)? => Registration::Blank,
            None => Registration::Missing,
        })
    }
}

#[derive(Clone, Copy, Debug)]
struct Registrations {
    user: Registration,
    machine: Registration,
}

impl Registrations {
    fn read(presenter: Presenter) -> Result<Self> {
        Ok(Self {
            user: Registration::read(Hive::User, presenter)?,
            machine: Registration::read(Hive::Machine, presenter)?,
        })
    }

    /// The registration COM goes by: the user's over the machine's, unless
    /// the process is elevated.
    fn effective(self, elevated: bool) -> Registration {
        if elevated || self.user == Registration::Missing {
            self.machine
        } else {
            self.user
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Facts {
    v1: Registrations,
    v2: Registrations,
    /// `None` when Windows has no setting for the feature.
    v2_feature: Option<bool>,
    explorer_elevated: bool,
}

impl Facts {
    fn read() -> Result<Self> {
        Ok(Self {
            v1: Registrations::read(Presenter::V1)?,
            v2: Registrations::read(Presenter::V2)?,
            v2_feature: feature::enabled(PRESENTER_FEATURE),
            // With no Explorer running, as it would run for this user.
            explorer_elevated: match shell::desktop_process() {
                Some(pid) => process::runs_elevated(pid)?,
                None => false,
            },
        })
    }

    fn of(&self, presenter: Presenter) -> Registrations {
        match presenter {
            Presenter::V1 => self.v1,
            Presenter::V2 => self.v2,
        }
    }
}

fn resolve(facts: Facts) -> Status {
    let has_v1 = facts.v1.machine != Registration::Missing;
    let has_v2 = facts.v2.machine != Registration::Missing;
    // Without a setting for the feature, a Windows that has the newer
    // component is taken to use it.
    let presenter = match (has_v1, has_v2, facts.v2_feature) {
        (_, true, Some(true) | None) => Some(Presenter::V2),
        (true, _, _) => Some(Presenter::V1),
        (false, true, Some(false)) | (false, false, _) => None,
    };
    let registration = presenter.map(|p| facts.of(p).effective(facts.explorer_elevated));
    Status {
        style: if registration == Some(Registration::Present) {
            Style::Modern
        } else {
            Style::Classic
        },
        presenter,
        explorer_elevated: facts.explorer_elevated,
        affects_machine: facts.explorer_elevated
            || presenter.is_some_and(|p| {
                registration == Some(Registration::Blank)
                    && facts.of(p).machine == Registration::Blank
            }),
        restart_pending: false,
    }
}

/// The steps that take `facts` to `style`, the machine's before the user's.
fn plan(facts: Facts, style: Style) -> Vec<Step> {
    let now = resolve(facts);
    let Some(presenter) = now.presenter.filter(|_| now.style != style) else {
        return Vec::new();
    };
    let step = |scope, action| Step {
        scope,
        action,
        presenter,
    };
    match style {
        Style::Classic if facts.explorer_elevated => vec![step(Scope::Machine, Action::Blank)],
        Style::Classic => vec![step(Scope::User, Action::Blank)],
        Style::Modern => {
            let is = facts.of(presenter);
            let mut steps = Vec::new();
            if is.machine == Registration::Blank {
                steps.push(step(Scope::Machine, Action::Restore));
            }
            if is.user == Registration::Blank && !facts.explorer_elevated {
                steps.push(step(Scope::User, Action::Restore));
            }
            steps
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// Keep the server and blank it.
    Blank,
    /// Put back what was kept.
    Restore,
}

/// One change to one registration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    scope: Scope,
    action: Action,
    presenter: Presenter,
}

impl Step {
    /// The machine's steps, the only ones that need administrator rights, by
    /// name.
    const ELEVATED: [(&'static str, Action, Presenter); 4] = [
        ("context-menu-blank-v1", Action::Blank, Presenter::V1),
        ("context-menu-blank-v2", Action::Blank, Presenter::V2),
        ("context-menu-restore-v1", Action::Restore, Presenter::V1),
        ("context-menu-restore-v2", Action::Restore, Presenter::V2),
    ];

    fn name(self) -> &'static str {
        Self::ELEVATED
            .iter()
            .find(|(_, action, presenter)| (*action, *presenter) == (self.action, self.presenter))
            .map_or("", |(name, ..)| name)
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ELEVATED
            .iter()
            .find(|(its, ..)| *its == name)
            .map(|(_, action, presenter)| Step {
                scope: Scope::Machine,
                action: *action,
                presenter: *presenter,
            })
    }

    pub(crate) fn run(self) -> Result<()> {
        match (self.scope, self.action) {
            (Scope::Machine, Action::Blank) => self.blank_machine(),
            (Scope::Machine, Action::Restore) => self.restore_machine(),
            (Scope::User, Action::Blank) => self.blank_user(),
            (Scope::User, Action::Restore) => self.restore_user(),
        }
    }

    fn kept(self) -> Result<Option<Value>> {
        registry::read(self.scope.hive(), BACKUP_KEY, self.presenter.clsid())
    }

    fn missing_name(self) -> String {
        format!("Missing-{}", self.presenter.clsid())
    }

    fn was_missing(self) -> Result<bool> {
        Ok(self.scope == Scope::User
            && registry::read(Hive::User, BACKUP_KEY, &self.missing_name())?
                == Some(Value::dword(1)))
    }

    fn change(self) -> Result<Option<Change>> {
        let before = if self.kept()?.is_some() {
            State::Modern
        } else if self.was_missing()? {
            State::Inherited
        } else {
            return Ok(None);
        };
        let value = registry::read(self.scope.hive(), &self.presenter.server_key(), "")?;
        Ok(Some(Change {
            id: Id::Menu(self.presenter, self.scope),
            before,
            current: match value.as_ref() {
                Some(server) if server.is_blank() => State::Classic,
                Some(_) => State::Modern,
                None => State::Inherited,
            },
            conflict: value != Some(Value::text("")),
        }))
    }

    /// Keeps the server there is, before it is blanked.
    fn keep(self, server: &Value) -> Result<()> {
        let name = self.presenter.clsid();
        ensure!(
            self.kept()?.is_none() && !self.was_missing()?,
            "menu backup already exists"
        );
        registry::write(self.scope.hive(), BACKUP_KEY, name, server)?;
        ensure!(
            self.kept()?.as_ref() == Some(server),
            "the backup does not read back as it was written"
        );
        Ok(())
    }

    /// Lets go of what was kept, once it is back in its place.
    fn forget(self) -> Result<()> {
        registry::delete_value(self.scope.hive(), BACKUP_KEY, self.presenter.clsid())?;
        if self.scope == Scope::User {
            registry::delete_value(Hive::User, BACKUP_KEY, &self.missing_name())?;
        }
        for key in [BACKUP_KEY, r"Software\Sill\Backup", r"Software\Sill"] {
            registry::delete_key_if_empty(self.scope.hive(), key)?;
        }
        Ok(())
    }

    fn blank_machine(self) -> Result<()> {
        let key = self.presenter.server_key();
        let server = registry::read(Hive::Machine, &key, "")?
            .filter(|server| !server.is_blank())
            .context("the menu component has no server to keep")?;
        self.keep(&server)?;
        registry::write_protected(&key, "", &Value::text(""))
    }

    fn restore_machine(self) -> Result<()> {
        if let Some(change) = self.change()? {
            ensure!(!change.conflict, "machine menu changed outside Sill");
        }
        let server = match self.kept()? {
            Some(server) => server,
            // Blanked by something other than Sill.
            None => self.presenter.windows_own_server()?,
        };
        registry::write_protected(&self.presenter.server_key(), "", &server)?;
        ensure!(
            registry::read(Hive::Machine, &self.presenter.server_key(), "")? == Some(server),
            "menu restore failed"
        );
        self.forget()
    }

    fn blank_user(self) -> Result<()> {
        let key = self.presenter.server_key();
        match registry::read(Hive::User, &key, "")? {
            Some(server) => {
                ensure!(!server.is_blank(), "menu already changed");
                self.keep(&server)?;
            }
            None => {
                ensure!(self.kept()?.is_none(), "menu backup already exists");
                registry::write(
                    Hive::User,
                    BACKUP_KEY,
                    &self.missing_name(),
                    &Value::dword(1),
                )?;
                ensure!(self.was_missing()?, "menu backup failed");
            }
        }
        registry::write(Hive::User, &key, "", &Value::text(""))
    }

    fn restore_user(self) -> Result<()> {
        let key = self.presenter.server_key();
        if let Some(change) = self.change()? {
            ensure!(!change.conflict, "user menu changed outside Sill");
        }
        let saved = self.kept()?;
        if let Some(server) = &saved {
            registry::write(Hive::User, &key, "", server)?;
        } else {
            // Keep other named values and subkeys added by other programs.
            registry::delete_value(Hive::User, &key, "")?;
            registry::delete_key_if_empty(Hive::User, &key)?;
            registry::delete_key_if_empty(Hive::User, &self.presenter.class_key())?;
        }
        ensure!(
            registry::read(Hive::User, &key, "")? == saved,
            "menu restore failed"
        );
        self.forget()
    }
}

pub(crate) fn change(presenter: Presenter, scope: Scope) -> Result<Option<Change>> {
    Step {
        scope,
        presenter,
        action: Action::Restore,
    }
    .change()
}

pub(crate) fn restore(presenter: Presenter, scope: Scope) -> Result<Outcome> {
    let step = Step {
        scope,
        presenter,
        action: Action::Restore,
    };
    let change = step.change()?.context("menu backup no longer exists")?;
    ensure!(!change.conflict, "menu changed outside Sill");
    apply(&[step])
}

#[cfg(test)]
mod tests {
    use super::Registration::{Blank, Missing, Present};
    use super::*;

    fn facts(v1: [Registration; 2], v2: [Registration; 2]) -> Facts {
        let both = |[user, machine]: [Registration; 2]| Registrations { user, machine };
        Facts {
            v1: both(v1),
            v2: both(v2),
            v2_feature: None,
            explorer_elevated: false,
        }
    }

    /// `facts` once `steps` have run.
    fn after(mut facts: Facts, steps: &[Step]) -> Facts {
        for step in steps {
            let is = match step.presenter {
                Presenter::V1 => &mut facts.v1,
                Presenter::V2 => &mut facts.v2,
            };
            match (step.scope, step.action) {
                (Scope::Machine, Action::Blank) => is.machine = Blank,
                (Scope::Machine, Action::Restore) => is.machine = Present,
                (Scope::User, Action::Blank) => is.user = Blank,
                (Scope::User, Action::Restore) => is.user = Missing,
            }
        }
        facts
    }

    #[test]
    fn pending_follows_only_the_same_desktop_and_requested_style() {
        let saved = marker(72, Style::Classic);
        assert!(pending(Some(&saved), 72, Style::Classic));
        assert!(!pending(Some(&saved), 73, Style::Classic));
        assert!(!pending(Some(&saved), 72, Style::Modern));
        assert!(!pending(None, 72, Style::Classic));
    }

    #[test]
    fn windows_10_has_only_the_classic_menu() {
        let facts = facts([Missing, Missing], [Missing, Missing]);
        let status = resolve(facts);
        assert_eq!((status.style, status.presenter), (Style::Classic, None));
        assert_eq!(plan(facts, Style::Classic), []);
    }

    #[test]
    fn an_untouched_windows_11_shows_the_modern_menu() {
        let status = resolve(facts([Missing, Present], [Missing, Missing]));
        assert_eq!(
            (status.style, status.presenter),
            (Style::Modern, Some(Presenter::V1))
        );
    }

    #[test]
    fn a_blank_user_registration_brings_the_classic_menu_back() {
        assert_eq!(
            resolve(facts([Blank, Present], [Missing, Missing])).style,
            Style::Classic
        );
    }

    #[test]
    fn an_elevated_explorer_ignores_the_users_registration() {
        let mut facts = facts([Blank, Present], [Missing, Missing]);
        facts.explorer_elevated = true;
        assert_eq!(resolve(facts).style, Style::Modern);
        facts.v1.machine = Blank;
        assert_eq!(resolve(facts).style, Style::Classic);
    }

    #[test]
    fn the_feature_decides_which_component_counts() {
        // The old component blanked on a Windows that uses the new one.
        let mut facts = facts([Missing, Blank], [Missing, Present]);
        facts.v2_feature = Some(true);
        let status = resolve(facts);
        assert_eq!(
            (status.style, status.presenter),
            (Style::Modern, Some(Presenter::V2))
        );
        facts.v2_feature = Some(false);
        let status = resolve(facts);
        assert_eq!(
            (status.style, status.presenter),
            (Style::Classic, Some(Presenter::V1))
        );
    }

    #[test]
    fn every_plan_ends_in_the_style_asked_for() {
        let states = [Missing, Blank, Present];
        for v2_feature in [None, Some(false), Some(true)] {
            for explorer_elevated in [false, true] {
                for user in states {
                    for machine in [Blank, Present] {
                        let facts = Facts {
                            v2_feature,
                            explorer_elevated,
                            ..facts([user, machine], [user, machine])
                        };
                        for style in [Style::Modern, Style::Classic] {
                            let steps = plan(facts, style);
                            assert_eq!(
                                resolve(after(facts, &steps)).style,
                                style,
                                "{facts:?} by {steps:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn only_an_elevated_explorer_needs_the_machine_changed() {
        let mut facts = facts([Missing, Present], [Missing, Present]);
        let scopes = |facts| -> Vec<Scope> {
            plan(facts, Style::Classic)
                .iter()
                .map(|step| step.scope)
                .collect()
        };
        assert_eq!(scopes(facts), [Scope::User]);
        facts.explorer_elevated = true;
        assert_eq!(scopes(facts), [Scope::Machine]);
    }

    #[test]
    fn the_machines_steps_come_first() {
        let facts = facts([Missing, Present], [Blank, Blank]);
        assert!(resolve(facts).affects_machine);
        let steps = plan(facts, Style::Modern);
        let scopes: Vec<Scope> = steps.iter().map(|step| step.scope).collect();
        assert_eq!(scopes, [Scope::Machine, Scope::User]);
    }

    #[test]
    fn an_elevated_copy_is_asked_only_for_the_steps_it_knows() {
        for (name, ..) in Step::ELEVATED {
            assert_eq!(Step::from_name(name).expect("a known step").name(), name);
        }
        assert_eq!(Step::from_name(""), None);
        assert_eq!(Step::from_name("context-menu-blank"), None);
    }
}
