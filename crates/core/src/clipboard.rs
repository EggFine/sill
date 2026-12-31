//! Volatile text history. No clipboard contents in preferences, logs, files or exports.
use crate::{
    local,
    sys::{clipboard as os, hotkey},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub minutes: u32,
    pub excluded: Vec<String>,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            minutes: 30,
            excluded: vec![],
        }
    }
}
impl Policy {
    pub fn allows(&self, exe: &str) -> bool {
        let exe = exe.to_lowercase();
        !exe.is_empty()
            && ![
                "1password",
                "bitwarden",
                "keepass",
                "dashlane",
                "lastpass",
                "protonpass",
                "credentialui",
                "enpass",
                "nordpass",
                "keeper",
                "authenticator",
                "windowssecurity",
                "passwordsafe",
            ]
            .iter()
            .any(|k| exe.contains(k))
            && !self.excluded.contains(&exe)
    }
    pub fn parse(minutes: u32, list: &str) -> Result<Self> {
        ensure!([5, 30, 60].contains(&minutes), "invalid retention");
        let mut excluded = vec![];
        for s in list
            .split([';', ',', '；', '，'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let item = s.to_lowercase();
            ensure!(
                item.ends_with(".exe")
                    && item.len() <= 200
                    && !item.contains(['\\', '/', '*', '?', '"', ':'])
                    && !item.chars().any(char::is_control),
                "use app.exe, app2.exe"
            );
            if !excluded.contains(&item) {
                excluded.push(item)
            }
        }
        ensure!(excluded.len() <= 80, "too many apps");
        Ok(Self { minutes, excluded })
    }
}
pub fn policy() -> Result<Policy> {
    let p: Policy = local::get("TextPrivacy-v1")?.unwrap_or_default();
    Policy::parse(p.minutes, &p.excluded.join(","))
}
pub fn save(p: &Policy) -> Result<()> {
    local::put(
        "TextPrivacy-v1",
        &Policy::parse(p.minutes, &p.excluded.join(","))?,
    )
}
pub fn sequence() -> u32 {
    os::sequence()
}
pub fn read(seq: u32, p: &Policy) -> Option<String> {
    os::read(seq, p)
}
pub struct Shortcut {
    _key: hotkey::Owner,
}
pub fn bind(p: Policy, notify: impl Fn(bool) + Send + 'static) -> Result<Shortcut> {
    // Explicit opt-in Ctrl + Alt + V. This registration ends on drop.
    Ok(Shortcut {
        _key: hotkey::start(vec![(0, 3, 0x56)], move |_| notify(os::paste(&p)))?,
    })
}

#[derive(Clone)]
pub struct Item {
    pub id: u64,
    pub text: String,
    pub pinned: bool,
    at: Instant,
}
#[derive(Default)]
pub struct History {
    items: Vec<Item>,
    counter: u64,
}
impl History {
    pub fn clear(&mut self) {
        self.items.clear()
    }
    pub fn remove(&mut self, id: u64) {
        self.items.retain(|e| e.id != id)
    }
    pub fn pin(&mut self, id: u64, now: Instant) {
        if let Some(e) = self.items.iter_mut().find(|e| e.id == id) {
            e.pinned = !e.pinned;
            e.at = now;
        }
        self.items.sort_by_key(|v| !v.pinned);
    }
    pub fn expire(&mut self, p: &Policy, now: Instant) -> bool {
        let n = self.items.len();
        self.items.retain(|v| {
            v.pinned
                || now.saturating_duration_since(v.at)
                    < Duration::from_secs(60 * u64::from(p.minutes))
        });
        self.items.len() != n
    }
    pub fn push(&mut self, text: String, now: Instant) {
        if text.trim().is_empty() || text.len() > 32768 {
            return;
        }
        let index = self.items.iter().position(|e| e.text == text);
        let pin = index.is_some_and(|i| self.items.remove(i).pinned);
        if self.items.len() == 50 {
            let Some(i) = self.items.iter().rposition(|v| !v.pinned) else {
                return;
            };
            self.items.remove(i);
        }
        self.counter += 1;
        self.items.insert(
            0,
            Item {
                id: self.counter,
                text,
                pinned: pin,
                at: now,
            },
        );
        self.items.sort_by_key(|v| !v.pinned);
    }
    pub fn search(&self, query: &str) -> impl Iterator<Item = &Item> {
        let q = query.trim().to_lowercase();
        self.items
            .iter()
            .filter(move |e| q.is_empty() || e.text.to_lowercase().contains(&q))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pin_dedupe_and_expire() {
        let now = Instant::now();
        let mut h = History::default();
        h.push("中文 ABC".into(), now);
        h.pin(1, now);
        for i in 0..100 {
            h.push(i.to_string(), now);
        }
        assert_eq!(h.search("").count(), 50);
        h.push("中文 ABC".into(), now);
        assert!(h.search("中").next().unwrap().pinned);
        assert_eq!(h.search("abc").count(), 1);
        h.expire(&Policy::default(), now + Duration::from_secs(1800));
        assert_eq!(h.search("").count(), 1);
        h.clear();
        assert_eq!(h.search("").count(), 0);
    }
    #[test]
    fn refuse_sensitive_sources_and_oversized_text() {
        let p = Policy::parse(5, "EDITOR.EXE；bank.exe").unwrap();
        for name in [
            "editor.exe",
            "KeePassXC.exe",
            "BANK.EXE",
            "Bitwarden.exe",
            "",
        ] {
            assert!(!p.allows(name));
        }
        assert!(p.allows("notepad.exe"));
        assert!(Policy::parse(30, "*.exe").is_err());
        let mut h = History::default();
        h.push("a".repeat(32769), Instant::now());
        assert_eq!(h.search("").count(), 0);
    }
}
