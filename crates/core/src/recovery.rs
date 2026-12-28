//! Local, versioned checkpoints for Sill preferences only. No dynamic registry
//! paths, elevated backups, files, clipboard text or system undo journals.
use crate::{automation, layouts, local, scenes, sys};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
const POINT: &str = "SettingsCheckpoint-v2";
const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GROUPS: [&str; 8] = [
    "Home",
    "Shortcuts-v1",
    "ControlOrder-v1",
    "Layouts",
    "LayoutLibrary-v1",
    "Scenes-v1",
    "Recommendations-v1",
    "SceneTriggers-v2",
];
type Values = [Option<Value>; GROUPS.len()];
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Snapshot {
    version: String,
    values: Values,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
struct Store {
    saved: Option<Snapshot>,
    interrupted: Option<Snapshot>,
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Panel {
    live: Values,
    record: Store,
    pub available: Vec<(&'static str, usize)>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Capture,
    Swap,
    Forget,
}
fn validate(values: &Values) -> Result<()> {
    for (i, v) in values.iter().enumerate() {
        let Some(v) = v else { continue };
        match i {
            0 => {
                let _: crate::home::Preferences = serde_json::from_value(v.clone())?;
            }
            1 => {
                serde_json::from_value::<crate::quick::Preferences>(v.clone())?.validate()?;
            }
            2 => {
                let _: Vec<String> = serde_json::from_value(v.clone())?;
            }
            3 => {
                let _: [Vec<layouts::Window>; 3] = serde_json::from_value(v.clone())?;
            }
            4 => {
                let _: Vec<crate::studio::Entry> = serde_json::from_value(v.clone())?;
            }
            5 => {
                let _: Vec<scenes::Scene> = serde_json::from_value(v.clone())?;
            }
            6 => {
                let _: automation::Prefs = serde_json::from_value(v.clone())?;
            }
            7 => {
                let _: Vec<automation::Trigger> = serde_json::from_value(v.clone())?;
            }
            _ => unreachable!(),
        }
    }
    Ok(())
}
fn collect() -> Result<Values> {
    let mut values = Values::default();
    for (i, key) in GROUPS.iter().enumerate() {
        values[i] = local::get(key)?;
    }
    validate(&values)?;
    Ok(values)
}
impl Panel {
    pub fn version(&self) -> Option<&str> {
        self.record.saved.as_ref().map(|v| v.version.as_str())
    }
    pub fn pending(&self) -> bool {
        self.record.interrupted.is_some()
    }
    pub fn diff(&self) -> Vec<usize> {
        self.record.saved.as_ref().map_or_else(Vec::new, |s| {
            (0..GROUPS.len())
                .filter(|i| s.values[*i] != self.live[*i])
                .collect()
        })
    }
    fn transition(&self, action: Action) -> Result<Store> {
        let snapshot = Snapshot {
            version: VERSION.into(),
            values: self.live.clone(),
        };
        let mut record = self.record.clone();
        ensure!(
            !self.pending() || action == Action::Swap,
            "finish pending restore first"
        );
        match action {
            Action::Capture => record.saved = Some(snapshot),
            Action::Forget => record.saved = None,
            Action::Swap => {
                let saved = record.saved.as_ref().context("no checkpoint")?;
                validate(&saved.values)?;
                let before = record.interrupted.get_or_insert(snapshot);
                validate(&before.values)?;
                for (i, now) in self.live.iter().enumerate() {
                    ensure!(
                        *now == before.values[i] || *now == saved.values[i],
                        "a setting changed during recovery"
                    );
                }
            }
        }
        Ok(record)
    }
}
fn record() -> Result<Store> {
    Ok(local::get(POINT)?.unwrap_or_default())
}
pub fn scan() -> Result<Panel> {
    let mut available = Vec::new();
    for (page, key) in [
        ("layouts", "WindowUndo"),
        ("scenes", "SceneUndo-v1"),
        ("batch", "RenameUndo-v1"),
        ("audio", "Audio-v1"),
        ("quick", "PinnedWindows-v1"),
    ] {
        if let Some(v) = local::get::<Value>(key)? {
            let n = match page {
                "batch" => v["batches"].as_array().map_or(0, Vec::len),
                "audio" => {
                    usize::from(!v["output"].is_null())
                        + v["levels"].as_object().map_or(0, serde_json::Map::len)
                }
                _ => v.as_array().map_or(0, Vec::len),
            };
            if n > 0 {
                available.push((page, n));
            }
        }
    }
    Ok(Panel {
        live: collect()?,
        record: record()?,
        available,
    })
}
pub fn apply(shown: &Panel, action: Action) -> Result<()> {
    let _guard = sys::batch::lock()?;
    ensure!(
        record()? == shown.record && collect()? == shown.live,
        "settings changed, refresh first"
    );
    let mut next = shown.transition(action)?;
    // Persist *both* directions before any writes. Nothing is applied when a
    // checkpoint exceeds the per-value cap. Retry resumes the same transaction.
    local::put(POINT, &next)?;
    if action == Action::Swap {
        let target = &next.saved.as_ref().context("missing checkpoint")?.values;
        for i in shown.diff() {
            let key = GROUPS[i];
            ensure!(
                local::get::<Value>(key)? == shown.live[i],
                "setting changed during restore"
            );
            match &target[i] {
                Some(v) => local::put(key, v)?,
                None => local::clear(key)?,
            }
        }
        ensure!(&collect()? == target, "restore incomplete");
        next.saved = next.interrupted.take();
        local::put(POINT, &next)?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resumable_exchange_preserves_missing_values_and_detects_conflict() -> Result<()> {
        let mut p = Panel::default();
        p.record = p.transition(Action::Capture)?;
        p.live[0] = Some(serde_json::to_value(crate::home::Preferences::default())?);
        assert_eq!(p.diff(), vec![0]);
        p.record = p.transition(Action::Swap)?;
        assert!(p.pending() && p.transition(Action::Forget).is_err());
        p.live[0] = None;
        assert!(p.transition(Action::Swap).is_ok());
        p.live[2] = Some(serde_json::json!(["a"]));
        assert!(p.transition(Action::Swap).is_err());
        Ok(())
    }
    #[test]
    fn invalid_records_do_not_apply() {
        let mut values = Values::default();
        values[3] = Some(serde_json::json!([]));
        assert!(validate(&values).is_err());
        assert!(
            !GROUPS
                .iter()
                .any(|k| k.contains("Undo") || k.contains("Clipboard") || k.contains("Backup"))
        );
    }
}
