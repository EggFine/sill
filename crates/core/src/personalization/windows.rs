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
        Group::Mouse => false,
    };
    Ok(if managed {
        Access::Managed
    } else {
        Access::Ready
    })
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
