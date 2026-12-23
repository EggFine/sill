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
}

/// Reads how the context menu is set. Changes nothing.
pub fn status() -> Result<Status> {
    Ok(resolve(Facts::read()?))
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
    for step in plan(facts, style) {
        if step.scope == Scope::User {
            step.run()?;
        } else if run_step_elevated(step.name())? == Outcome::Declined {
            return Ok(Outcome::Declined);
        }
    }
    ensure!(
        status()?.style == style,
        "Windows kept the menu it had; other software may be setting it"
    );
    Ok(Outcome::Set)
}

/// Whose registration it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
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

    /// Keeps the server there is, before it is blanked.
    fn keep(self, server: &Value) -> Result<()> {
        let name = self.presenter.clsid();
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
        let server = match self.kept()? {
            Some(server) => server,
            // Blanked by something other than Sill.
            None => self.presenter.windows_own_server()?,
        };
        registry::write_protected(&self.presenter.server_key(), "", &server)?;
        self.forget()
    }

    fn blank_user(self) -> Result<()> {
        let key = self.presenter.server_key();
        // A user hardly ever has a server of their own here.
        if let Some(server) = registry::read(Hive::User, &key, "")?
            && !server.is_blank()
        {
            self.keep(&server)?;
        }
        registry::write(Hive::User, &key, "", &Value::text(""))
    }

    fn restore_user(self) -> Result<()> {
        let key = self.presenter.server_key();
        if let Some(server) = self.kept()? {
            registry::write(Hive::User, &key, "", &server)?;
            return self.forget();
        }
        // Without the user's registration the machine's counts again.
        registry::delete_key(Hive::User, &key)?;
        registry::delete_key_if_empty(Hive::User, &self.presenter.class_key())
    }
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
