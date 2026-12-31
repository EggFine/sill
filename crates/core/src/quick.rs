//! Global shortcuts only open a Sill view, never apply a system change.
use crate::{local, sys::hotkey};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

pub const SLOTS: usize = 6;
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preferences {
    pub tray: bool,
    pub keys: [String; SLOTS],
}
pub struct Listener {
    _owner: hotkey::Owner,
}

fn parse(text: &str) -> Result<(u32, u32)> {
    let mut parts = text
        .split('+')
        .map(|s| s.trim().to_ascii_uppercase())
        .collect::<Vec<_>>();
    let key = parts.pop().unwrap_or_default();
    let key = match key.as_bytes() {
        [b] if b.is_ascii_alphanumeric() => u32::from(*b),
        b"SPACE" => 32,
        _ => bail!("expected A-Z, 0-9 or Space"),
    };
    let mut mods = 0u32;
    for part in parts {
        let flag = match part.as_str() {
            "CTRL" => 2,
            "ALT" => 1,
            "SHIFT" => 4,
            _ => bail!("expected Ctrl, Alt or Shift"),
        };
        ensure!(mods & flag == 0, "duplicate modifier");
        mods |= flag;
    }
    ensure!(mods.count_ones() >= 2, "use at least two modifiers");
    Ok((mods, key))
}
impl Preferences {
    fn bindings(&self) -> Result<Vec<(usize, u32, u32)>> {
        let mut bindings = Vec::new();
        for (slot, text) in self.keys.iter().enumerate() {
            if text.trim().is_empty() {
                continue;
            }
            ensure!(text.len() <= 48, "shortcut too long");
            let (mods, key) = parse(text)?;
            ensure!(
                !bindings.iter().any(|&(_, m, k)| m == mods && k == key),
                "duplicate shortcut"
            );
            bindings.push((slot, mods, key));
        }
        Ok(bindings)
    }
    pub fn validate(&self) -> Result<()> {
        self.bindings().map(|_| ())
    }
    pub fn register(&self, send: impl Fn(usize) + Send + 'static) -> Result<Option<Listener>> {
        let keys = self.bindings()?;
        if keys.is_empty() {
            return Ok(None);
        }
        Ok(Some(Listener {
            _owner: hotkey::start(keys, send)?,
        }))
    }
}
pub fn load() -> Result<Preferences> {
    Ok(local::get("Shortcuts-v1")?.unwrap_or_default())
}
pub fn save(p: &Preferences) -> Result<()> {
    p.validate()?;
    local::put("Shortcuts-v1", p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_conflicts_and_never_binds_plain_input() {
        let mut p = Preferences::default();
        assert!(!p.tray && p.bindings().unwrap().is_empty());
        p.keys[2] = "CTRL + Alt + Space".into();
        assert_eq!(p.bindings().unwrap(), vec![(2, 3, 32)]);
        p.keys[5] = "alt+ctrl+space".into();
        assert!(p.validate().is_err());
        for bad in [
            "x",
            "Alt+Z",
            "Ctrl+Ctrl+Z",
            "Ctrl++Z",
            "Win+Shift+Q",
            "Ctrl+Alt+Delete",
            "Ctrl+Alt+zz",
        ] {
            assert!(parse(bad).is_err());
        }
    }
}
