//! Session volumes are bound to endpoint + session instance, never a PID.
//! The two playback roles are switched together. Communications are separate.
use crate::{home, local, sys::audio as system};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Defaults {
    pub console: String,
    pub media: String,
}
#[derive(Clone, Debug)]
pub struct Output {
    pub name: String,
    pub id: String,
}
#[derive(Clone, Debug)]
pub struct Channel {
    pub name: String,
    pub key: String,
    pub level: f32,
}
impl Channel {
    pub fn percent(&self) -> u8 {
        (self.level * 100.).round() as u8
    }
}
#[derive(Clone, Default, Debug)]
pub struct Snapshot {
    pub outputs: Vec<Output>,
    pub channels: Vec<Channel>,
    pub defaults: Option<Defaults>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Saved<T> {
    original: T,
    written: T,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Backups {
    output: Option<Saved<Defaults>>,
    levels: std::collections::BTreeMap<String, Saved<u32>>,
}
#[derive(Clone, Debug, Default)]
pub struct Panel {
    pub state: Snapshot,
    backups: Backups,
    previous: Option<Defaults>,
}
const BACKUP: &str = "Audio-v1";
pub fn key(device: &str, session: Option<&str>) -> String {
    use std::fmt::Write;
    let mut id = String::with_capacity(64);
    for b in Sha256::digest(format!("{device}\0{session:?}")) {
        write!(id, "{b:02x}").unwrap();
    }
    id
}
pub fn scan() -> Result<Panel> {
    Ok(Panel {
        state: system::scan()?,
        previous: local::get("PreviousPlayback-v1").unwrap_or_default(),
        backups: local::get(BACKUP)?.unwrap_or_default(),
    })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Output(usize),
    Roles(usize, usize),
    LevelBits(usize, u32),
    RestoreOutput,
    Level(usize, u8),
    RestoreLevel(usize),
}
impl Panel {
    pub fn previous(&self) -> Option<Action> {
        let old = self.previous.as_ref()?;
        let now = self.state.defaults.as_ref()?;
        if self.output_conflict() || now == old {
            return None;
        }
        let index = |id: &str| self.state.outputs.iter().position(|o| o.id == id);
        Some(Action::Roles(index(&old.console)?, index(&old.media)?))
    }
    pub fn output_saved(&self) -> bool {
        self.backups.output.is_some()
    }
    pub fn output_conflict(&self) -> bool {
        self.backups.output.as_ref().is_some_and(|b| {
            self.state
                .defaults
                .as_ref()
                .is_none_or(|d| *d != b.written && *d != b.original)
        })
    }
    pub fn level_saved(&self, c: &Channel) -> bool {
        self.backups.levels.contains_key(&c.key)
    }
    pub fn level_conflict(&self, c: &Channel) -> bool {
        self.backups
            .levels
            .get(&c.key)
            .is_some_and(|b| c.level.to_bits() != b.written && c.level.to_bits() != b.original)
    }
    fn available(&self, d: &Defaults) -> bool {
        [&d.console, &d.media].iter().all(|target| {
            self.state
                .outputs
                .iter()
                .any(|o| o.id.as_str() == target.as_str())
        })
    }
    fn plan(&self, action: Action) -> Result<Plan> {
        let mut next = self.backups.clone();
        let change = match action {
            Action::Output(_) | Action::Roles(..) | Action::RestoreOutput => {
                let current = self.state.defaults.clone().context("no default output")?;
                ensure!(!self.output_conflict(), "default changed outside Sill");
                let initial = next
                    .output
                    .as_ref()
                    .map_or_else(|| current.clone(), |b| b.original.clone());
                let target = if let Action::Roles(console, media) = action {
                    let endpoint = |i: usize| {
                        self.state
                            .outputs
                            .get(i)
                            .map(|o| o.id.clone())
                            .context("output removed")
                    };
                    Defaults {
                        console: endpoint(console)?,
                        media: endpoint(media)?,
                    }
                } else if let Action::Output(i) = action {
                    let id = self
                        .state
                        .outputs
                        .get(i)
                        .context("output removed")?
                        .id
                        .clone();
                    Defaults {
                        console: id.clone(),
                        media: id,
                    }
                } else {
                    ensure!(self.output_saved(), "no saved output");
                    initial.clone()
                };
                ensure!(
                    self.available(&target) && self.available(&initial),
                    "reconnect the saved output first"
                );
                next.output = (target != initial).then(|| Saved {
                    original: initial,
                    written: target.clone(),
                });
                Change::Output(current, target)
            }
            Action::Level(i, _) | Action::LevelBits(i, _) | Action::RestoreLevel(i) => {
                let c = self.state.channels.get(i).context("session ended")?;
                ensure!(!self.level_conflict(c), "volume changed outside Sill");
                let initial = next
                    .levels
                    .get(&c.key)
                    .map_or(c.level, |s| f32::from_bits(s.original));
                let value = match action {
                    Action::Level(_, n) => f32::from(n) / 100.,
                    Action::LevelBits(_, bits) => f32::from_bits(bits),
                    _ => {
                        ensure!(self.level_saved(c), "no volume backup");
                        initial
                    }
                };
                ensure!(
                    [initial, c.level, value]
                        .iter()
                        .all(|v| (0.0..=1.0).contains(v)),
                    "invalid volume"
                );
                if value == initial {
                    next.levels.remove(&c.key);
                } else {
                    next.levels.insert(
                        c.key.clone(),
                        Saved {
                            original: initial.to_bits(),
                            written: value.to_bits(),
                        },
                    );
                }
                Change::Volume(c.key.clone(), c.level, value)
            }
        };
        Ok(Plan { change, next })
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Change {
    Output(Defaults, Defaults),
    Volume(String, f32, f32),
}
#[derive(Clone, Debug, PartialEq)]
struct Plan {
    change: Change,
    next: Backups,
}
impl Plan {
    fn readback(&mut self, actual: f32) -> Result<()> {
        let Change::Volume(key, _, requested) = &self.change else {
            return Ok(());
        };
        ensure!(
            actual.is_finite() && (actual - requested).abs() <= 0.015,
            "Windows returned a different volume"
        );
        if let Some(s) = self.next.levels.get_mut(key) {
            s.written = actual.to_bits();
        } else {
            ensure!(
                actual.to_bits() == requested.to_bits(),
                "original volume not restored"
            );
        }
        Ok(())
    }
}

fn unchanged(plan: &Plan, fresh: &Snapshot) -> bool {
    match &plan.change {
        Change::Output(before, _) => fresh.defaults.as_ref() == Some(before),
        Change::Volume(key, level, _) => fresh
            .channels
            .iter()
            .any(|c| c.key == *key && c.level == *level),
    }
}
pub fn apply(displayed: &Panel, action: Action) -> Result<()> {
    let mut plan = displayed.plan(action)?;
    let fresh = scan()?;
    ensure!(
        fresh.backups == displayed.backups && unchanged(&plan, &fresh.state),
        "refresh before applying"
    );
    let restoring = match &plan.change {
        Change::Output(_, _) => plan.next.output.is_none(),
        Change::Volume(key, ..) => !plan.next.levels.contains_key(key),
    };
    let staged = if restoring {
        displayed.backups.clone()
    } else {
        plan.next.clone()
    };
    if !restoring {
        local::put(BACKUP, &staged)?;
    }
    let result = match &plan.change {
        Change::Output(a, b) => system::switch(a, b),
        Change::Volume(k, a, b) => system::volume(k, *a, *b).and_then(|v| plan.readback(v)),
    };
    ensure!(
        local::get::<Backups>(BACKUP)?.unwrap_or_default() == staged,
        "audio backups changed"
    );
    if let Err(err) = result {
        if !restoring && system::scan().is_ok_and(|v| unchanged(&plan, &v)) {
            local::put(BACKUP, &displayed.backups)?;
        }
        return Err(err);
    }
    if plan.next != staged {
        local::put(BACKUP, &plan.next)?;
    }
    if let Change::Output(before, after) = &plan.change
        && before != after
    {
        local::put("PreviousPlayback-v1", before)?;
    }
    home::record("audio", if restoring { "restore" } else { "apply" });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn previous_playback_is_role_specific_and_requires_both_devices() {
        let mut p = panel();
        assert!(p.previous().is_none());
        p.previous = Some(Defaults {
            console: "B".into(),
            media: "C".into(),
        });
        assert_eq!(p.previous(), Some(Action::Roles(1, 2)));
        p.state.outputs.pop();
        assert!(p.previous().is_none());
    }
    fn panel() -> Panel {
        let mut p = Panel::default();
        p.state.outputs = ["A", "B", "C"]
            .map(|id| Output {
                id: id.into(),
                name: id.into(),
            })
            .to_vec();
        p.state.defaults = Some(Defaults {
            console: "A".into(),
            media: "B".into(),
        });
        p.state.channels.push(Channel {
            name: "App".into(),
            key: key("A", Some("instance")),
            level: 0.45678,
        });
        p
    }
    #[test]
    fn restores_both_roles_and_never_guesses_a_disconnected_device() -> Result<()> {
        let mut p = panel();
        let old = p.state.defaults.clone().unwrap();
        let plan = p.plan(Action::Output(2))?;
        p.backups = plan.next;
        if let Change::Output(_, d) = plan.change {
            p.state.defaults = Some(d);
        }
        assert!(matches!(p.plan(Action::RestoreOutput)?.change,Change::Output(_,d) if d==old));
        p.state.outputs.remove(1);
        assert!(p.plan(Action::RestoreOutput).is_err());
        Ok(())
    }
    #[test]
    fn session_restore_keeps_unrounded_scalar_and_rejects_external_changes() -> Result<()> {
        let mut p = panel();
        let original = p.state.channels[0].level;
        assert!(p.plan(Action::Level(0, 101)).is_err());
        let mut plan = p.plan(Action::Level(0, 25))?;
        plan.readback(0.251)?;
        p.backups = plan.next;
        p.state.channels[0].level = 0.251;
        assert!(
            matches!(p.plan(Action::RestoreLevel(0))?.change,Change::Volume(_,_,v) if v==original)
        );
        p.state.channels[0].level = 0.9;
        assert!(p.plan(Action::RestoreLevel(0)).is_err());
        p.state.channels[0].key = key("A", Some("new"));
        assert!(!p.level_saved(&p.state.channels[0]));
        Ok(())
    }
}
