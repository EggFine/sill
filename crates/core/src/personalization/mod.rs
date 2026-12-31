//! Current-account personalization. Only the enumerated settings and their
//! known choices can be written. A preview never touches the registry.

mod windows;

use anyhow::{Context as _, Result, ensure};

use crate::changes::{Change, Id, State};
use crate::sys::registry::Value;
use windows::Windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Navigation,
    Views,
    Extensions,
    Suggestions,
    SearchContent,
    Tips,
    Desktop,
    Taskbar,
    Appearance,
    Mouse,
}

impl Group {
    pub const EXPLORER: [Self; 3] = [Self::Navigation, Self::Views, Self::Extensions];
    pub const QUIET: [Self; 3] = [Self::Suggestions, Self::SearchContent, Self::Tips];
    pub const ALL: [Self; 4] = [Self::Desktop, Self::Taskbar, Self::Appearance, Self::Mouse];

    pub fn id(self) -> &'static str {
        match self {
            Self::Suggestions => "suggestions",
            Self::SearchContent => "search-content",
            Self::Tips => "tips",
            Self::Navigation => "navigation",
            Self::Views => "views",
            Self::Extensions => "extensions",
            Self::Desktop => "desktop",
            Self::Taskbar => "taskbar",
            Self::Appearance => "appearance",
            Self::Mouse => "mouse",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Expand,
    ShowAll,
    Libraries,
    HideEmpty,
    DefaultView,
    DownloadGroups,
    FullPath,
    Compact,
    StatusBar,
    IconsOnly,
    SendTo,
    GiveAccess,
    Share,
    Previous,
    StartTips,
    SettingsTips,
    ExplorerTips,
    CopilotNudges,
    CopilotButton,
    Highlights,
    StoreSuggestions,
    WindowsTips,
    Welcome,
    FinishSetup,
    Promotions,
    Computer,
    RecycleBin,
    UserFiles,
    Network,
    ControlPanel,
    Alignment,
    Search,
    Widgets,
    TaskView,
    SystemTheme,
    AppsTheme,
    Transparency,
    Animation,
    Acceleration,
}

impl Setting {
    pub const EXPLORER: [Self; 14] = [
        Self::Expand,
        Self::ShowAll,
        Self::Libraries,
        Self::HideEmpty,
        Self::DefaultView,
        Self::DownloadGroups,
        Self::FullPath,
        Self::Compact,
        Self::StatusBar,
        Self::IconsOnly,
        Self::SendTo,
        Self::GiveAccess,
        Self::Share,
        Self::Previous,
    ];
    pub const QUIET: [Self; 11] = [
        Self::StartTips,
        Self::SettingsTips,
        Self::ExplorerTips,
        Self::CopilotNudges,
        Self::CopilotButton,
        Self::Highlights,
        Self::StoreSuggestions,
        Self::WindowsTips,
        Self::Welcome,
        Self::FinishSetup,
        Self::Promotions,
    ];
    pub fn catalog() -> impl Iterator<Item = Self> {
        Self::ALL
            .into_iter()
            .chain(Self::QUIET)
            .chain(Self::EXPLORER)
    }

    pub const ALL: [Self; 14] = [
        Self::Computer,
        Self::RecycleBin,
        Self::UserFiles,
        Self::Network,
        Self::ControlPanel,
        Self::Alignment,
        Self::Search,
        Self::Widgets,
        Self::TaskView,
        Self::SystemTheme,
        Self::AppsTheme,
        Self::Transparency,
        Self::Animation,
        Self::Acceleration,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::StartTips => "start-tips",
            Self::SettingsTips => "settings-tips",
            Self::ExplorerTips => "sync-tips",
            Self::CopilotNudges => "copilot-nudges",
            Self::CopilotButton => "copilot-button",
            Self::Highlights => "highlights",
            Self::StoreSuggestions => "store-suggestions",
            Self::WindowsTips => "windows-tips",
            Self::Welcome => "welcome",
            Self::FinishSetup => "finish-setup",
            Self::Promotions => "promotions",
            Self::Expand => "expand-current",
            Self::ShowAll => "nav-all",
            Self::Libraries => "libraries",
            Self::HideEmpty => "hide-empty",
            Self::DefaultView => "default-view",
            Self::DownloadGroups => "download-groups",
            Self::FullPath => "full-path",
            Self::Compact => "compact",
            Self::StatusBar => "status-bar",
            Self::IconsOnly => "icons-only",
            Self::SendTo => "send-to",
            Self::GiveAccess => "give-access",
            Self::Share => "share",
            Self::Previous => "previous-versions",
            Self::Computer => "desktop-pc",
            Self::RecycleBin => "recycle-bin",
            Self::UserFiles => "user-files",
            Self::Network => "network",
            Self::ControlPanel => "control-panel",
            Self::Alignment => "alignment",
            Self::Search => "search",
            Self::Widgets => "widgets",
            Self::TaskView => "task-view",
            Self::SystemTheme => "system-theme",
            Self::AppsTheme => "apps-theme",
            Self::Transparency => "transparency",
            Self::Animation => "animation",
            Self::Acceleration => "acceleration",
        }
    }

    pub fn group(self) -> Group {
        match self {
            Self::Computer
            | Self::RecycleBin
            | Self::UserFiles
            | Self::Network
            | Self::ControlPanel => Group::Desktop,
            Self::Alignment | Self::Search | Self::Widgets | Self::TaskView => Group::Taskbar,
            Self::SystemTheme | Self::AppsTheme | Self::Transparency | Self::Animation => {
                Group::Appearance
            }
            Self::Acceleration => Group::Mouse,
            Self::Expand | Self::ShowAll | Self::Libraries | Self::HideEmpty => Group::Navigation,
            Self::DefaultView
            | Self::DownloadGroups
            | Self::FullPath
            | Self::Compact
            | Self::StatusBar
            | Self::IconsOnly => Group::Views,
            Self::SendTo | Self::GiveAccess | Self::Share | Self::Previous => Group::Extensions,
            Self::StartTips
            | Self::SettingsTips
            | Self::ExplorerTips
            | Self::CopilotNudges
            | Self::CopilotButton => Group::Suggestions,
            Self::Highlights | Self::StoreSuggestions => Group::SearchContent,
            Self::WindowsTips | Self::Welcome | Self::FinishSetup | Self::Promotions => Group::Tips,
        }
    }

    /// Ordered by the persisted Windows value. Never use a two-state switch
    /// for a setting with more than two values.
    pub fn options(self) -> &'static [State] {
        use State::*;
        match self {
            Self::DefaultView => &[Details, List, Tiles, Content, Icons],
            Self::Alignment => &[Left, Center],
            Self::Search => &[Hidden, Icon, Box, Label],
            Self::SystemTheme | Self::AppsTheme => &[Dark, Light],
            _ if self.group() == Group::Desktop => &[On, Off],
            _ => &[Off, On],
        }
    }

    fn decode(self, raw: Option<u32>) -> State {
        let Some(value) = raw else {
            return match self {
                Self::RecycleBin | Self::Widgets | Self::TaskView | Self::Transparency => State::On,
                Self::Animation | Self::Acceleration => State::Other,
                _ if self.group() == Group::Extensions => State::On,
                _ if self.group() == Group::Desktop => State::Off,
                _ => State::Inherited,
            };
        };
        // SPI_GETMOUSE distinguishes two nonzero acceleration levels.
        if self == Self::Acceleration && value == 2 {
            return State::On;
        }
        self.options()
            .get(value as usize)
            .copied()
            .unwrap_or(State::Other)
    }

    fn encode(self, value: State) -> Result<u32> {
        self.options()
            .iter()
            .position(|&v| v == value)
            .map(|i| i as u32)
            .context("invalid personalization choice")
    }

    pub fn status(self) -> Result<Status> {
        Ok(inspect(&Windows, self)?.status)
    }

    pub(crate) fn change(self) -> Result<Option<Change>> {
        change(&Windows, self)
    }

    pub(crate) fn restore(self) -> Result<()> {
        let mut system = Windows;
        restore(&mut system, self)?;
        windows::notify(&[self]);
        crate::home::record(self.id(), "restore");
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Ready,
    Managed,
    Unsupported,
    Conflict,
    IconsHidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub value: State,
    pub access: Access,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edit {
    pub setting: Setting,
    pub before: State,
    pub after: State,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    Done,
    Failed(String),
    NotRun,
}

/// Opt-in preview. Never replace a pending edit or implicitly hide a pinned app.
pub fn quiet_preset(current: impl IntoIterator<Item = (Setting, Status)>) -> Vec<Edit> {
    current
        .into_iter()
        .filter(|(s, v)| {
            Setting::QUIET.contains(s)
                && *s != Setting::CopilotButton
                && v.access == Access::Ready
                && matches!(v.value, State::On | State::Inherited)
        })
        .map(|(setting, status)| Edit {
            setting,
            before: status.value,
            after: State::Off,
        })
        .collect()
}

pub type Report = Vec<(Setting, Applied)>;

pub fn apply(edits: &[Edit]) -> Report {
    let results = run(&mut Windows, edits);
    let changed: Vec<_> = results
        .iter()
        .filter_map(|(s, r)| (*r == Applied::Done).then_some(*s))
        .collect();
    windows::notify(&changed);
    for e in edits
        .iter()
        .filter(|e| e.before != e.after && changed.contains(&e.setting))
    {
        crate::home::record(e.setting.id(), e.after.id());
    }
    results
}

/// All stored numbers are validated against the specific control. Keep both
/// values in one registry write so a torn pair cannot become a backup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Backup {
    original: Option<u32>,
    written: u32,
}

impl Backup {
    fn value(self) -> Value {
        let original = self
            .original
            .map_or_else(|| "-".to_owned(), |n| n.to_string());
        Value::text(&format!("v1:{original}:{}", self.written))
    }

    fn parse(setting: Setting, value: &Value) -> Result<Self> {
        let text = value.to_text();
        let (original, written) = text
            .strip_prefix("v1:")
            .and_then(|s| s.split_once(':'))
            .context("invalid personalization backup")?;
        let saved = Self {
            original: (original != "-").then(|| original.parse()).transpose()?,
            written: written.parse()?,
        };
        ensure!(
            saved.value() == *value
                && setting.decode(saved.original) != State::Other
                && setting.options().get(saved.written as usize).is_some(),
            "invalid personalization backup"
        );
        Ok(saved)
    }
}

trait Store {
    fn read(&self, setting: Setting) -> Result<(Access, Option<u32>)>;
    fn write(&mut self, setting: Setting, value: Option<u32>) -> Result<()>;
    fn backup(&self, setting: Setting) -> Result<Option<Backup>>;
    fn save(&mut self, setting: Setting, value: Option<Backup>) -> Result<()>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Snapshot {
    raw: Option<u32>,
    saved: Option<Backup>,
    status: Status,
}

fn inspect(store: &impl Store, setting: Setting) -> Result<Snapshot> {
    let saved = store.backup(setting)?;
    let (mut access, raw) = store.read(setting)?;
    let value = setting.decode(raw);
    if access == Access::Ready {
        if value == State::Other {
            access = Access::Unsupported;
        } else if saved.is_some_and(|b| raw != Some(b.written) && raw != b.original) {
            access = Access::Conflict;
        }
    }
    Ok(Snapshot {
        raw,
        saved,
        status: Status { value, access },
    })
}

fn change(store: &impl Store, setting: Setting) -> Result<Option<Change>> {
    // No backup means no need to query accessibility, mouse or policy APIs.
    if store.backup(setting)?.is_none() {
        return Ok(None);
    }
    let snapshot = inspect(store, setting)?;
    Ok(snapshot.saved.map(|saved| Change {
        id: Id::Personal(setting),
        before: setting.decode(saved.original),
        current: snapshot.status.value,
        conflict: snapshot.status.access != Access::Ready,
    }))
}

fn restore(store: &mut impl Store, setting: Setting) -> Result<()> {
    let snapshot = inspect(store, setting)?;
    ensure!(
        snapshot.status.access == Access::Ready,
        "preference no longer editable"
    );
    let backup = snapshot.saved.context("no personalization backup")?;
    if snapshot.raw != backup.original {
        store.write(setting, backup.original)?;
    }
    ensure!(
        store.read(setting)?.1 == backup.original,
        "could not verify the original value"
    );
    ensure!(
        store.backup(setting)? == Some(backup),
        "backup changed during restore"
    );
    store.save(setting, None)
}

fn prepare(store: &impl Store, edit: Edit) -> Result<Snapshot> {
    let snapshot = inspect(store, edit.setting)?;
    ensure!(
        snapshot.status.access == Access::Ready,
        "preference is read-only"
    );
    ensure!(
        snapshot.status.value == edit.before,
        "preference changed since preview"
    );
    edit.setting.encode(edit.after)?;
    Ok(snapshot)
}

fn commit(store: &mut impl Store, edit: Edit, snapshot: Snapshot) -> Result<()> {
    let setting = edit.setting;
    ensure!(
        prepare(store, edit)? == snapshot,
        "preference changed during apply"
    );
    let original = snapshot.saved.map_or(snapshot.raw, |b| b.original);
    if snapshot.saved.is_some() && edit.after == setting.decode(original) {
        return restore(store, setting);
    }
    if edit.after == edit.before {
        return Ok(());
    }
    let written = setting.encode(edit.after)?;
    let backup = Backup { original, written };
    store.save(setting, Some(backup))?;
    ensure!(
        store.backup(setting)? == Some(backup),
        "backup did not read back"
    );
    let result = (|| {
        ensure!(
            store.read(setting)? == (Access::Ready, snapshot.raw),
            "preference changed while backing up"
        );
        store.write(setting, Some(written))?;
        ensure!(
            store.read(setting)?.1 == Some(written),
            "Windows did not keep the preference"
        );
        Ok(())
    })();
    // A denied write must not leave a phantom change. If the write may
    // have succeeded, keep the original so the user can recover it.
    if result.is_err()
        && store.read(setting).is_ok_and(|(_, v)| v == snapshot.raw)
        && store.backup(setting)? == Some(backup)
    {
        store.save(setting, snapshot.saved)?;
    }
    result
}

fn run(store: &mut impl Store, edits: &[Edit]) -> Report {
    let mut results: Report = edits.iter().map(|e| (e.setting, Applied::NotRun)).collect();
    let mut snapshots = Vec::with_capacity(edits.len());
    for (i, &edit) in edits.iter().enumerate() {
        if edits[..i].iter().any(|e| e.setting == edit.setting) {
            results[i].1 = Applied::Failed("duplicate preference".to_owned());
            return results;
        }
        match prepare(store, edit) {
            Ok(snapshot) => snapshots.push(snapshot),
            Err(e) => {
                results[i].1 = Applied::Failed(format!("{e:#}"));
                return results;
            }
        }
    }
    for ((&edit, snapshot), (_, result)) in edits.iter().zip(snapshots).zip(&mut results) {
        match commit(store, edit, snapshot) {
            Ok(()) => *result = Applied::Done,
            Err(e) => {
                *result = Applied::Failed(format!("{e:#}"));
                break;
            }
        }
    }
    results
}

#[cfg(test)]
mod tests;
