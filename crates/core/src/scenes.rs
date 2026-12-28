//! Named snapshots for this PC. These never enter exported profiles.
//! Revalidate each step and persist its inverse before touching Windows.
use crate::{
    audio::{self, Defaults},
    changes::State,
    home,
    layouts::{self, Movement, Window},
    local,
    personalization::{self, Access, Applied, Edit, Setting},
    sys,
};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};

const SAVED: &str = "Scenes-v1";
const UNDO: &str = "SceneUndo-v1";
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts {
    pub windows: bool,
    pub output: bool,
    pub level: bool,
    pub themes: bool,
}
impl Parts {
    pub const ALL: Self = Self {
        windows: true,
        output: true,
        level: true,
        themes: true,
    };
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scene {
    pub name: String,
    pub windows: Vec<Window>,
    pub output: Option<Defaults>,
    pub level: Option<u32>,
    pub themes: [Option<bool>; 2],
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Save(String, Parts),
    Delete(String),
    Switch(String, bool),
    Undo,
    Forget,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    Position(Movement),
    Output(Defaults, Defaults),
    Volume(String, u32, u32),
    Theme(usize, Option<bool>, Option<bool>),
}
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub steps: Vec<Step>,
    pub skipped: usize,
}
#[derive(Default, Clone, Debug)]
pub struct Panel {
    pub saved: Vec<Scene>,
    pub layout: layouts::Panel,
    pub sound: audio::Panel,
    pub errors: Vec<String>,
    levels: Vec<(String, u32)>,
    themes: [Option<Option<bool>>; 2],
    history: Vec<Vec<Step>>,
}
const THEMES: [Setting; 2] = [Setting::SystemTheme, Setting::AppsTheme];
fn theme(i: usize) -> Option<Option<bool>> {
    let s = THEMES.get(i)?.status().ok()?;
    if s.access != Access::Ready {
        return None;
    }
    match s.value {
        State::Light => Some(Some(true)),
        State::Dark => Some(Some(false)),
        State::Inherited => Some(None),
        _ => None,
    }
}
fn level_ok(bits: u32) -> bool {
    (0.0..=1.0).contains(&f32::from_bits(bits))
}
pub fn list() -> Result<Vec<Scene>> {
    Ok(local::get(SAVED)?.unwrap_or_default())
}
pub fn scan() -> Result<Panel> {
    let mut p = Panel {
        saved: list()?,
        history: local::get(UNDO)?.unwrap_or_default(),
        themes: [theme(0), theme(1)],
        ..Default::default()
    };
    match layouts::scan() {
        Ok(l) => p.layout = l,
        Err(e) => p.errors.push(format!("{e:#}")),
    }
    match audio::scan() {
        Ok(s) => {
            p.sound = s;
            p.levels = sys::audio::levels().unwrap_or_default();
            for c in &p.sound.state.channels {
                if c.name.is_empty() && !p.levels.iter().any(|(id, _)| id == &c.key) {
                    p.levels.push((c.key.clone(), c.level.to_bits()));
                }
            }
        }
        Err(e) => p.errors.push(format!("{e:#}")),
    }
    Ok(p)
}
fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.trim() == name
            && name.chars().count() <= 40
            && !name.chars().any(char::is_control),
        "invalid scene name"
    );
    Ok(())
}
impl Panel {
    pub fn has_undo(&self) -> bool {
        !self.history.is_empty()
    }
    pub fn output_name(&self, id: &str) -> Option<&str> {
        self.sound
            .state
            .outputs
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.name.as_str())
    }
    fn level(&self, key: &str) -> Option<u32> {
        self.levels
            .iter()
            .find(|(k, b)| k == key && level_ok(*b))
            .map(|(_, b)| *b)
    }
    fn available(&self, d: &Defaults) -> bool {
        self.output_name(&d.console).is_some() && self.output_name(&d.media).is_some()
    }
    fn current_output(&self) -> Option<&Defaults> {
        self.sound
            .state
            .defaults
            .as_ref()
            .filter(|d| self.available(d))
    }
    pub fn available_parts(&self) -> Parts {
        let output = self.current_output();
        Parts {
            windows: !self.layout.desktop.windows.is_empty(),
            output: output.is_some(),
            level: output
                .and_then(|o| self.level(&audio::key(&o.media, None)))
                .is_some(),
            themes: self.themes.iter().flatten().any(Option::is_some),
        }
    }
    pub fn capture(&self, name: &str, parts: Parts) -> Result<Scene> {
        validate_name(name)?;
        ensure!(
            self.saved.len() < 12
                && !self
                    .saved
                    .iter()
                    .any(|s| s.name.to_lowercase() == name.to_lowercase()),
            "name taken or scene limit reached"
        );
        let windows = if parts.windows {
            self.layout.desktop.windows.clone()
        } else {
            vec![]
        };
        let output = if parts.output {
            self.current_output().cloned()
        } else {
            None
        };
        let level = output
            .as_ref()
            .filter(|_| parts.level)
            .and_then(|o| self.level(&audio::key(&o.media, None)));
        let themes = if parts.themes {
            self.themes.map(Option::flatten)
        } else {
            [None; 2]
        };
        ensure!(
            !windows.is_empty() || output.is_some() || themes.iter().any(Option::is_some),
            "no available settings to save"
        );
        Ok(Scene {
            name: name.into(),
            windows,
            output,
            level,
            themes,
        })
    }
    pub fn preview(&self, action: &Action) -> Result<Preview> {
        let mut plan = Preview::default();
        match action {
            Action::Switch(name, layout_only) => {
                let target = self
                    .saved
                    .iter()
                    .find(|s| s.name == *name)
                    .context("no such scene")?;
                if !target.windows.is_empty() {
                    let mut snapshot = self.layout.clone();
                    snapshot.slots[0] = target.windows.clone();
                    let layout = snapshot.preview(layouts::Action::Recall(0));
                    plan.skipped += layout.skipped;
                    plan.steps
                        .extend(layout.moves.into_iter().map(Step::Position));
                }
                if *layout_only {
                    return Ok(plan);
                }
                for (i, wanted) in target.themes.iter().enumerate() {
                    if wanted.is_some() {
                        if let Some(old) = self.themes[i] {
                            if old != *wanted {
                                plan.steps.push(Step::Theme(i, old, *wanted));
                            }
                        } else {
                            plan.skipped += 1;
                        }
                    }
                }
                if let Some(wanted) = &target.output {
                    if let Some(old) = self.sound.state.defaults.as_ref().filter(|d| {
                        self.available(d) && self.available(wanted) && !self.sound.output_conflict()
                    }) {
                        if old != wanted {
                            plan.steps.push(Step::Output(old.clone(), wanted.clone()));
                        }
                        if let Some(bits) = target.level {
                            let key = audio::key(&wanted.media, None);
                            let conflict = self
                                .sound
                                .state
                                .channels
                                .iter()
                                .any(|c| c.key == key && self.sound.level_conflict(c));
                            if let Some(before) =
                                self.level(&key).filter(|_| level_ok(bits) && !conflict)
                            {
                                if bits != before {
                                    plan.steps.push(Step::Volume(key, before, bits));
                                }
                            } else {
                                plan.skipped += 1;
                            }
                        }
                    } else {
                        plan.skipped += 1 + usize::from(target.level.is_some());
                    }
                }
            }
            Action::Undo => {
                if let Some(log) = self.history.last() {
                    for step in log.iter().rev() {
                        if let Some(undo) = self.reverse(step) {
                            plan.steps.push(undo);
                        } else {
                            plan.skipped += 1;
                        }
                    }
                }
            }
            _ => bail!("expected a switch or undo"),
        }
        Ok(plan)
    }
    fn still_original(&self, step: &Step) -> bool {
        match step {
            Step::Position(m) => self.layout.desktop.windows.contains(&m.before),
            Step::Theme(i, before, _) => self.themes.get(*i) == Some(&Some(*before)),
            Step::Output(before, _) => self.sound.state.defaults.as_ref() == Some(before),
            Step::Volume(key, before, _) => self.level(key) == Some(*before),
        }
    }
    fn reverse(&self, step: &Step) -> Option<Step> {
        match step {
            Step::Position(m) => {
                let desktop = &self.layout.desktop;
                let current = desktop
                    .windows
                    .iter()
                    .find(|w| w.identity == m.before.identity && w.frame == m.after)?;
                desktop.screens.contains(&m.before.screen).then(|| {
                    Step::Position(Movement {
                        before: current.clone(),
                        after: m.before.frame,
                    })
                })
            }
            Step::Output(from, to) => (self.sound.state.defaults.as_ref() == Some(to)
                && self.available(from)
                && !self.sound.output_conflict())
            .then(|| Step::Output(to.clone(), from.clone())),
            Step::Volume(key, a, b) => (self.level(key) == Some(*b)
                && level_ok(*a)
                && self
                    .sound
                    .state
                    .channels
                    .iter()
                    .any(|c| c.key == *key && !self.sound.level_conflict(c)))
            .then(|| Step::Volume(key.clone(), *b, *a)),
            Step::Theme(i, a, b) => {
                (self.themes.get(*i) == Some(&Some(*b))).then_some(Step::Theme(*i, *b, *a))
            }
        }
    }
}

fn write_step(step: &Step) -> Result<Step> {
    let mut actual = step.clone();
    match &mut actual {
        Step::Position(m) => {
            ensure!(m.after.valid(), "invalid bounds");
            m.after = sys::layouts::place(&m.before, m.after)?;
        }
        Step::Theme(i, from, to) => {
            let setting = *THEMES.get(*i).context("invalid theme")?;
            ensure!(theme(*i) == Some(*from), "theme changed since preview");
            if to.is_none() {
                ensure!(
                    setting
                        .change()?
                        .is_some_and(|v| v.before == State::Inherited),
                    "theme backup unavailable"
                );
                setting.restore()?;
            } else {
                let value = |v| match v {
                    Some(true) => State::Light,
                    Some(false) => State::Dark,
                    None => State::Inherited,
                };
                let report = personalization::apply(&[Edit {
                    setting,
                    before: value(*from),
                    after: value(*to),
                }]);
                ensure!(
                    matches!(report.as_slice(), [(_, Applied::Done)]),
                    "could not apply theme"
                );
            }
        }
        Step::Output(old, new) => {
            let p = audio::scan()?;
            ensure!(
                p.state.defaults.as_ref() == Some(old),
                "audio changed since preview"
            );
            let index = |id: &str| {
                p.state
                    .outputs
                    .iter()
                    .position(|d| d.id == id)
                    .context("device disconnected")
            };
            audio::apply(
                &p,
                audio::Action::Roles(index(&new.console)?, index(&new.media)?),
            )?;
        }
        Step::Volume(key, from, to) => {
            let p = audio::scan()?;
            let index = p
                .state
                .channels
                .iter()
                .position(|c| c.name.is_empty() && c.key == *key && c.level.to_bits() == *from)
                .context("volume changed since preview")?;
            audio::apply(&p, audio::Action::LevelBits(index, *to))?;
            *to = audio::scan()?
                .state
                .channels
                .into_iter()
                .find(|c| c.key == *key)
                .context("device unavailable")?
                .level
                .to_bits();
        }
    }
    Ok(actual)
}

fn save_history(history: &[Vec<Step>]) -> Result<()> {
    local::put(UNDO, history)
}
pub fn apply(shown: &Panel, action: Action) -> Result<()> {
    let mut live = scan()?;
    ensure!(
        live.saved == shown.saved && live.history == shown.history,
        "scenes changed, refresh first"
    );
    match &action {
        Action::Save(name, parts) => {
            let capture = shown.capture(name, *parts)?;
            ensure!(
                capture == live.capture(name, *parts)?,
                "settings changed, refresh before saving"
            );
            live.saved.push(capture);
            return local::put(SAVED, &live.saved);
        }
        Action::Delete(name) => {
            live.saved.retain(|s| s.name != *name);
            ensure!(live.saved.len() < shown.saved.len(), "scene not found");
            return local::put(SAVED, &live.saved);
        }
        Action::Forget => {
            live.history.pop().context("no scene undo")?;
            return save_history(&live.history);
        }
        _ => {}
    }
    let plan = shown.preview(&action)?;
    ensure!(
        !plan.steps.is_empty()
            && plan == live.preview(&action)?
            && shown.layout.desktop.screens == live.layout.desktop.screens,
        "no changes or stale preview"
    );
    let reverting = action == Action::Undo;
    let mut history = live.history.clone();
    if !reverting {
        history.push(Vec::new());
    }
    let mut recorded = false;
    for step in &plan.steps {
        if reverting {
            let log = history.last().context("missing undo")?;
            let index = log
                .iter()
                .rposition(|s| live.reverse(s).as_ref() == Some(step))
                .context("undo changed")?;
            let actual = write_step(step)?;
            if actual != *step {
                // A constrained window or a rounded volume is still ours.
                // Read it back as the new starting point for a later retry.
                match (&mut history.last_mut().unwrap()[index], actual) {
                    (Step::Position(log), Step::Position(changed)) => log.after = changed.after,
                    (Step::Volume(_, _, level), Step::Volume(_, _, changed)) => *level = changed,
                    _ => bail!("unexpected undo result"),
                }
                save_history(&history)?;
                bail!("application limited the restored value");
            }
            history.last_mut().unwrap().remove(index);
        } else {
            history.last_mut().unwrap().push(step.clone());
            save_history(&history)?;
            match write_step(step) {
                Ok(actual) => *history.last_mut().unwrap().last_mut().unwrap() = actual,
                Err(e) => {
                    // A rejected change should not block undo of the successful
                    // items. Retain the inverse if readback is inconclusive.
                    if scan().is_ok_and(|p| p.history == history && p.still_original(step)) {
                        let last = history.last_mut().unwrap();
                        last.pop();
                        if last.is_empty() {
                            history.pop();
                        }
                        save_history(&history)?;
                    }
                    return Err(e);
                }
            }
        }
        if !recorded {
            home::record("scenes", if reverting { "restore" } else { "apply" });
            recorded = true;
        }
        if history.last().is_some_and(Vec::is_empty) {
            history.pop();
        }
        save_history(&history)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn panel() -> Panel {
        let mut p = Panel {
            themes: [Some(Some(true)), Some(Some(false))],
            ..Default::default()
        };
        let defaults = Defaults {
            console: "desk".into(),
            media: "desk".into(),
        };
        p.sound.state.defaults = Some(defaults);
        for name in ["desk", "tv"] {
            p.sound.state.outputs.push(audio::Output {
                id: name.into(),
                name: name.into(),
            });
            p.levels.push((audio::key(name, None), 0.25f32.to_bits()));
        }
        p
    }
    #[test]
    fn only_available_components_are_offered_for_capture() {
        let mut p = panel();
        assert_eq!(
            p.available_parts(),
            Parts {
                windows: false,
                output: true,
                level: true,
                themes: true
            }
        );
        p.levels.clear();
        p.themes = [Some(None), None];
        assert_eq!(
            p.available_parts(),
            Parts {
                windows: false,
                output: true,
                level: false,
                themes: false
            }
        );
        p.sound.state.outputs.clear();
        assert!(!p.available_parts().output);
        assert!(p.capture("Missing", Parts::ALL).is_err());
    }
    #[test]
    fn capture_skips_missing_devices_and_rejects_duplicate_names() -> Result<()> {
        let mut p = panel();
        let scene = p.capture("工作", Parts::ALL)?;
        assert!(scene.level.is_some());
        p.saved.push(scene);
        assert!(p.capture("工作", Parts::ALL).is_err());
        p.sound.state.outputs.clear();
        let plan = p.preview(&Action::Switch("工作".into(), false))?;
        assert_eq!(plan.skipped, 2);
        assert!(plan.steps.is_empty());
        Ok(())
    }
    #[test]
    fn preview_orders_volume_after_output_and_supports_layout_only() -> Result<()> {
        let mut p = panel();
        let mut scene = p.capture("Movie", Parts::ALL)?;
        scene.output = Some(Defaults {
            console: "tv".into(),
            media: "tv".into(),
        });
        scene.level = Some(0.8f32.to_bits());
        scene.themes[0] = Some(false);
        p.saved.push(scene);
        let plan = p.preview(&Action::Switch("Movie".into(), false))?;
        assert!(matches!(
            plan.steps.as_slice(),
            [Step::Theme(0, ..), Step::Output(..), Step::Volume(..)]
        ));
        assert!(
            p.preview(&Action::Switch("Movie".into(), true))?
                .steps
                .is_empty()
        );
        p.history.push(plan.steps);
        assert_eq!(p.preview(&Action::Undo)?.skipped, 3);
        p.themes[0] = Some(Some(false));
        assert_eq!(
            p.preview(&Action::Undo)?.steps,
            vec![Step::Theme(0, Some(false), Some(true))]
        );
        Ok(())
    }
}
