//! Optional device-based recommendations. This module has no operation
//! that applies a scene. Device names stay in the current readout.
use crate::{files, local, scenes, sys};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
const EXTRA: &str = "SceneTriggers-v2";
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Condition {
    Hours(u16, u16),
    App(String),
}
fn minute(raw: &str) -> Result<u16> {
    let (h, m) = raw.split_once(':').context("HH:MM")?;
    ensure!(
        h.len() == 2 && m.len() == 2 && h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()),
        "HH:MM"
    );
    let (h, m) = (h.parse::<u16>()?, m.parse::<u16>()?);
    ensure!(h < 24 && m < 60, "invalid local time");
    Ok(h * 60 + m)
}
impl Condition {
    pub fn parse(raw: &str) -> Result<Self> {
        let raw = raw.trim();
        if raw.to_ascii_lowercase().ends_with(".exe") {
            ensure!(
                raw.len() > 4
                    && raw.len() <= 200
                    && !raw.contains(['\\', '/', ':', '*', '?', '"'])
                    && !raw.chars().any(char::is_control),
                "enter an executable name"
            );
            return Ok(Self::App(raw.to_lowercase()));
        }
        let (start, end) = raw.split_once('-').context("HH:MM-HH:MM or app.exe")?;
        let (start, end) = (minute(start.trim())?, minute(end.trim())?);
        ensure!(start != end, "empty interval");
        Ok(Self::Hours(start, end))
    }
    pub fn label(&self) -> String {
        match self {
            Self::App(name) => name.clone(),
            Self::Hours(a, b) => format!("{:02}:{:02}–{:02}:{:02}", a / 60, a % 60, b / 60, b % 60),
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Trigger {
    pub scene: String,
    pub condition: Condition,
    id: String,
}
const KEY: &str = "Recommendations-v1";
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Screens,
    Outputs,
    Both,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Devices {
    pub screens: Option<Vec<(String, String)>>,
    pub outputs: Option<Vec<(String, String)>>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Signature {
    screens: Option<Vec<String>>,
    outputs: Option<Vec<String>>,
}
fn canonical(items: &[(String, String)]) -> Option<Vec<String>> {
    let mut ids: Vec<_> = items.iter().map(|(id, _)| id.clone()).collect();
    ids.sort();
    (!ids.windows(2).any(|pair| pair[0] == pair[1])).then_some(ids)
}
impl Devices {
    fn signature(&self, source: Source) -> Option<Signature> {
        let screens = if source != Source::Outputs {
            let ids = canonical(self.screens.as_ref()?)?;
            if ids.is_empty() {
                return None;
            }
            Some(ids)
        } else {
            None
        };
        let outputs = if source != Source::Screens {
            Some(canonical(self.outputs.as_ref()?)?)
        } else {
            None
        };
        Some(Signature { screens, outputs })
    }
    pub fn supports(&self, source: Source) -> bool {
        self.signature(source).is_some()
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    pub source: Source,
    signature: Signature,
    scene_id: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Prefs {
    enabled: bool,
    rules: Vec<Rule>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Panel {
    pub devices: Devices,
    pub scenes: Vec<(String, String)>,
    prefs: Prefs,
    pub triggers: Vec<Trigger>,
    minute: u16,
    apps: Option<Vec<String>>,
}
#[derive(Clone, Debug)]
pub enum Action {
    Enable(bool),
    Add(String, String),
    Drop(usize),
    Bind(String, Source),
    Remove(String),
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Match {
    #[default]
    None,
    One(String),
    Conflict,
    Unavailable,
}
impl Panel {
    pub fn enabled(&self) -> bool {
        self.prefs.enabled
    }
    pub fn rules(&self) -> &[Rule] {
        &self.prefs.rules
    }
    pub fn exists(&self, r: &Rule) -> bool {
        self.scenes
            .iter()
            .any(|(n, id)| *n == r.name && *id == r.scene_id)
    }
    pub fn current(&self, t: &Trigger) -> bool {
        self.scenes
            .iter()
            .any(|(n, id)| *n == t.scene && *id == t.id)
    }
    fn matching(&self, apps: bool) -> Match {
        let mut candidate = Match::None;
        for t in self.triggers.iter().filter(|t| self.current(t)) {
            let matched = match &t.condition {
                Condition::App(name) if apps => match &self.apps {
                    Some(list) => list.contains(name),
                    None => return Match::Unavailable,
                },
                Condition::Hours(a, b) if !apps => {
                    if a < b {
                        (*a..*b).contains(&self.minute)
                    } else {
                        self.minute >= *a || self.minute < *b
                    }
                }
                _ => false,
            };
            if matched {
                if let Match::One(previous) = &candidate
                    && *previous != t.scene
                {
                    return Match::Conflict;
                }
                candidate = Match::One(t.scene.clone());
            }
        }
        candidate
    }
    pub fn recommendation(&self) -> Match {
        let app = self.matching(true);
        if app != Match::None {
            return app;
        }
        let devices = self.device_match();
        if devices != Match::None {
            return devices;
        }
        self.matching(false)
    }
    fn device_match(&self) -> Match {
        let mut rank = 0;
        let mut outcome = Match::None;
        let mut unknown = 0;
        for r in self.rules().iter().filter(|r| self.exists(r)) {
            let priority = if r.source == Source::Both { 2 } else { 1 };
            let Some(now) = self.devices.signature(r.source) else {
                unknown = unknown.max(priority);
                continue;
            };
            if now != r.signature || priority < rank {
                continue;
            }
            if priority > rank {
                outcome = Match::One(r.name.clone());
                rank = priority;
            } else {
                outcome = Match::Conflict;
            }
        }
        if unknown != 0 && unknown >= rank {
            Match::Unavailable
        } else {
            outcome
        }
    }
    fn edit_triggers(&self, action: Action) -> Result<Vec<Trigger>> {
        let mut next = self.triggers.clone();
        match action {
            Action::Add(scene, raw) => {
                let id = self
                    .scenes
                    .iter()
                    .find(|(n, _)| *n == scene)
                    .context("scene missing")?
                    .1
                    .clone();
                let condition = Condition::parse(&raw)?;
                ensure!(
                    next.len() < 32
                        && !next
                            .iter()
                            .any(|t| t.condition == condition && self.current(t)),
                    "rule exists or list full"
                );
                next.push(Trigger {
                    scene,
                    id,
                    condition,
                });
            }
            Action::Drop(i) => {
                ensure!(i < next.len(), "rule changed");
                next.remove(i);
            }
            _ => anyhow::bail!("invalid trigger"),
        }
        Ok(next)
    }
    fn change(&self, action: Action) -> Result<Prefs> {
        let mut prefs = self.prefs.clone();
        match action {
            Action::Add(..) | Action::Drop(_) => anyhow::bail!("not a device rule"),
            Action::Enable(enabled) => prefs.enabled = enabled,
            Action::Remove(name) => {
                prefs.rules.retain(|r| r.name != name);
                ensure!(prefs.rules.len() < self.rules().len(), "rule not found");
            }
            Action::Bind(name, source) => {
                let scene_id = self
                    .scenes
                    .iter()
                    .find(|(n, _)| *n == name)
                    .context("scene missing")?
                    .1
                    .clone();
                let signature = self
                    .devices
                    .signature(source)
                    .context("device list unavailable")?;
                prefs.rules.retain(|r| r.name != name);
                ensure!(
                    !prefs
                        .rules
                        .iter()
                        .any(|r| r.signature == signature && self.exists(r)),
                    "same condition already assigned"
                );
                ensure!(prefs.rules.len() < 32, "too many recommendations");
                prefs.rules.push(Rule {
                    name,
                    source,
                    signature,
                    scene_id,
                });
            }
        }
        Ok(prefs)
    }
}
fn prefs() -> Result<Prefs> {
    Ok(local::get(KEY)?.unwrap_or_default())
}
pub fn enabled() -> Result<bool> {
    Ok(prefs()?.enabled)
}
pub fn scan() -> Result<Panel> {
    let scenes = scenes::list()?
        .into_iter()
        .map(|s| -> Result<_> {
            let id = files::hex(&Sha256::digest(serde_json::to_vec(&s)?));
            Ok((s.name, id))
        })
        .collect::<Result<Vec<_>>>()?;
    let prefs = prefs()?;
    let triggers = local::get::<Vec<Trigger>>(EXTRA)?.unwrap_or_default();
    let wanted = triggers
        .iter()
        .filter_map(|t| match &t.condition {
            Condition::App(s) if prefs.enabled => Some(s.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    Ok(Panel {
        triggers,
        minute: sys::rules::minute(),
        apps: sys::rules::visible(&wanted),
        devices: Devices {
            screens: sys::layouts::connected().ok(),
            outputs: sys::audio::connected().ok(),
        },
        scenes,
        prefs,
    })
}
pub fn save(shown: &Panel, action: Action) -> Result<()> {
    if matches!(action, Action::Add(..) | Action::Drop(_)) {
        let live = scan()?;
        ensure!(
            live.triggers == shown.triggers && live.scenes == shown.scenes,
            "scene or rule changed"
        );
        return local::put(EXTRA, &shown.edit_triggers(action)?);
    }
    let next = shown.change(action.clone())?;
    if matches!(action, Action::Bind(..)) {
        let live = scan()?;
        ensure!(
            shown.prefs == live.prefs && next == live.change(action)?,
            "devices or scene changed since preview"
        );
    } else {
        ensure!(prefs()? == shown.prefs, "preferences changed");
    }
    local::put(KEY, &next)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockEvent {
    Removed,
    Added,
    Swapped,
}
#[derive(Default)]
pub struct DockWatcher {
    previous: Option<Vec<String>>,
    stable: Option<Vec<String>>,
}
impl DockWatcher {
    pub fn next_event(&mut self, devices: &Devices) -> Option<DockEvent> {
        let keys = devices.signature(Source::Screens).and_then(|s| s.screens);
        if keys != self.previous {
            self.previous = keys;
            return None;
        }
        let keys = keys?;
        if self.stable.as_ref() == Some(&keys) {
            return None;
        }
        let count = keys.len();
        let old = self.stable.replace(keys)?;
        Some(match count.cmp(&old.len()) {
            std::cmp::Ordering::Less => DockEvent::Removed,
            std::cmp::Ordering::Greater => DockEvent::Added,
            _ => DockEvent::Swapped,
        })
    }
}
#[cfg(test)]
#[test]
fn dock_notices_ignore_transient_failures_and_initial_connections() {
    let mut w = DockWatcher::default();
    let mut d = Devices {
        outputs: None,
        screens: Some(vec![("main".into(), "1".into())]),
    };
    for _ in 0..3 {
        assert_eq!(w.next_event(&d), None);
    }
    d.screens
        .as_mut()
        .unwrap()
        .push(("dock".into(), "2".into()));
    assert_eq!(w.next_event(&d), None);
    assert_eq!(w.next_event(&Devices::default()), None);
    assert_eq!(w.next_event(&d), None);
    assert_eq!(w.next_event(&d), Some(DockEvent::Added));
    d.screens.as_mut().unwrap().pop();
    assert_eq!(w.next_event(&d), None);
    assert_eq!(w.next_event(&d), Some(DockEvent::Removed));
}
/// Do not flash suggestions when a dock is still enumerating endpoints.
/// Dismissal lasts until a different result has also been stable twice.
#[derive(Default)]
pub struct Watcher {
    previous: Option<Match>,
    stable: Option<Match>,
    dismissed: bool,
    repeated: bool,
}
impl Watcher {
    pub fn observe(&mut self, candidate: Match) -> bool {
        if self.previous.as_ref() != Some(&candidate) {
            self.previous = Some(candidate);
            self.repeated = false;
            return false;
        }
        self.repeated = true;
        if candidate == Match::Unavailable || self.stable.as_ref() == Some(&candidate) {
            return false;
        }
        self.stable = Some(candidate);
        self.dismissed = false;
        self.suggestion().is_some()
    }
    pub fn dismiss(&mut self) {
        self.dismissed = true;
    }
    pub fn suggestion(&self) -> Option<&str> {
        if !self.repeated || self.dismissed || self.previous != self.stable {
            return None;
        }
        if let Some(Match::One(name)) = &self.stable {
            Some(name)
        } else {
            None
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules_span_midnight_and_explicit_apps_outrank_time() -> Result<()> {
        let mut p = panel();
        p.triggers = p.edit_triggers(Action::Add("Desk".into(), "23:00-06:00".into()))?;
        assert_eq!(p.recommendation(), Match::One("Desk".into()));
        p.minute = 360;
        assert_eq!(p.recommendation(), Match::None);
        p.minute = 1380;
        p.triggers = p.edit_triggers(Action::Add("TV".into(), "MEDIA.exe".into()))?;
        p.apps = Some(vec!["media.exe".into()]);
        assert_eq!(p.recommendation(), Match::One("TV".into()));
        p.triggers = p.edit_triggers(Action::Add("Call".into(), "Meet.exe".into()))?;
        p.apps.as_mut().unwrap().push("meet.exe".into());
        assert_eq!(p.recommendation(), Match::Conflict);
        p.scenes.pop();
        assert_eq!(p.recommendation(), Match::One("TV".into()));
        for raw in [
            "24:00-03:10",
            "12:00-12:00",
            "c:/run.exe",
            "cmd.exe /c",
            "00:00-22:60",
        ] {
            assert!(Condition::parse(raw).is_err());
        }
        Ok(())
    }
    fn panel() -> Panel {
        Panel {
            devices: Devices {
                screens: Some(vec![
                    ("a".into(), "Display".into()),
                    ("b".into(), "TV".into()),
                ]),
                outputs: Some(vec![("out".into(), "Audio".into())]),
            },
            scenes: vec![
                ("Desk".into(), "d".into()),
                ("TV".into(), "t".into()),
                ("Call".into(), "c".into()),
            ],
            ..Default::default()
        }
    }
    #[test]
    fn order_and_names_do_not_change_identity_and_missing_is_not_disconnected() -> Result<()> {
        let mut p = panel();
        assert!(!p.enabled());
        p.prefs = p.change(Action::Bind("Desk".into(), Source::Screens))?;
        p.devices.screens.as_mut().unwrap().reverse();
        p.devices.screens.as_mut().unwrap()[0].1 = "Renamed".into();
        assert_eq!(p.recommendation(), Match::One("Desk".into()));
        assert!(
            p.change(Action::Bind("TV".into(), Source::Screens))
                .is_err()
        );
        p.devices.screens = None;
        assert_eq!(p.recommendation(), Match::Unavailable);
        Ok(())
    }
    #[test]
    fn specific_conditions_win_ambiguous_and_stale_rules_do_not_trigger() -> Result<()> {
        let mut p = panel();
        p.prefs = p.change(Action::Bind("Desk".into(), Source::Screens))?;
        p.prefs = p.change(Action::Bind("TV".into(), Source::Outputs))?;
        assert_eq!(p.recommendation(), Match::Conflict);
        p.prefs = p.change(Action::Bind("Call".into(), Source::Both))?;
        assert_eq!(p.recommendation(), Match::One("Call".into()));
        p.scenes[2].1 = "other".into();
        assert_eq!(p.recommendation(), Match::Conflict);
        Ok(())
    }
    #[test]
    fn require_two_samples_and_do_not_repeat_a_dismissed_notification() {
        let mut w = Watcher::default();
        let m = Match::One("Office".into());
        assert!(!w.observe(m.clone()));
        assert!(w.observe(m.clone()));
        assert!(!w.observe(m.clone()));
        w.observe(Match::Unavailable);
        w.observe(m.clone());
        assert_eq!(w.suggestion(), None);
        assert!(!w.observe(m.clone()));
        assert_eq!(w.suggestion(), Some("Office"));
        w.dismiss();
        assert!(!w.observe(Match::Unavailable));
        assert!(!w.observe(m.clone()));
        assert_eq!(w.suggestion(), None);
        w.observe(Match::None);
        w.observe(Match::None);
        assert!(!w.observe(m.clone()));
        assert!(w.observe(m));
    }
}
