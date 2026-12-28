//! The pages, as the sidebar lists them.

use gpui_kit::SharedString;
use gpui_kit::assets::IconName;

use crate::app_text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Folders,
    Advanced,
    Personalization,
    Quiet,
    Startup,
    Audio,
    Layouts,
    Studio,
    Files,
    Scenes,
    Quick,
    Automation,
    ContextMenu,
    OpenWarning,
    Profiles,
    Changes,
    Clipboard,
    Batch,
    Recovery,
    About,
}

impl Page {
    /// Every page, in the sidebar's order.
    pub const ALL: [Page; 21] = [
        Page::Home,
        Page::Quick,
        Page::Folders,
        Page::Advanced,
        Page::Personalization,
        Page::Quiet,
        Page::Startup,
        Page::Audio,
        Page::Layouts,
        Page::Studio,
        Page::Files,
        Page::Scenes,
        Page::Automation,
        Page::ContextMenu,
        Page::OpenWarning,
        Page::Profiles,
        Page::Changes,
        Page::Clipboard,
        Page::Batch,
        Page::Recovery,
        Page::About,
    ];

    /// Its id: in element ids, dictionary keys and `--page=`.
    pub fn id(self) -> &'static str {
        match self {
            Page::Studio => "studio",
            Page::Clipboard => "clipboard",
            Page::Batch => "batch",
            Page::Recovery => "recovery",
            Page::Home => "home",
            Page::Folders => "folders",
            Page::Advanced => "advanced",
            Page::Personalization => "personalization",
            Page::Profiles => "profiles",
            Page::Changes => "changes",
            Page::Quiet => "quiet",
            Page::Startup => "startup",
            Page::Audio => "audio",
            Page::Layouts => "layouts",
            Page::Files => "files",
            Page::Scenes => "scenes",
            Page::Quick => "quick",
            Page::Automation => "automation",
            Page::ContextMenu => "context_menu",
            Page::OpenWarning => "open_warning",
            Page::About => "about",
        }
    }

    pub fn from_id(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|page| page.id() == id)
    }

    pub fn icon(self) -> IconName {
        match self {
            Page::Studio => IconName::Monitor,
            Page::Clipboard => IconName::BookmarkCheck,
            Page::Batch => IconName::FolderOpen,
            Page::Recovery => IconName::Undo,
            Page::Home => IconName::House,
            Page::Folders => IconName::FolderOpen,
            Page::Advanced => IconName::PanelLeft,
            Page::Personalization => IconName::Palette,
            Page::Profiles => IconName::BookmarkCheck,
            Page::Changes => IconName::Undo,
            Page::Quiet => IconName::BellOff,
            Page::Startup => IconName::Rocket,
            Page::Audio => IconName::Volume2,
            Page::Layouts => IconName::Monitor,
            Page::Files => IconName::FileSearch,
            Page::Scenes => IconName::Layers,
            Page::Quick => IconName::Zap,
            Page::Automation => IconName::BellRing,
            Page::ContextMenu => IconName::SquareMenu,
            Page::OpenWarning => IconName::ShieldAlert,
            Page::About => IconName::Info,
        }
    }

    pub fn title(self) -> SharedString {
        app_text!(&format!("page.{}.title", self.id()))
    }

    pub fn summary(self) -> SharedString {
        app_text!(&format!("page.{}.summary", self.id()))
    }
}

#[cfg(test)]
mod tests {
    use super::Page;

    #[::core::prelude::v1::test]
    fn a_page_is_found_by_its_id() {
        for page in Page::ALL {
            assert_eq!(Page::from_id(page.id()), Some(page));
        }
        assert_eq!(Page::from_id("nowhere"), None);
    }
}
