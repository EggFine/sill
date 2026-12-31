//! Window geometry only. Never persist document titles or restart apps.
use crate::{home, local, sys::layouts as os};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub fn valid(self) -> bool {
        self.x.unsigned_abs() <= 1_000_000
            && self.y.unsigned_abs() <= 1_000_000
            && (1..=1_000_000).contains(&self.w)
            && (1..=1_000_000).contains(&self.h)
    }
    /// Check each work area separately. Negative origins are normal, and
    /// an L-shaped desktop can have holes inside its bounding rectangle.
    pub fn visible(self, screens: &[Screen]) -> bool {
        self.valid()
            && screens.iter().any(|s| {
                let r = s.work;
                r.valid()
                    && self.x < r.x + r.w
                    && self.x + self.w > r.x
                    && self.y < r.y + r.h
                    && self.y + self.h > r.y
            })
    }
    fn rescue(self, work: Self) -> Option<Self> {
        if !self.valid() || !work.valid() {
            return None;
        }
        // Prefer translation over resizing. An oversized window still
        // has its upper-left corner and caption in reach.
        Some(Self {
            x: work.x + (work.w - self.w).max(0) / 2,
            y: work.y + (work.h - self.h).max(0) / 2,
            ..self
        })
    }
    pub(crate) fn fit(self, old: Self, new: Self) -> Option<Self> {
        if !self.valid() || !old.valid() || !new.valid() {
            return None;
        }
        if old == new {
            return Some(self);
        }
        fn axis(pos: i32, length: i32, from: i32, a: i32, to: i32, b: i32) -> (i32, i32) {
            let scale = |v: i32| (i64::from(v) * i64::from(b)) / i64::from(a);
            let size = scale(length).clamp(1, b.into()) as i32;
            (
                to + scale(pos - from).clamp(0, (b - size).into()) as i32,
                size,
            )
        }
        let (x, w) = axis(self.x, self.w, old.x, old.w, new.x, new.w);
        let (y, h) = axis(self.y, self.h, old.y, old.h, new.y, new.h);
        Some(Self { x, y, w, h })
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screen {
    pub id: String,
    pub work: Rect,
    pub primary: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub hwnd: usize,
    pub pid: u32,
    pub start: u64,
    pub key: [u8; 32],
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub identity: Identity,
    pub title: String,
    pub screen: Screen,
    pub frame: Rect,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desktop {
    pub screens: Vec<Screen>,
    pub windows: Vec<Window>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Movement {
    pub before: Window,
    pub after: Rect,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Save(usize),
    Recall(usize),
    Gather(usize),
    Rescue(usize),
    Move(usize, usize),
    Undo,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub moves: Vec<Movement>,
    pub skipped: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Panel {
    pub desktop: Desktop,
    pub slots: [Vec<Window>; 3],
    undo: Vec<Movement>,
}

pub(crate) fn find<'a>(saved: &Window, slot: &[Window], live: &'a [Window]) -> Option<&'a Window> {
    if let Some(exact) = live.iter().find(|w| w.identity == saved.identity) {
        return Some(exact);
    }
    let same = |w: &&Window| w.identity.key == saved.identity.key;
    if slot.iter().filter(same).count() != 1 {
        return None;
    }
    let mut candidates = live.iter().filter(same);
    let one = candidates.next()?;
    candidates.next().is_none().then_some(one)
}
impl Panel {
    pub fn preview(&self, action: Action) -> Plan {
        self.selected(action, &[])
    }
    pub fn selected(&self, action: Action, excluded: &[usize]) -> Plan {
        let mut plan = Plan::default();
        let live = &self.desktop.windows;
        let screens = &self.desktop.screens;
        fn add(plan: &mut Plan, before: &Window, after: Option<Rect>) {
            if let Some(after) = after.filter(|r| r.valid()) {
                if before.frame != after {
                    plan.moves.push(Movement {
                        before: before.clone(),
                        after,
                    });
                }
            } else {
                plan.skipped += 1;
            }
        }
        match action {
            Action::Save(_) => {}
            Action::Rescue(i) => {
                if let Some(target) = screens.get(i) {
                    for w in live.iter().filter(|w| {
                        !w.frame.visible(screens) && !excluded.contains(&w.identity.hwnd)
                    }) {
                        add(&mut plan, w, w.frame.rescue(target.work));
                    }
                }
            }
            Action::Move(index, i) => {
                if let (Some(w), Some(target)) = (live.get(index), screens.get(i)) {
                    let dest = if !w.frame.visible(screens) {
                        w.frame.rescue(target.work)
                    } else {
                        w.frame.fit(w.screen.work, target.work)
                    };
                    add(&mut plan, w, dest);
                }
            }
            Action::Gather(i) => {
                if let Some(target) = screens.get(i) {
                    for w in live {
                        if w.screen.id != target.id {
                            add(&mut plan, w, w.frame.fit(w.screen.work, target.work));
                        }
                    }
                }
            }
            Action::Recall(i) => {
                if let Some(slot) = self.slots.get(i) {
                    for item in slot {
                        let Some(w) = find(item, slot, live) else {
                            plan.skipped += 1;
                            continue;
                        };
                        let target = screens.iter().find(|s| s.id == item.screen.id);
                        add(
                            &mut plan,
                            w,
                            target.and_then(|s| {
                                item.frame.fit(item.screen.work, s.work).and_then(|r| {
                                    if r.visible(screens) {
                                        Some(r)
                                    } else {
                                        r.rescue(s.work)
                                    }
                                })
                            }),
                        );
                    }
                }
            }
            Action::Undo => {
                for m in &self.undo {
                    let current = live
                        .iter()
                        .find(|w| w.identity == m.before.identity && w.frame == m.after);
                    if let Some(w) = current.filter(|_| screens.contains(&m.before.screen)) {
                        add(&mut plan, w, Some(m.before.frame));
                    } else {
                        plan.skipped += 1;
                    }
                }
            }
        }
        plan
    }
}
pub fn scan() -> Result<Panel> {
    let mut desktop = os::scan()?;
    desktop.windows.sort_by_key(|w| w.identity.hwnd);
    Ok(Panel {
        desktop,
        slots: local::get("Layouts")?.unwrap_or_default(),
        undo: local::get("WindowUndo")?.unwrap_or_default(),
    })
}

fn remember(backups: &mut Vec<Movement>, m: &Movement) {
    // Preserve the very first bounds across consecutive Sill operations.
    // An intervening manual move starts a new chain.
    let mut next = m.clone();
    if let Some(index) = backups
        .iter()
        .position(|b| b.before.identity == m.before.identity)
    {
        let prev = backups.remove(index);
        if prev.after == m.before.frame {
            next.before = prev.before;
        }
    }
    backups.push(next);
}
pub fn apply(panel: &Panel, action: Action) -> Result<()> {
    apply_selected(panel, action, &[])
}
pub fn apply_selected(panel: &Panel, action: Action, excluded: &[usize]) -> Result<()> {
    let mut current = scan()?;
    ensure!(current == *panel, "desktop changed, refresh the preview");
    if let Action::Save(i) = action {
        ensure!(
            i < current.slots.len() && !current.desktop.windows.is_empty(),
            "no windows or invalid slot"
        );
        current.slots[i] = current.desktop.windows;
        return local::put("Layouts", &current.slots);
    }
    let plan = current.selected(action, excluded);
    ensure!(!plan.moves.is_empty(), "no matching windows to move");
    execute(current, plan.moves, action == Action::Undo)
}

/// Also used by the editor after comparing a fresh desktop to the reviewed snapshot.
pub(crate) fn execute(current: Panel, moves: Vec<Movement>, undo: bool) -> Result<()> {
    let mut backups = current.undo;
    // A minimized or hidden window may reappear, keep its undo record.
    backups.retain(|b| os::belongs_to_process(&b.before.identity));
    let mut recorded = false;
    for m in moves {
        let previous = backups.clone();
        if !undo {
            remember(&mut backups, &m);
            local::put("WindowUndo", &backups)?;
        }
        let actual = match os::place(&m.before, m.after) {
            Ok(rect) => rect,
            Err(err) => {
                if !undo && os::scan().is_ok_and(|d| d.windows.contains(&m.before)) {
                    local::put("WindowUndo", &previous)?;
                }
                return Err(err);
            }
        };
        if !recorded {
            home::record("layouts", if undo { "restore" } else { "apply" });
            recorded = true;
        }
        if actual != m.after {
            if let Some(b) = backups
                .iter_mut()
                .find(|b| b.before.identity == m.before.identity)
            {
                b.after = actual;
            }
            local::put("WindowUndo", &backups)?;
            ensure!(
                !undo,
                "application limited window size, original size not restored"
            );
        } else if undo {
            backups.retain(|b| b.before.identity != m.before.identity);
            local::put("WindowUndo", &backups)?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn window(id: usize, x: i32) -> Window {
        Window {
            title: "editor.exe".into(),
            identity: Identity {
                hwnd: id,
                pid: 42,
                start: 500,
                key: [4; 32],
            },
            screen: Screen {
                id: "left".into(),
                work: Rect {
                    x: -1600,
                    y: 0,
                    w: 1600,
                    h: 900,
                },
                primary: false,
            },
            frame: Rect {
                x,
                y: 10,
                w: 800,
                h: 600,
            },
        }
    }
    #[test]
    fn rescue_skips_visible_and_partially_visible_windows_on_a_single_monitor() {
        let mut p = example();
        p.desktop
            .windows
            .extend([window(2, -30), window(3, 1), window(4, 0)]);
        let plan = p.preview(Action::Rescue(0));
        assert_eq!(plan.moves.len(), 2);
        assert_eq!(p.selected(Action::Rescue(0), &[3]).moves.len(), 1);
        for m in plan.moves {
            assert_eq!(m.before.frame.w, m.after.w);
            p.desktop
                .windows
                .iter_mut()
                .find(|w| w.identity == m.before.identity)
                .unwrap()
                .frame = m.after;
        }
        assert!(p.preview(Action::Rescue(0)).moves.is_empty());
    }
    #[test]
    fn offscreen_in_a_gap_and_oversized_caption() {
        let mut p = example();
        let area = Rect {
            x: 100,
            y: 1200,
            w: 960,
            h: 720,
        };
        p.desktop.screens.push(Screen {
            id: "bottom".into(),
            primary: false,
            work: area,
        });
        p.desktop.windows.push(window(2, 200));
        p.desktop.windows[1].frame.w = 1500;
        let m = p.preview(Action::Rescue(1)).moves.remove(0);
        assert_eq!((m.after.x, m.after.w), (100, 1500));
        assert!(m.after.visible(&p.desktop.screens));
        assert_eq!(p.preview(Action::Move(0, 1)).moves.len(), 1);
        p.slots[0][0].frame.x = 4000;
        assert!(
            p.preview(Action::Recall(0)).moves[0]
                .after
                .visible(&p.desktop.screens)
        );
    }
    fn example() -> Panel {
        let mut p = Panel::default();
        let w = window(1, -1200);
        p.desktop.screens.push(w.screen.clone());
        p.desktop.windows.push(w);
        p.slots[0].push(window(2, -1500));
        p
    }
    #[test]
    fn only_match_reopened_apps_when_unique() {
        let mut p = example();
        assert_eq!(p.preview(Action::Recall(0)).moves.len(), 1);
        p.desktop.windows.push(window(3, -1100));
        assert_eq!(p.preview(Action::Recall(0)).skipped, 1);
        p.desktop.windows.push(window(2, -1100));
        assert_eq!(
            p.preview(Action::Recall(0)).moves[0].before.identity.hwnd,
            2
        );
        p.desktop.screens.clear();
        assert_eq!(p.preview(Action::Recall(0)).skipped, 1);
    }
    #[test]
    fn scale_clamps_negative_coordinates_and_rejects_bad_data() {
        let w = window(1, -1800);
        let dst = Rect {
            x: 0,
            y: 80,
            w: 800,
            h: 450,
        };
        assert_eq!(
            w.frame.fit(w.screen.work, dst),
            Some(Rect {
                x: 0,
                y: 85,
                w: 400,
                h: 300
            })
        );
        assert!(w.frame.fit(Rect { w: 0, ..dst }, dst).is_none());
        assert!(!Rect { x: i32::MIN, ..dst }.valid());
    }
    #[test]
    fn undo_requires_original_window_and_no_external_moves() {
        let mut p = example();
        for x in [-1400, -1500] {
            p.slots[0][0].frame.x = x;
            let m = p.preview(Action::Recall(0)).moves.remove(0);
            remember(&mut p.undo, &m);
            p.desktop.windows[0].frame = m.after;
        }
        assert_eq!(p.preview(Action::Undo).moves[0].after.x, -1200);
        p.desktop.windows[0].frame.x += 1;
        assert!(p.preview(Action::Undo).moves.is_empty());
        p.desktop.windows[0] = window(7, -1500);
        assert!(p.preview(Action::Undo).moves.is_empty());
    }
}
