//! Session controls. Do not change a power plan or a startup setting.
use crate::{
    layouts::{Identity, Window},
    local,
    sys::controls as os,
};
use anyhow::{Result, ensure};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};
pub fn targets(front: Option<Window>) -> Vec<(Window, Pin)> {
    let mut list = crate::sys::layouts::scan().unwrap_or_default().windows;
    if let Some(w) = front {
        list.retain(|a| a.identity != w.identity);
        list.insert(0, w);
    }
    list.into_iter()
        .filter_map(|w| Some((w.clone(), state(&w).ok()?)))
        .collect()
}
pub fn foreground() -> Option<Window> {
    os::foreground()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin {
    Available,
    Owned,
    External,
}
pub fn state(w: &Window) -> Result<Pin> {
    let value = os::pinned(&w.identity).ok_or_else(|| anyhow::anyhow!("window changed"))?;
    Ok(if !value {
        Pin::Available
    } else if pins()?.contains(&w.identity) {
        Pin::Owned
    } else {
        Pin::External
    })
}
const KEY: &str = "PinnedWindows-v1";
fn pins() -> Result<Vec<Identity>> {
    Ok(local::get(KEY)?.unwrap_or_default())
}
pub fn toggle(w: &Window, on: bool) -> Result<()> {
    ensure!(
        state(w)? == if on { Pin::Available } else { Pin::Owned },
        "window changed"
    );
    let old = pins()?;
    let mut next = old.clone();
    if on {
        next.retain(|id| id != &w.identity && crate::sys::layouts::belongs_to_process(id));
        next.push(w.identity.clone());
        local::put(KEY, &next)?;
    } else {
        next.retain(|id| id != &w.identity);
    }
    if let Err(err) = os::set(&w.identity, on) {
        if on && os::pinned(&w.identity) == Some(false) {
            local::put(KEY, &old)?;
        }
        return Err(err);
    }
    if !on {
        local::put(KEY, &next)?;
    }
    Ok(())
}
pub struct Wake {
    _cancel: mpsc::Sender<()>,
    until: Instant,
}
impl Wake {
    pub fn start(minutes: u32) -> Result<Self> {
        ensure!([15, 60, 120].contains(&minutes), "invalid duration");
        let duration = Duration::from_secs(u64::from(minutes) * 60);
        let (cancel, stop) = mpsc::channel::<()>();
        let (start, result) = mpsc::channel();
        std::thread::Builder::new()
            .name("sill-awake".into())
            .spawn(move || {
                let ok = os::awake(true);
                if start.send(ok).is_ok() && ok {
                    let _ = stop.recv_timeout(duration);
                }
                os::awake(false);
            })?;
        ensure!(result.recv()?, "Windows refused the wake request");
        Ok(Self {
            _cancel: cancel,
            until: Instant::now() + duration,
        })
    }
    pub fn minutes(&self) -> u64 {
        self.until
            .saturating_duration_since(Instant::now())
            .as_secs()
            .div_ceil(60)
    }
}
const ORDER: &str = "ControlOrder-v1";
pub const ITEMS: [&str; 6] = ["home", "scenes", "audio", "layouts", "files", "studio"];
fn valid(order: &[String]) -> bool {
    order.len() == ITEMS.len() && ITEMS.iter().all(|s| order.iter().any(|id| id == s))
}
pub fn order() -> Vec<String> {
    local::get::<Vec<String>>(ORDER)
        .ok()
        .flatten()
        .filter(|v| valid(v))
        .unwrap_or_else(|| ITEMS.map(str::to_string).to_vec())
}
pub fn save(order: &[String]) -> Result<()> {
    ensure!(valid(order), "invalid order");
    local::put(ORDER, order)
}
#[test]
fn order_is_a_permutation() {
    let mut v = ITEMS.map(str::to_string);
    v.reverse();
    assert!(valid(&v));
    v[0] = v[1].clone();
    assert!(!valid(&v));
}
