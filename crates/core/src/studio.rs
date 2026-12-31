//! Local layout collection. Draft changes are pure until explicitly applied.
use crate::{
    layouts::{self, Movement, Panel, Rect, Screen, Window},
    local, sys,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

const KEY: &str = "LayoutLibrary-v1";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub starred: bool,
    pub windows: Vec<Window>,
    // Map the device-interface digest to the display name at capture time.
    pub links: Vec<(String, String)>,
}
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Library {
    pub state: Panel,
    pub entries: Vec<Entry>,
    pub links: Vec<(String, String)>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub live: Option<usize>,
    pub display: Option<usize>,
    pub rect: Rect,
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub saved: Vec<Window>,
    pub tiles: Vec<Tile>,
}
#[derive(Clone, Debug)]
pub enum Edit {
    Save(String, Draft),
    Rename(usize, String),
    Copy(usize, String),
    Star(usize),
    Remove(usize),
    Place(Draft),
    Undo,
}
fn unique<T>(mut matches: impl Iterator<Item = T>) -> Option<T> {
    let one = matches.next()?;
    matches.next().is_none().then_some(one)
}
fn screen_for(
    s: &Screen,
    links: &[(String, String)],
    now: &[(String, String)],
    screens: &[Screen],
) -> Option<usize> {
    let mut keys = links.iter().filter(|(_, name)| name == &s.id);
    let name = if let Some((key, _)) = keys.next() {
        if keys.next().is_some() {
            return None;
        }
        &unique(now.iter().filter(|(k, _)| k == key))?.1
    } else {
        &s.id
    };
    screens.iter().position(|v| &v.id == name)
}
impl Library {
    pub fn draft(&self, entry: &Entry) -> Draft {
        let desktop = &self.state.desktop;
        let tiles = entry
            .windows
            .iter()
            .map(|w| {
                let live = layouts::find(w, &entry.windows, &desktop.windows)
                    .and_then(|a| desktop.windows.iter().position(|b| b == a));
                let display = screen_for(&w.screen, &entry.links, &self.links, &desktop.screens);
                let rect = display
                    .and_then(|i| w.frame.fit(w.screen.work, desktop.screens[i].work))
                    .unwrap_or(w.frame);
                Tile {
                    live,
                    display,
                    rect,
                    enabled: true,
                }
            })
            .collect();
        Draft {
            tiles,
            saved: entry.windows.clone(),
        }
    }
    pub fn current(&self) -> Draft {
        self.from_windows(&self.state.desktop.windows)
    }
    pub fn from_windows(&self, windows: &[Window]) -> Draft {
        self.draft(&Entry {
            name: String::new(),
            starred: false,
            windows: windows.to_vec(),
            links: vec![],
        })
    }
    pub fn candidates(&self, d: &Draft, i: usize) -> Vec<usize> {
        let Some(src) = d.saved.get(i) else {
            return vec![];
        };
        self.state
            .desktop
            .windows
            .iter()
            .enumerate()
            .filter(|(j, w)| {
                src.identity.key == w.identity.key
                    && !d
                        .tiles
                        .iter()
                        .enumerate()
                        .any(|(k, t)| i != k && t.live == Some(*j))
            })
            .map(|(j, _)| j)
            .collect()
    }
    pub fn plan(&self, d: &Draft) -> Result<Vec<Movement>> {
        ensure!(d.saved.len() == d.tiles.len(), "invalid layout");
        let mut moves = vec![];
        for (i, t) in d.tiles.iter().enumerate().filter(|(_, t)| t.enabled) {
            if let (Some(j), Some(k)) = (t.live, t.display) {
                ensure!(
                    self.candidates(d, i).contains(&j),
                    "invalid or duplicate match"
                );
                let before = self.state.desktop.windows[j].clone();
                let screen = self
                    .state
                    .desktop
                    .screens
                    .get(k)
                    .context("display missing")?;
                if t.rect != before.frame {
                    ensure!(
                        t.rect.visible(std::slice::from_ref(screen)),
                        "drag the window into the work area"
                    );
                    moves.push(Movement {
                        before,
                        after: t.rect,
                    });
                }
            }
        }
        Ok(moves)
    }
    fn change(&self, action: Edit) -> Result<Vec<Entry>> {
        let mut items = self.entries.clone();
        match action {
            Edit::Save(name, d) => {
                self.plan(&d)?;
                let mut windows = vec![];
                for t in d.tiles.into_iter().filter(|t| t.enabled) {
                    if let (Some(j), Some(k)) = (t.live, t.display) {
                        let mut window = self.state.desktop.windows[j].clone();
                        window.screen = self.state.desktop.screens[k].clone();
                        window.frame = t.rect;
                        windows.push(window);
                    }
                }
                ensure!(!windows.is_empty(), "no selected windows");
                items.push(Entry {
                    name,
                    windows,
                    links: self.links.clone(),
                    starred: false,
                });
            }
            Edit::Rename(i, name) => items.get_mut(i).context("missing layout")?.name = name,
            Edit::Copy(i, name) => {
                let mut entry = items.get(i).context("missing layout")?.clone();
                entry.name = name;
                entry.starred = false;
                items.push(entry);
            }
            Edit::Star(i) => {
                let e = items.get_mut(i).context("missing layout")?;
                e.starred = !e.starred;
            }
            Edit::Remove(i) => {
                ensure!(i < items.len(), "missing layout");
                items.remove(i);
            }
            _ => anyhow::bail!("expected library change"),
        }
        ensure!(items.len() <= 32, "up to 32 layouts");
        for (i, e) in items.iter().enumerate() {
            ensure!(
                !e.name.trim().is_empty()
                    && e.name.trim() == e.name
                    && e.name.chars().count() <= 40
                    && !e.name.chars().any(char::is_control),
                "enter a name of 1 to 40 characters"
            );
            ensure!(
                !items[..i]
                    .iter()
                    .any(|a| a.name.to_lowercase() == e.name.to_lowercase()),
                "name already exists"
            );
        }
        items.sort_by_key(|e| !e.starred);
        Ok(items)
    }
}
impl Tile {
    pub fn place(&mut self, screen: Rect, x: i32, y: i32) {
        if !screen.valid() || !self.rect.valid() {
            return;
        }
        self.rect.x = x.clamp(screen.x, screen.x + (screen.w - self.rect.w).max(0));
        self.rect.y = y.clamp(screen.y, screen.y + (screen.h - self.rect.h).max(0));
    }
    pub fn retarget(&mut self, i: usize, from: Rect, screens: &[Screen]) {
        if let Some(s) = screens.get(i)
            && let Some(frame) = self.rect.fit(from, s.work)
        {
            self.display = Some(i);
            self.rect = frame;
            self.place(s.work, frame.x, frame.y);
        }
    }
}
pub fn scan() -> Result<Library> {
    let state = layouts::scan()?;
    let mut links = sys::layouts::connected().unwrap_or_default();
    links.sort();
    Ok(Library {
        state,
        entries: local::get(KEY)?.unwrap_or_default(),
        links,
    })
}
pub fn apply(shown: &Library, edit: Edit) -> Result<()> {
    let fresh = scan()?;
    ensure!(shown.entries == fresh.entries, "library changed");
    match edit {
        Edit::Place(d) => {
            ensure!(*shown == fresh, "desktop changed, refresh");
            let moves = fresh.plan(&d)?;
            ensure!(!moves.is_empty(), "nothing to move");
            layouts::execute(fresh.state, moves, false)
        }
        Edit::Undo => layouts::apply(&shown.state, layouts::Action::Undo),
        other => {
            if matches!(other, Edit::Save(..)) {
                ensure!(*shown == fresh, "desktop changed, refresh");
            }
            local::put(KEY, &fresh.change(other)?)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::Identity;
    fn pair() -> Library {
        let mut l = Library::default();
        let work = Rect {
            x: -1440,
            y: 0,
            w: 1440,
            h: 900,
        };
        let screen = Screen {
            id: "1".into(),
            primary: true,
            work,
        };
        l.state.desktop.screens.push(screen.clone());
        l.links.push(("dock".into(), "1".into()));
        for i in 0..2 {
            l.state.desktop.windows.push(Window {
                screen: screen.clone(),
                title: "editor.exe".into(),
                identity: Identity {
                    hwnd: i + 1,
                    pid: 1,
                    start: 1,
                    key: [1; 32],
                },
                frame: Rect {
                    x: -1400 + (i as i32) * 700,
                    y: 20,
                    w: 602,
                    h: 720,
                },
            });
        }
        l
    }
    #[test]
    fn ambiguous_apps_require_distinct_manual_choices() -> Result<()> {
        let mut l = pair();
        let entry = l.change(Edit::Save("work".into(), l.current()))?.remove(0);
        for w in &mut l.state.desktop.windows {
            w.identity.start += 1;
        }
        let mut d = l.draft(&entry);
        assert!(l.plan(&d)?.is_empty());
        assert_eq!(l.candidates(&d, 0), [0, 1]);
        d.tiles[0].live = Some(1);
        assert_eq!(l.candidates(&d, 1), [0]);
        d.tiles[1].live = Some(1);
        assert!(l.plan(&d).is_err());
        d.tiles[1].live = Some(0);
        assert_eq!(l.plan(&d)?.len(), 2);
        d.tiles[1].enabled = false;
        assert_eq!(l.plan(&d)?.len(), 1);
        Ok(())
    }
    #[test]
    fn display_numbers_can_be_reused_without_stealing_windows() -> Result<()> {
        let mut l = pair();
        let entry = l.change(Edit::Save("work".into(), l.current()))?.remove(0);
        l.links[0].0 = "other".into();
        assert_eq!(l.draft(&entry).tiles[0].display, None);
        l.state.desktop.screens.push(Screen {
            id: "7".into(),
            work: Rect {
                x: 0,
                y: -600,
                w: 960,
                h: 600,
            },
            primary: false,
        });
        l.links.push(("dock".into(), "7".into()));
        let mut d = l.draft(&entry);
        let t = &mut d.tiles[0];
        assert_eq!(t.display, Some(1));
        assert_eq!(t.rect.h, 480);
        t.place(l.state.desktop.screens[1].work, -9000, 8000);
        assert_eq!((t.rect.x, t.rect.y), (0, -480));
        assert_eq!(l.plan(&d)?.len(), 2);
        Ok(())
    }
    #[test]
    fn favorite_rename_copy_delete_do_not_modify_legacy_slots() -> Result<()> {
        let mut l = pair();
        l.state.slots[0] = l.state.desktop.windows.clone();
        l.entries = l.change(Edit::Save("Day".into(), l.from_windows(&l.state.slots[0])))?;
        assert!(l.change(Edit::Copy(0, "day".into())).is_err());
        l.entries = l.change(Edit::Copy(0, "Night".into()))?;
        l.entries = l.change(Edit::Star(1))?;
        assert_eq!(l.entries[0].name, "Night");
        l.entries = l.change(Edit::Rename(0, "N".into()))?;
        l.entries = l.change(Edit::Remove(1))?;
        assert_eq!(l.entries[0].name, "N");
        assert_eq!(l.state.slots[0].len(), 2);
        Ok(())
    }
}
