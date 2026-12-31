//! Windows mapping for the fixed set of preferences. All writes use HKCU
//! or a documented per-user system parameter. Policy keys are read only.

use anyhow::{Context as _, Result, ensure};

#[cfg(not(test))]
use crate::sys::registry;
#[cfg(test)]
use tests::registry;

use super::{Access, Backup, Group, Setting, Store};
use crate::sys::{
    preferences,
    registry::{
        Hive::{Machine, User},
        Value,
    },
    shell,
};

const CABINET: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\CabinetState";
const DOWNLOADS: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\Bags\AllFolders\Shell\{885A186E-A440-4ADA-812B-DB871B942259}";
const GENERIC: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\Shell\Bags\AllFolders\Shell\{5C4F28B5-F869-4E84-8E60-F11DB97C5CC7}";
const BLOCKED: &str = r"Software\Microsoft\Windows\CurrentVersion\Shell Extensions\Blocked";
const SEARCH_SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\SearchSettings";
const CONTENT: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const CLOUD: &str = r"Software\Policies\Microsoft\Windows\CloudContent";
const ENGAGEMENT: &str = r"Software\Microsoft\Windows\CurrentVersion\UserProfileEngagement";
const SUGGESTED: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\Windows.SystemToast.Suggested";
const BACKUP: &str = r"Software\Sill\Backup\Personalization";
const ICONS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel";
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const SEARCH: &str = r"Software\Microsoft\Windows\CurrentVersion\Search";
const COLORS: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
const POLICIES: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";
const EXPLORER: &str = r"Software\Policies\Microsoft\Windows\Explorer";
const DESKTOP: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\NonEnum";
const DSH: &str = r"Software\Policies\Microsoft\Dsh";
const SEARCH_POLICY: &str = r"Software\Policies\Microsoft\Windows\Windows Search";
const PERSONALIZATION: &str = r"Software\Policies\Microsoft\Windows\Personalization";
const SYSTEM: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\System";

pub(super) struct Windows;

enum Target {
    Template,
    Extension(&'static str),
    Registry(&'static str, &'static str),
    Animation,
    Mouse,
}

impl Setting {
    fn target(self) -> Target {
        use Target::Registry;
        match self {
            Self::Computer => Registry(ICONS, "{20D04FE0-3AEA-1069-A2D8-08002B30309D}"),
            Self::RecycleBin => Registry(ICONS, "{645FF040-5081-101B-9F08-00AA002F954E}"),
            Self::UserFiles => Registry(ICONS, "{59031A47-3F72-44A7-89C5-5595FE6B30EE}"),
            Self::Network => Registry(ICONS, "{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}"),
            Self::ControlPanel => Registry(ICONS, "{5399E694-6CE5-4D6C-8FCE-1D8870FDCBA0}"),
            Self::Alignment => Registry(ADVANCED, "TaskbarAl"),
            Self::Search => Registry(SEARCH, "SearchboxTaskbarMode"),
            Self::Widgets => Registry(ADVANCED, "TaskbarDa"),
            Self::TaskView => Registry(ADVANCED, "ShowTaskViewButton"),
            Self::SystemTheme => Registry(COLORS, "SystemUsesLightTheme"),
            Self::AppsTheme => Registry(COLORS, "AppsUseLightTheme"),
            Self::Transparency => Registry(COLORS, "EnableTransparency"),
            Self::Animation => Target::Animation,
            Self::Acceleration => Target::Mouse,
            Self::Expand => Registry(ADVANCED, "NavPaneExpandToCurrentFolder"),
            Self::ShowAll => Registry(ADVANCED, "NavPaneShowAllFolders"),
            Self::Libraries => Registry(ADVANCED, "NavPaneShowLibraries"),
            Self::HideEmpty => Registry(ADVANCED, "HideDrivesWithNoMedia"),
            Self::DefaultView => Target::Template,
            Self::DownloadGroups => Registry(DOWNLOADS, "GroupView"),
            Self::FullPath => Registry(CABINET, "FullPath"),
            Self::Compact => Registry(ADVANCED, "UseCompactMode"),
            Self::StatusBar => Registry(ADVANCED, "ShowStatusBar"),
            Self::IconsOnly => Registry(ADVANCED, "IconsOnly"),
            Self::SendTo => Target::Extension("{7BA4C740-9E81-11CF-99D3-00AA004AE837}"),
            Self::GiveAccess => Target::Extension("{F81E9010-6EA4-11CE-A7FF-00AA003CA9F6}"),
            Self::Share => Target::Extension("{E2BF9676-5F8F-435C-97EB-11607A5BEDF7}"),
            Self::Previous => Target::Extension("{596AB062-B4D2-4215-9F74-E9109B0A8153}"),
            Self::StartTips => Registry(ADVANCED, "Start_IrisRecommendations"),
            Self::SettingsTips => Registry(CONTENT, "SubscribedContent-338393Enabled"),
            Self::ExplorerTips => Registry(ADVANCED, "ShowSyncProviderNotifications"),
            Self::CopilotNudges => Registry(ADVANCED, "ShowCopilotNudges"),
            Self::CopilotButton => Registry(ADVANCED, "ShowCopilotButton"),
            Self::Highlights => Registry(SEARCH_SETTINGS, "IsDynamicSearchBoxEnabled"),
            Self::StoreSuggestions => Registry(SEARCH_SETTINGS, "IsStoreSuggestionsEnabled"),
            Self::WindowsTips => Registry(CONTENT, "SubscribedContent-338389Enabled"),
            Self::Welcome => Registry(CONTENT, "SubscribedContent-310093Enabled"),
            Self::FinishSetup => Registry(ENGAGEMENT, "ScoobeSystemSettingEnabled"),
            Self::Promotions => Registry(SUGGESTED, "Enabled"),
        }
    }
}

fn policy(key: &str, name: &str, blocked: Option<u32>) -> Result<bool> {
    for hive in [User, Machine] {
        if let Some(value) = registry::read(hive, key, name)?
            && (blocked.is_none() || value.as_dword().is_none() || value.as_dword() == blocked)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn supports_taskbar(setting: Setting, build: u32, revision: u32) -> bool {
    // Four search modes arrived in the February 2023 Windows 11 update.
    if setting == Setting::Search {
        (build, revision) >= (22621, 1344)
    } else {
        build >= 22000
    }
}

fn access(setting: Setting) -> Result<Access> {
    use Setting::*;
    let managed = match setting.group() {
        Group::Desktop => {
            let Target::Registry(_, clsid) = setting.target() else {
                unreachable!()
            };
            if policy(POLICIES, "NoDesktop", Some(1))? || policy(DESKTOP, clsid, Some(1))? {
                return Ok(Access::Managed);
            }
            if registry::read(User, ADVANCED, "HideIcons")?.is_some_and(|v| v.as_dword() != Some(0))
            {
                return Ok(Access::IconsHidden);
            }
            false
        }
        Group::Taskbar => {
            let build = registry::read(Machine, VERSION, "CurrentBuildNumber")?
                .and_then(|v| v.to_text().parse().ok())
                .unwrap_or(0);
            let revision = registry::read(Machine, VERSION, "UBR")?
                .and_then(|v| v.as_dword())
                .unwrap_or(0);
            let client = registry::read(Machine, VERSION, "InstallationType")?
                .is_some_and(|v| v.to_text() == "Client");
            if !client || !supports_taskbar(setting, build, revision) {
                return Ok(Access::Unsupported);
            }
            policy(POLICIES, "NoSetTaskbar", Some(1))?
                || policy(EXPLORER, "NoSetTaskbar", Some(1))?
                || match setting {
                    Search => {
                        policy(SEARCH_POLICY, "ConfigureSearchOnTaskbarMode", None)?
                            || policy(SEARCH_POLICY, "DisableSearch", Some(1))?
                    }
                    Widgets => {
                        policy(DSH, "AllowNewsAndInterests", Some(0))?
                            || policy(DSH, "DisableWidgetsBoard", Some(1))?
                    }
                    TaskView => {
                        policy(EXPLORER, "HideTaskViewButton", Some(1))?
                            || policy(EXPLORER, "DisableTaskView", Some(1))?
                    }
                    _ => false,
                }
        }
        Group::Appearance => {
            policy(SYSTEM, "NoDispAppearancePage", Some(1))?
                || policy(EXPLORER, "NoChangingTheme", Some(1))?
                || policy(POLICIES, "NoThemesTab", Some(1))?
                || policy(PERSONALIZATION, "NoChangingColor", Some(1))?
                || policy(PERSONALIZATION, "NoChangingColorAndAppearance", Some(1))?
        }
        Group::Suggestions | Group::SearchContent | Group::Tips => {
            let build = registry::read(Machine, VERSION, "CurrentBuildNumber")?
                .and_then(|v| v.to_text().parse::<u32>().ok())
                .unwrap_or(0);
            let client = registry::read(Machine, VERSION, "InstallationType")?
                .is_some_and(|v| v.to_text() == "Client");
            let Target::Registry(key, name) = setting.target() else {
                unreachable!()
            };
            // Several controls are region- or package-dependent. Don't invent
            // them on an older install or after the package was uninstalled.
            let detected = matches!(
                setting,
                CopilotButton | CopilotNudges | StoreSuggestions | Promotions
            );
            if !client
                || build < 22000
                || (setting == StartTips && build < 22621)
                || (detected && registry::read(User, key, name)?.is_none())
            {
                return Ok(Access::Unsupported);
            }
            policy(CLOUD, "DisableWindowsConsumerFeatures", Some(1))?
                || policy(CLOUD, "DisableWindowsSpotlightFeatures", Some(1))?
                || match setting {
                    StartTips => {
                        policy(EXPLORER, "HideRecommendedSection", Some(1))?
                            || policy(EXPLORER, "HideRecommendedPersonalizedSites", Some(1))?
                    }
                    SettingsTips => policy(CLOUD, "DisableWindowsSpotlightOnSettings", Some(1))?,
                    ExplorerTips => policy(POLICIES, "NoFolderOptions", Some(1))?,
                    CopilotButton | CopilotNudges => {
                        policy(
                            r"Software\Policies\Microsoft\Windows\WindowsCopilot",
                            "TurnOffWindowsCopilot",
                            Some(1),
                        )? || policy(POLICIES, "NoSetTaskbar", Some(1))?
                    }
                    StoreSuggestions => policy(
                        r"Software\Policies\Microsoft\WindowsStore",
                        "RemoveWindowsStore",
                        Some(1),
                    )?,
                    Highlights => {
                        policy(SEARCH_POLICY, "EnableDynamicContentInWSB", None)?
                            || policy(SEARCH_POLICY, "DisableSearch", Some(1))?
                    }
                    WindowsTips => policy(CLOUD, "DisableSoftLanding", Some(1))?,
                    Welcome => policy(
                        CLOUD,
                        "DisableWindowsSpotlightWindowsWelcomeExperience",
                        Some(1),
                    )?,
                    FinishSetup => policy(CLOUD, "DisableConsumerAccountStateContent", Some(1))?,
                    Promotions => policy(CLOUD, "DisableWindowsSpotlightOnActionCenter", Some(1))?,
                    _ => false,
                }
        }
        Group::Navigation | Group::Views => {
            policy(POLICIES, "NoFolderOptions", Some(1))?
                || policy(EXPLORER, "NoFolderOptions", Some(1))?
                || (setting == IconsOnly && policy(POLICIES, "DisableThumbnails", None)?)
        }
        Group::Extensions => {
            let Target::Extension(clsid) = setting.target() else {
                unreachable!()
            };
            // A pre-existing block belongs to its author. Never remove it.
            let ours = registry::read(User, BACKUP, setting.id())?.is_some();
            if !ours && !registry::key_exists(Machine, &format!(r"Software\Classes\CLSID\{clsid}"))?
            {
                return Ok(Access::Unsupported);
            }
            registry::read(Machine, BLOCKED, clsid)?.is_some()
                || (!ours && registry::read(User, BLOCKED, clsid)?.is_some())
                || policy(POLICIES, "NoViewContextMenu", Some(1))?
                || policy(POLICIES, "EnforceShellExtensionSecurity", Some(1))?
        }
        Group::Mouse => false,
    };
    Ok(if managed {
        Access::Managed
    } else {
        Access::Ready
    })
}

// Only complete, recognized Mode / LogicalViewMode pairs round-trip.
// Never clear numbered ShellBags or overwrite a custom template.
const VIEWS: [(u32, u32); 5] = [(4, 1), (3, 4), (6, 2), (8, 5), (1, 3)];
fn read_template() -> Result<Option<u32>> {
    let mode = registry::read(User, GENERIC, "Mode")?;
    let logical = registry::read(User, GENERIC, "LogicalViewMode")?;
    Ok(match (mode, logical) {
        (None, None) => None,
        (Some(m), Some(l)) => Some(
            VIEWS
                .iter()
                .position(|&(a, b)| m.as_dword() == Some(a) && l.as_dword() == Some(b))
                .map_or(u32::MAX, |v| v as u32),
        ),
        _ => Some(u32::MAX),
    })
}
fn write_template(value: Option<u32>) -> Result<()> {
    let pair = |index: Option<u32>| {
        index
            .map(|i| {
                VIEWS
                    .get(i as usize)
                    .copied()
                    .context("unrecognized folder view")
            })
            .transpose()
    };
    let before = pair(read_template()?)?;
    let after = pair(value)?;
    let write = |name: &str, n: Option<u32>| match n {
        Some(x) => registry::write(User, GENERIC, name, &Value::dword(x)),
        None => registry::delete_value(User, GENERIC, name),
    };
    write("Mode", after.map(|v| v.0))?;
    let unchanged = || -> Result<bool> {
        Ok(
            registry::read(User, GENERIC, "LogicalViewMode")? == before.map(|v| Value::dword(v.1))
                && registry::read(User, GENERIC, "Mode")? == after.map(|v| Value::dword(v.0)),
        )
    };
    ensure!(unchanged()?, "folder view changed during write");
    if let Err(e) = write("LogicalViewMode", after.map(|v| v.1)) {
        if unchanged()? {
            write("Mode", before.map(|v| v.0))?;
        }
        return Err(e);
    }
    Ok(())
}

impl Store for Windows {
    fn backup(&self, setting: Setting) -> Result<Option<Backup>> {
        registry::read(User, BACKUP, setting.id())?
            .map(|v| Backup::parse(setting, &v))
            .transpose()
    }

    fn save(&mut self, setting: Setting, saved: Option<Backup>) -> Result<()> {
        match saved {
            Some(b) => registry::write(User, BACKUP, setting.id(), &b.value()),
            None => {
                registry::delete_value(User, BACKUP, setting.id())?;
                registry::delete_key_if_empty(User, BACKUP)
            }
        }
    }

    fn read(&self, setting: Setting) -> Result<(Access, Option<u32>)> {
        let permission = access(setting)?;
        let raw = match setting.target() {
            Target::Template => read_template()?,
            Target::Extension(clsid) => match registry::read(User, BLOCKED, clsid)? {
                None => None,
                Some(v) if v == Value::text("") => Some(0),
                _ => Some(u32::MAX),
            },
            Target::Mouse => Some(preferences::acceleration()?),
            Target::Animation => Some(preferences::animation()?),
            Target::Registry(key, name) => match registry::read(User, key, name)? {
                Some(value) => Some(value.as_dword().context("unexpected registry type")?),
                None => None,
            },
        };
        Ok((permission, raw))
    }

    fn write(&mut self, setting: Setting, value: Option<u32>) -> Result<()> {
        ensure!(access(setting)? == Access::Ready, "setting unavailable");
        match setting.target() {
            Target::Template => write_template(value),
            Target::Extension(clsid) => match value {
                Some(0) => registry::write(User, BLOCKED, clsid, &Value::text("")),
                None => registry::delete_value(User, BLOCKED, clsid),
                _ => anyhow::bail!("cannot unblock external extensions"),
            },
            Target::Mouse => {
                preferences::set_acceleration(value.context("missing mouse preference")?)
            }
            Target::Animation => {
                preferences::set_animation(value.context("missing animation preference")?)
            }
            Target::Registry(key, name) => match value {
                Some(n) => registry::write(User, key, name, &Value::dword(n)),
                None => registry::delete_value(User, key, name),
            },
        }
    }
}

/// One notification per affected area, including partial successes.
/// SystemParametersInfo sends its own change notification.
pub(super) fn notify(changed: &[Setting]) {
    if changed.iter().any(|s| Group::EXPLORER.contains(&s.group())) {
        shell::folders_changed();
    }
    if changed.iter().any(|s| s.group() == Group::Desktop) {
        shell::desktop_changed();
    }
    if changed.iter().any(|s| {
        matches!(
            s.group(),
            Group::Taskbar | Group::SearchContent | Group::Suggestions
        )
    }) {
        shell::taskbar_changed();
    }
    if changed.iter().any(|s| {
        matches!(
            s,
            Setting::AppsTheme | Setting::SystemTheme | Setting::Transparency
        )
    }) {
        shell::colors_changed();
    }
}

#[cfg(test)]
mod tests;
