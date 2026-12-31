//! Only deliberate actions persist preferences and activity. A dashboard
//! scan never records changes or guesses which program caused a difference.
use crate::sys::registry::{self, Hive::Machine};
use crate::{local, personalization::Access, profiles};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

const PREFS: &str = "Home";
const HISTORY: &str = "Activity";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Preferences {
    pub profile: Option<String>,
    pub favorites: Vec<String>,
    pub check_updates: bool,
}
#[derive(Clone, Debug)]
pub enum Command {
    Pin(Option<String>),
    Favorite(String),
    Raise(String),
    ClearHistory,
    Updates(bool),
}
pub fn preferences() -> Result<Preferences> {
    Ok(local::get(PREFS)?.unwrap_or_default())
}
fn modify(p: &mut Preferences, c: Command) -> Result<()> {
    match c {
        Command::Raise(key) => {
            let i = p
                .favorites
                .iter()
                .position(|s| *s == key)
                .ok_or_else(|| anyhow::anyhow!("favorite missing"))?;
            if i > 0 {
                p.favorites.swap(i - 1, i);
            }
        }
        Command::Favorite(key) => {
            ensure!(
                key.len() <= 64
                    && !key.is_empty()
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
                "invalid favorite"
            );
            if p.favorites.contains(&key) {
                p.favorites.retain(|s| *s != key)
            } else {
                ensure!(p.favorites.len() < 64, "too many favorites");
                p.favorites.push(key);
            }
        }
        Command::Pin(name) => p.profile = name,
        Command::Updates(enabled) => p.check_updates = enabled,
        Command::ClearHistory => {}
    }
    Ok(())
}
pub fn save(c: Command) -> Result<()> {
    if let Command::Pin(Some(name)) = &c {
        profiles::Profile::local(name)?;
    }
    if matches!(c, Command::ClearHistory) {
        return local::put(HISTORY, &Vec::<Event>::new());
    }
    let mut p = preferences()?;
    modify(&mut p, c)?;
    local::put(PREFS, &p)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Event {
    pub time: String,
    pub key: String,
    pub action: String,
}
fn append(events: &mut Vec<Event>, event: Event) {
    events.insert(0, event);
    events.truncate(50);
}
/// Best effort, separate from backups. Never log a document name, command,
/// process, device, profile or window title.
pub(crate) fn record(key: &str, action: &str) {
    #[cfg(not(test))]
    {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let Ok(_guard) = LOCK.lock() else { return };
        if let Ok(entries) = local::get::<Vec<Event>>(HISTORY) {
            let mut events = entries.unwrap_or_default();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            let time = chrono::DateTime::from_timestamp(now.as_secs() as i64, 0)
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_default();
            append(
                &mut events,
                Event {
                    time,
                    key: key.into(),
                    action: action.into(),
                },
            );
            let _ = local::put(HISTORY, &events);
        }
    }
    #[cfg(test)]
    let _ = (key, action);
}

#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub matching: usize,
    pub changed: usize,
    pub managed: usize,
    pub unavailable: usize,
    pub conflicts: usize,
    pub errors: usize,
}
impl Summary {
    pub fn blocked(&self) -> usize {
        self.managed + self.unavailable + self.conflicts + self.errors
    }
    pub fn from_rows(rows: &[profiles::Row]) -> Self {
        let mut s = Self::default();
        for r in rows {
            match r.status.as_ref().map(|v| v.access) {
                Err(_) => s.errors += 1,
                Ok(Access::Ready) if r.difference() => s.changed += 1,
                Ok(Access::Ready) => s.matching += 1,
                Ok(Access::Managed) => s.managed += 1,
                Ok(Access::Conflict) => s.conflicts += 1,
                _ => s.unavailable += 1,
            }
        }
        s
    }
}
#[derive(Clone, Debug, Default)]
pub struct Dashboard {
    pub settings: Preferences,
    pub names: Vec<String>,
    pub build: String,
    pub summary: Option<Summary>,
    pub events: Vec<Event>,
    pub errors: Vec<String>,
}
pub fn windows_build() -> Result<String> {
    let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let read = |id: &str| registry::read(Machine, key, id);
    let build = read("CurrentBuildNumber")?
        .and_then(|v| v.to_text().parse::<u32>().ok())
        .unwrap_or_default();
    let rev = read("UBR")?.and_then(|v| v.as_dword()).unwrap_or_default();
    let edition = read("DisplayVersion")?
        .map(|v| v.to_text())
        .unwrap_or_default();
    let os = if read("InstallationType")?.is_some_and(|v| v.to_text() == "Client") {
        if build >= 22000 {
            "Windows 11"
        } else {
            "Windows 10"
        }
    } else {
        "Windows"
    };
    Ok(format!("{os} {edition} · {build}.{rev}"))
}

pub fn scan() -> Dashboard {
    let mut errors = Vec::new();
    let settings = preferences().unwrap_or_else(|e| {
        errors.push(format!("{e:#}"));
        Preferences::default()
    });
    let names = profiles::list().unwrap_or_else(|e| {
        errors.push(format!("{e:#}"));
        vec![]
    });
    let build = windows_build().unwrap_or_else(|e| {
        errors.push(format!("{e:#}"));
        String::new()
    });
    let events = local::get::<Vec<Event>>(HISTORY)
        .unwrap_or_else(|e| {
            errors.push(format!("{e:#}"));
            None
        })
        .unwrap_or_default();
    let summary = settings
        .profile
        .as_ref()
        .and_then(|name| match profiles::Profile::local(name) {
            Ok(p) => Some(Summary::from_rows(&profiles::scan(Some(&p)))),
            Err(e) => {
                errors.push(format!("{name} · {e:#}"));
                None
            }
        });
    Dashboard {
        settings,
        names,
        build,
        summary,
        events,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn favorites_are_unique_and_history_is_bounded() -> Result<()> {
        let mut p = Preferences::default();
        for _ in 0..2 {
            modify(&mut p, Command::Favorite("task-view".into()))?;
        }
        assert!(p.favorites.is_empty());
        modify(&mut p, Command::Favorite("studio".into()))?;
        modify(&mut p, Command::Favorite("batch".into()))?;
        modify(&mut p, Command::Raise("batch".into()))?;
        assert_eq!(p.favorites, ["batch", "studio"]);
        assert!(modify(&mut p, Command::Raise("missing".into())).is_err());
        assert!(modify(&mut p, Command::Favorite("../x".into())).is_err());
        let mut events = vec![];
        for i in 0..100 {
            append(
                &mut events,
                Event {
                    time: i.to_string(),
                    key: "hidden".into(),
                    action: "on".into(),
                },
            );
        }
        assert_eq!(events.len(), 50);
        assert_eq!(events[0].time, "99");
        Ok(())
    }
    #[test]
    fn errors_and_policies_are_not_writable_differences() {
        use crate::{
            changes::{Id, State},
            folders::Setting,
            personalization::Status,
            profiles::Row,
        };
        let row = |access| Row {
            id: Id::Folder(Setting::Hidden),
            target: Some(State::On),
            status: Ok(Status {
                access,
                value: State::Off,
            }),
        };
        let mut unreadable = row(Access::Ready);
        unreadable.status = Err("failed".into());
        let s = Summary::from_rows(&[
            row(Access::Ready),
            row(Access::Managed),
            row(Access::Conflict),
            unreadable,
        ]);
        assert_eq!((s.changed, s.managed, s.errors, s.blocked()), (1, 1, 1, 3));
    }
}
