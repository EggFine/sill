//! The window: the title bar, the sidebar of pages, and the page.

use gpui_kit::assets::IconName;
use gpui_kit::*;
use neo_look::{Look, Mode, SLOW, radius_xl};
use neo_ui::chrome::Titlebar;
use neo_ui::prelude::*;
use neo_ui::settings::{About, NavItem, Sidebar};
use neo_ui::{
    MotionDirection, MotionStage, RevealOrigin, SmoothScroll, ThemeReveal, reveal_should_run,
};

use crate::nav::Page;
use crate::pages::audio::{self, AudioPage};
use crate::pages::automation::{self, AutomationPage};
use crate::pages::batch::{self, BatchPage};
use crate::pages::changes::{self, ChangesPage};
use crate::pages::clipboard::{self, ClipboardPage};
use crate::pages::context_menu::{self, ContextMenuPage};
use crate::pages::control;
use crate::pages::files::{self, FilesPage};
use crate::pages::folders::{self, FoldersPage};
use crate::pages::home::{self, HomePage, Route};
use crate::pages::layouts::{self, LayoutsPage};
use crate::pages::open_warning::{self, OpenWarningPage};
use crate::pages::personalization::{self, PersonalizationPage};
use crate::pages::profiles::{self, ProfilesPage};
use crate::pages::quick::{self, QuickPage};
use crate::pages::recovery::{self, RecoveryPage};
use crate::pages::scenes::{self, ScenesPage};
use crate::pages::startup::{self, StartupPage};
use crate::pages::studio::{self, StudioPage};
use crate::pages::updates::{self, Updates};
use crate::{APP_NAME, app_icon, app_text};
use sill_core::personalization::Group;

const SIDEBAR_WIDTH: Rems = Rems(13.);
/// How wide a page's column grows at most.
const PAGE_WIDTH: Rems = Rems(48.);

/// What the pages ask of Windows.
#[derive(Clone, Copy)]
pub struct Tools {
    pub recovery: recovery::Tool,
    pub batch: batch::Tool,
    pub clipboard: clipboard::Tool,
    pub control: control::Tool,
    pub studio: studio::Tool,
    pub automation: automation::Tool,
    pub quick: quick::Tool,
    pub scenes: scenes::Tool,
    pub updates: updates::Tool,
    pub files: files::Tool,
    pub layouts: layouts::Tool,
    pub audio: audio::Tool,
    pub home: home::Tool,
    pub profiles: profiles::Tool,
    pub startup: startup::Tool,
    pub folders: folders::Tool,
    pub personalization: personalization::Tool,
    pub changes: changes::Tool,
    pub context_menu: context_menu::Tool,
    pub open_warning: open_warning::Tool,
}

impl Tools {
    pub const WINDOWS: Tools = Tools {
        recovery: recovery::Tool::WINDOWS,
        batch: batch::Tool::WINDOWS,
        clipboard: clipboard::Tool::WINDOWS,
        control: control::Tool::WINDOWS,
        studio: studio::Tool::WINDOWS,
        automation: automation::Tool::WINDOWS,
        quick: quick::Tool::WINDOWS,
        scenes: scenes::Tool::WINDOWS,
        updates: updates::Tool::WINDOWS,
        files: files::Tool::WINDOWS,
        layouts: layouts::Tool::WINDOWS,
        audio: audio::Tool::WINDOWS,
        home: home::Tool::WINDOWS,
        profiles: profiles::Tool::WINDOWS,
        startup: startup::Tool::WINDOWS,
        folders: folders::Tool::WINDOWS,
        personalization: personalization::Tool::WINDOWS,
        changes: changes::Tool::WINDOWS,
        context_menu: context_menu::Tool::WINDOWS,
        open_warning: open_warning::Tool::WINDOWS,
    };
}

pub struct Shell {
    recovery: Entity<RecoveryPage>,
    batch: Entity<BatchPage>,
    clipboard: Entity<ClipboardPage>,
    tools: Tools,
    center: control::Host,
    studio: Entity<StudioPage>,
    automation: Entity<AutomationPage>,
    quick: Entity<QuickPage>,
    scenes: Entity<ScenesPage>,
    updates: Entity<Updates>,
    files: Entity<FilesPage>,
    layouts: Entity<LayoutsPage>,
    audio: Entity<AudioPage>,
    home: Entity<HomePage>,
    page: Page,
    profiles: Entity<ProfilesPage>,
    startup: Entity<StartupPage>,
    folders: Entity<FoldersPage>,
    personalization: Entity<PersonalizationPage>,
    quiet: Entity<PersonalizationPage>,
    advanced: Entity<PersonalizationPage>,
    changes: Entity<ChangesPage>,
    context_menu: Entity<ContextMenuPage>,
    open_warning: Entity<OpenWarningPage>,
    nav_scroll: SmoothScroll,
    page_scroll: SmoothScroll,
    reveal: ThemeReveal,
    focus: FocusHandle,
}

// At the minimum window height each half fits in the sidebar. Only
// reposition it on direct launches, search and shortcuts. A sidebar click
// must leave the user's scroll position alone.
fn reveal_nav(page: Page, scroll: &SmoothScroll) {
    if Page::ALL[Page::ALL.len() / 2..].contains(&page) {
        scroll.scroll_to_bottom();
    } else {
        scroll.scroll_to_top();
    }
}

impl Shell {
    pub fn new(
        page: Page,
        group: Group,
        tools: Tools,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let updates = cx.new(|cx| Updates::new(tools.updates, window, cx));
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        let home = cx.new(|cx| HomePage::new(tools.home, window, cx));
        cx.subscribe_in(&home, window, |this, _, route: &Route, w, cx| {
            this.navigate(route, w, cx)
        })
        .detach();
        if page == Page::Home {
            home.update(cx, |v, cx| v.read(window, cx));
        }
        let choose = |groups: &[Group]| {
            if groups.contains(&group) {
                group
            } else {
                groups[0]
            }
        };
        let advanced =
            cx.new(|_| PersonalizationPage::new(choose(&Group::EXPLORER), tools.personalization));
        cx.observe(&advanced, |_, _, cx| cx.notify()).detach();
        let personalization =
            cx.new(|_| PersonalizationPage::new(choose(&Group::ALL), tools.personalization));
        cx.observe(&personalization, |_, _, cx| cx.notify())
            .detach();
        let quiet =
            cx.new(|_| PersonalizationPage::new(choose(&Group::QUIET), tools.personalization));
        cx.observe(&quiet, |_, _, cx| cx.notify()).detach();
        let studio = cx.new(|_| StudioPage::new(tools.studio));
        if page == Page::Studio {
            studio.update(cx, |v, cx| v.read(window, cx));
        }
        let clipboard = cx.new(|_| ClipboardPage::new(tools.clipboard));
        cx.observe(&clipboard, |_, _, cx| cx.notify()).detach();
        if page == Page::Clipboard {
            clipboard.update(cx, |v, cx| v.read(window, cx));
        }
        let batch = cx.new(|_| BatchPage::new(tools.batch));
        if page == Page::Batch {
            batch.update(cx, |v, cx| v.read(window, cx));
        }
        let recovery = cx.new(|_| RecoveryPage::new(tools.recovery));
        cx.subscribe_in(&recovery, window, |this, _, event: &recovery::Go, w, cx| {
            if event.0 == Page::Quick {
                this.panel(w, cx);
            } else {
                this.open(event.0, w, cx);
            }
        })
        .detach();
        if page == Page::Recovery {
            recovery.update(cx, |v, cx| v.read(window, cx));
        }
        let audio = cx.new(|_| AudioPage::new(tools.audio));
        if page == Page::Audio {
            audio.update(cx, |v, cx| v.read(window, cx));
        }
        let layouts = cx.new(|_| LayoutsPage::new(tools.layouts));
        if page == Page::Layouts {
            layouts.update(cx, |v, cx| v.read(window, cx));
        }
        let files = cx.new(|_| FilesPage::new(tools.files));
        if page == Page::Files {
            files.update(cx, |v, cx| v.read(window, cx));
        }
        let scenes = cx.new(|_| ScenesPage::new(tools.scenes));
        if page == Page::Scenes {
            scenes.update(cx, |v, cx| v.read(window, cx));
        }
        let quick = cx.new(|_| QuickPage::new(tools.quick));
        quick.update(cx, |v, cx| v.init(page == Page::Quick, window, cx));
        cx.subscribe_in(&quick, window, |this, _, event: &quick::Open, w, cx| {
            if event.0 == Page::Quick {
                this.panel(w, cx);
            } else if event.0 == Page::Home {
                this.search(w, cx);
            } else {
                this.open(event.0, w, cx);
                this.page_scroll = SmoothScroll::new();
                cx.notify();
            }
        })
        .detach();
        let automation = cx.new(|_| AutomationPage::new(tools.automation));
        automation.update(cx, |v, cx| v.init(page == Page::Automation, window, cx));
        cx.observe(&automation, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(
            &automation,
            window,
            |this, _, event: &automation::Notice, w, cx| match event {
                automation::Notice::Review(name) => {
                    this.open(Page::Scenes, w, cx);
                    this.page_scroll = SmoothScroll::new();
                    this.scenes
                        .update(cx, |v, cx| v.review_scene(name.clone(), w, cx));
                }
                automation::Notice::Dock(msg) => this.quick.read(cx).notify(msg),
                automation::Notice::Layouts(rescue) => {
                    this.open(if *rescue { Page::Layouts } else { Page::Studio }, w, cx)
                }
                automation::Notice::Suggested(name) => this.quick.read(cx).notify_scene(name),
                automation::Notice::Scenes => this.open(Page::Scenes, w, cx),
            },
        )
        .detach();
        let startup = cx.new(|_| StartupPage::new(tools.startup));
        if page == Page::Startup {
            startup.update(cx, |v, cx| v.read(window, cx));
        }
        let profiles = cx.new(|cx| ProfilesPage::new(tools.profiles, window, cx));
        cx.observe(&profiles, |_, _, cx| cx.notify()).detach();
        if page == Page::Profiles {
            profiles.update(cx, |v, cx| v.read(window, cx));
        }
        let changes = cx.new(|_| ChangesPage::new(tools.changes));
        if page == Page::Changes {
            changes.update(cx, |view, cx| view.read(window, cx));
        }
        let nav_scroll = SmoothScroll::new();
        reveal_nav(page, &nav_scroll);
        // A focus change should never start six unrelated registry scans.
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh_settings(window, cx);
            }
        })
        .detach();
        cx.on_release(|this, cx| {
            if let Some(handle) = this.center.handle {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
            }
        })
        .detach();
        let view = Self {
            page,
            recovery,
            batch,
            clipboard,
            tools,
            center: Default::default(),
            studio,
            updates,
            home,
            personalization,
            quiet,
            advanced,
            profiles,
            audio,
            layouts,
            files,
            scenes,
            quick,
            automation,
            startup,
            folders: cx.new(|_| FoldersPage::new(tools.folders)),
            changes,
            context_menu: cx.new(|_| ContextMenuPage::new(tools.context_menu)),
            open_warning: cx.new(|_| OpenWarningPage::new(tools.open_warning)),
            nav_scroll,
            page_scroll: SmoothScroll::new(),
            reveal: ThemeReveal::new(),
            focus,
        };
        if page != Page::Changes {
            view.refresh_settings(window, cx);
        }
        view
    }

    fn refresh_settings(&self, w: &mut Window, cx: &mut Context<Self>) {
        match self.page {
            Page::Changes => self.changes.update(cx, |v, cx| v.read(w, cx)),
            Page::Folders => self.folders.update(cx, |v, cx| v.read(w, cx)),
            Page::OpenWarning => self.open_warning.update(cx, |v, cx| v.read(w, cx)),
            Page::ContextMenu => self.context_menu.update(cx, |v, cx| v.read(w, cx)),
            Page::Quiet => self.quiet.update(cx, |v, cx| v.read(w, cx)),
            Page::Personalization => self.personalization.update(cx, |v, cx| v.read(w, cx)),
            Page::Advanced => self.advanced.update(cx, |v, cx| v.read(w, cx)),
            _ => {}
        }
    }

    pub fn open_file(
        &self,
        path: std::path::PathBuf,
        hash: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.files
            .update(cx, |v, cx| v.open_path(path, hash, w, cx));
    }
    fn panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.center.opening {
            return;
        }
        if let Some(h) = self.center.handle
            && h.update(cx, |_, w, _| (self.tools.quick.show)(w)).is_ok()
        {
            return;
        }
        self.center.opening = true;
        let opening = control::Center::open(self.tools, self.center.lease.clone(), cx);
        cx.spawn_in(w, async move |view, cx| {
            let result = opening.await;
            let _ = view.update_in(cx, |this, w, cx| {
                this.center.opening = false;
                if let Ok((handle, center)) = result {
                    this.center.handle = Some(handle);
                    cx.subscribe_in(&center, w, |this, _, go: &control::Go, w, cx| {
                        if let Some(h) = this.center.handle.take() {
                            let _ = h.update(cx, |_, panel, _| panel.remove_window());
                        }
                        (this.tools.quick.show)(w);
                        if go.0 == Page::Home {
                            this.search(w, cx)
                        } else {
                            this.open(go.0, w, cx)
                        }
                        if let Some(name) = &go.1 {
                            this.scenes
                                .update(cx, |v, cx| v.review_scene(name.clone(), w, cx));
                        }
                    })
                    .detach();
                } else {
                    (this.tools.quick.show)(w);
                    this.open(Page::Quick, w, cx);
                    this.quick.update(cx, |v, cx| v.failed(cx));
                }
            });
        })
        .detach();
    }
    fn navigate(&mut self, route: &Route, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w, cx);
        if let Some(name) = &route.profile {
            self.profiles
                .update(cx, |v, cx| v.compare(name.clone(), w, cx));
        }
        self.open(route.page, w, cx);
        if let Some(group) = route.group {
            let page = match route.page {
                Page::Quiet => &self.quiet,
                Page::Advanced => &self.advanced,
                _ => &self.personalization,
            };
            page.update(cx, |view, cx| view.open_group(group, w, cx));
        }
    }
    fn search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open(Page::Home, w, cx);
        self.page_scroll = SmoothScroll::new();
        self.home.update(cx, |v, cx| v.focus_search(w, cx));
        cx.notify();
    }
    fn open(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        reveal_nav(page, &self.nav_scroll);
        self.select(page, window, cx);
        cx.notify();
    }
    fn select(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if page != self.page {
            // A change or restore on another page may have invalidated
            // this page's snapshot without the window losing focus.
            match page {
                Page::Studio => self.studio.update(cx, |v, cx| v.read(window, cx)),
                Page::Clipboard => self.clipboard.update(cx, |v, cx| v.read(window, cx)),
                Page::Batch => self.batch.update(cx, |v, cx| v.read(window, cx)),
                Page::Recovery => self.recovery.update(cx, |v, cx| v.read(window, cx)),
                Page::Home => self.home.update(cx, |v, cx| v.read(window, cx)),
                Page::Advanced => self.advanced.update(cx, |v, cx| v.read(window, cx)),
                Page::Quiet => self.quiet.update(cx, |v, cx| v.read(window, cx)),
                Page::Personalization => self
                    .personalization
                    .update(cx, |view, cx| view.read(window, cx)),
                Page::Audio => self.audio.update(cx, |v, cx| v.read(window, cx)),
                Page::Layouts => self.layouts.update(cx, |v, cx| v.read(window, cx)),
                Page::Files => self.files.update(cx, |v, cx| v.read(window, cx)),
                Page::Scenes => self.scenes.update(cx, |v, cx| v.read(window, cx)),
                Page::Quick => self.quick.update(cx, |v, cx| v.read(window, cx)),
                Page::Automation => self.automation.update(cx, |v, cx| v.read(window, cx)),
                Page::Startup => self.startup.update(cx, |v, cx| v.read(window, cx)),
                Page::Profiles => self.profiles.update(cx, |view, cx| view.read(window, cx)),
                Page::Changes => self.changes.update(cx, |view, cx| view.read(window, cx)),
                Page::Folders => self.folders.update(cx, |view, cx| view.read(window, cx)),
                Page::ContextMenu => self
                    .context_menu
                    .update(cx, |view, cx| view.read(window, cx)),
                Page::OpenWarning => self
                    .open_warning
                    .update(cx, |view, cx| view.read(window, cx)),
                Page::About => {}
            }
            self.page = page;
            self.page_scroll = SmoothScroll::new();
            cx.notify();
        }
    }

    /// Puts on `look`, opening it over the old one in a circle from `origin`.
    fn change_look(
        &mut self,
        look: Look,
        origin: RevealOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was = neo_look::chosen(cx);
        if look == was {
            return;
        }
        // The window as it looks now, taken before the change.
        let old_background = cx.theme().sidebar;
        let still = reveal_should_run(&was, &look, origin, neo_look::motion(cx))
            .then(|| neo_desktop::still::of_window(window, false, old_background))
            .flatten();
        neo_look::choose(look, cx);
        self.reveal.clear(window);
        if let Some(still) = still {
            self.reveal.begin(still, old_background, origin, window);
        }
        cx.notify();
    }

    fn flip_mode(&mut self, origin: RevealOrigin, window: &mut Window, cx: &mut Context<Self>) {
        let look = neo_look::chosen(cx);
        let mode = if look.mode().is_dark() {
            Mode::Light
        } else {
            Mode::Dark
        };
        self.change_look(look.with_mode(mode), origin, window, cx);
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> Titlebar {
        let shell = cx.weak_entity();
        Titlebar::new(APP_NAME, img(app_icon()).size(rems(1.5)).flex_shrink_0())
            .navigation(false)
            .center(
                Button::new("open-search")
                    .ghost()
                    .small()
                    .icon(IconName::Search)
                    .label(app_text!("home.shortcut"))
                    .on_click(cx.listener(|this, _, w, cx| this.search(w, cx))),
            )
            .when(
                self.updates.read(cx).available() && self.page != Page::About,
                |title| {
                    title.push_right(
                        Button::new("show-update")
                            .small()
                            .ghost()
                            .label(app_text!("updates.badge"))
                            .on_click(cx.listener(|this, _, w, cx| this.open(Page::About, w, cx))),
                    )
                },
            )
            .when(
                self.automation.read(cx).has_alert() && self.page != Page::Automation,
                |title| {
                    title.push_right(
                        Button::new("view-suggestion")
                            .small()
                            .outline()
                            .icon(IconName::BellRing)
                            .tooltip(app_text!("automation.view"))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.open(Page::Automation, w, cx)),
                            ),
                    )
                },
            )
            .when(
                self.clipboard.read(cx).active() && self.page != Page::Clipboard,
                |bar| {
                    bar.push_right(
                        Button::new("clip-badge")
                            .small()
                            .outline()
                            .label(app_text!("clip.badge"))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.open(Page::Clipboard, w, cx)),
                            ),
                    )
                },
            )
            .when(self.page != Page::Recovery, |bar| {
                bar.push_right(
                    Button::new("restore-center")
                        .small()
                        .ghost()
                        .icon(IconName::Undo)
                        .tooltip(app_text!("desk.here"))
                        .on_click(cx.listener(|this, _, w, cx| this.open(Page::Recovery, w, cx))),
                )
            })
            .push_right(
                Button::new("quick-open")
                    .ghost()
                    .small()
                    .icon(IconName::Zap)
                    .tooltip(app_text!("quick.launch"))
                    .on_click(cx.listener(|this, _, w, cx| this.open(Page::Quick, w, cx))),
            )
            .push_right(
                Button::new("switch-language")
                    .ghost()
                    .small()
                    .icon(IconName::Languages)
                    .tooltip(app_text!("titlebar.switch_language"))
                    .on_click(|_, _, cx| {
                        neo_i18n::set_locale(if neo_i18n::is_zh() { "en" } else { "zh-CN" });
                        cx.refresh_windows();
                    }),
            )
            .on_toggle_dark(move |origin: &RevealOrigin, window, cx| {
                // The window may be closing.
                let _ = shell.update(cx, |this, cx| this.flip_mode(*origin, window, cx));
            })
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Sidebar {
        let shell = cx.weak_entity();
        let items = Page::ALL
            .into_iter()
            .map(|page| {
                NavItem::new(page.id(), page.icon(), page.title())
                    .active(page == self.page)
                    .dirty(
                        page == Page::Personalization && self.personalization.read(cx).pending()
                            || page == Page::Advanced && self.advanced.read(cx).pending()
                            || page == Page::Quiet && self.quiet.read(cx).pending(),
                    )
            })
            .collect();
        Sidebar::new(&self.nav_scroll)
            .width(SIDEBAR_WIDTH)
            .items(items)
            .on_select(move |id: &SharedString, window, cx| {
                if let Some(page) = Page::from_id(id) {
                    let _ = shell.update(cx, |this, cx| this.select(page, window, cx));
                }
            })
    }

    fn render_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = self.page;
        let actions = if page == Page::Personalization {
            self.personalization.update(cx, |view, cx| view.actions(cx))
        } else if page == Page::Advanced {
            self.advanced.update(cx, |v, cx| v.actions(cx))
        } else if page == Page::Quiet {
            self.quiet.update(cx, |v, cx| v.actions(cx))
        } else if page == Page::Profiles {
            self.profiles.update(cx, |view, cx| view.actions(cx))
        } else {
            None
        };
        let theme = cx.theme();
        let header = v_flex()
            .gap_1()
            .child(div().text_2xl().font_semibold().child(page.title()))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(page.summary()),
            );
        let body = match page {
            Page::Studio => self.studio.clone().into_any_element(),
            Page::Clipboard => self.clipboard.clone().into_any_element(),
            Page::Batch => self.batch.clone().into_any_element(),
            Page::Recovery => self.recovery.clone().into_any_element(),
            Page::Home => self.home.clone().into_any_element(),
            Page::Advanced => self.advanced.clone().into_any_element(),
            Page::Quiet => self.quiet.clone().into_any_element(),
            Page::Personalization => self.personalization.clone().into_any_element(),
            Page::Folders => self.folders.clone().into_any_element(),
            Page::Audio => self.audio.clone().into_any_element(),
            Page::Layouts => self.layouts.clone().into_any_element(),
            Page::Files => self.files.clone().into_any_element(),
            Page::Scenes => self.scenes.clone().into_any_element(),
            Page::Quick => self.quick.clone().into_any_element(),
            Page::Automation => self.automation.clone().into_any_element(),
            Page::Startup => self.startup.clone().into_any_element(),
            Page::Profiles => self.profiles.clone().into_any_element(),
            Page::Changes => self.changes.clone().into_any_element(),
            Page::ContextMenu => self.context_menu.clone().into_any_element(),
            Page::OpenWarning => self.open_warning.clone().into_any_element(),
            Page::About => About::new(app_icon(), APP_NAME, env!("CARGO_PKG_VERSION"))
                .updates_slot(self.updates.clone())
                .legal(vec!["Copyright © 2026 EggFine".into()], vec![], vec![])
                .into_any_element(),
        };
        let order = Page::ALL.iter().position(|each| *each == page).unwrap_or(0) as isize;
        v_flex()
            .id("page")
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme.background)
            .rounded_tl(radius_xl(cx))
            .border_t_1()
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .id("page-scroll")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .smooth_y_scrollbar_with(&self.page_scroll)
                    .child(
                        MotionStage::new("page-stage", page.id())
                            .direction(MotionDirection::Vertical)
                            .duration(SLOW)
                            .order(order)
                            .w_full()
                            .child(
                                h_flex().w_full().justify_center().child(
                                    v_flex()
                                        .w_full()
                                        .max_w(PAGE_WIDTH)
                                        .px_8()
                                        .pt_7()
                                        .pb_6()
                                        .gap_6()
                                        .child(header)
                                        .child(body),
                                ),
                            ),
                    ),
            )
            .children(actions.map(|actions| {
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(theme.border)
                    .justify_center()
                    .child(actions.w_full().max_w(PAGE_WIDTH).px_8().py_3())
            }))
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reveal.finish_if_done(false, window);
        let title_bar = self.render_title_bar(cx);
        let sidebar = self.render_sidebar(cx);
        let page = self.render_page(cx);
        let theme = cx.theme();
        let base = self.reveal.old_background().unwrap_or(theme.sidebar);
        let body = v_flex()
            .size_full()
            .bg(theme.sidebar)
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .child(title_bar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .child(sidebar)
                    .child(page),
            );
        div()
            .id("sill")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.modifiers.control
                    && !e.keystroke.modifiers.alt
                    && !e.keystroke.modifiers.shift
                    && e.keystroke.key.eq_ignore_ascii_case("k")
                {
                    this.search(w, cx);
                    cx.stop_propagation();
                }
            }))
            .relative()
            .size_full()
            .bg(base)
            .child(self.reveal.render(body, window))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use anyhow::{Result, bail};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyWindowHandle, App, AppContext as _, Bounds, Entity, TestAppContext, Window,
        WindowBounds, WindowOptions, px, size,
    };
    use neo_look::{Look, Motion};
    use sill_core::Outcome;
    use sill_core::context_menu::{Presenter, Status, Style};
    use sill_core::explorer::{Restarted, Running};

    use super::{Shell, Tools};
    use crate::nav::Page;
    use crate::pages::{changes, context_menu, folders, open_warning, personalization};
    use sill_core::changes::{Change, Id, State};
    use sill_core::folders::Setting;
    use sill_core::personalization::{
        Access, Applied, Group, Setting as Personal, Status as Preference,
    };

    /// A Windows of the tests' own: nothing here reaches the real one.
    struct Fake {
        folder_reads: usize,
        device_reads: usize,
        update_checks: usize,
        binds: usize,
        fail_bind: bool,
        auto: bool,
        copied: String,
        layout_saved: bool,
        volume: u8,
        startup: bool,
        style: Style,
        desktop: u32,
        declines: bool,
        breaks: bool,
        asks: bool,
        pending: bool,
        edits: Vec<Setting>,
        preferences: Vec<(Personal, State)>,
    }

    thread_local! {
        // Background work runs on the test's own thread.
        static FAKE: RefCell<Fake> = const {
            RefCell::new(Fake { folder_reads:0,device_reads:0,binds:0,fail_bind:false,auto:false,update_checks:0,copied:String::new(),layout_saved:false,volume:50,startup:false, style: Style::Modern, desktop: 1, declines: false, breaks: false, asks: true, pending: false, edits: Vec::new(), preferences: Vec::new() })
        };
    }

    fn fake<T>(with: impl FnOnce(&mut Fake) -> T) -> T {
        FAKE.with_borrow_mut(with)
    }

    fn initial(s: Personal) -> State {
        match s {
            Personal::DefaultView => State::Details,
            Personal::SendTo | Personal::GiveAccess | Personal::Share | Personal::Previous => {
                State::On
            }
            Personal::Alignment => State::Center,
            Personal::Search => State::Icon,
            Personal::SystemTheme | Personal::AppsTheme => State::Light,
            Personal::StartTips
            | Personal::WindowsTips
            | Personal::Highlights
            | Personal::CopilotButton
            | Personal::RecycleBin
            | Personal::TaskView
            | Personal::Transparency
            | Personal::Animation
            | Personal::Acceleration => State::On,
            _ => State::Off,
        }
    }

    const TOOLS: Tools = Tools {
        recovery: crate::pages::recovery::Tool::TEST,
        batch: crate::pages::batch::Tool::TEST,
        clipboard: crate::pages::clipboard::Tool::TEST,
        control: crate::pages::control::Tool::TEST,
        studio: crate::pages::studio::Tool::TEST,
        automation: crate::pages::automation::Tool {
            enabled: || Ok(false),
            read: || {
                fake(|f| f.device_reads += 1);
                Ok(Default::default())
            },
            save: |_, _| panic!("browsing must not enable suggestions"),
        },
        quick: crate::pages::quick::Tool {
            read: || Ok(Default::default()),
            save: |_| Ok(()),
            register: |_, _| {
                let fail = fake(|f| {
                    f.binds += 1;
                    std::mem::take(&mut f.fail_bind)
                });
                if fail {
                    bail!("in use");
                }
                Ok(None)
            },
            tray: |_, _| panic!("no live tray"),
            show: |_| {},
            hide: |_| false,
        },
        scenes: crate::pages::scenes::Tool {
            read: || {
                let mut p = sill_core::scenes::Panel::default();
                p.saved.push(sill_core::scenes::Scene {
                    name: "Office".into(),
                    windows: vec![],
                    output: None,
                    level: None,
                    themes: [Some(true), Some(true)],
                });
                Ok(p)
            },
            apply: |_, _| panic!("unavailable steps cannot be applied"),
        },
        updates: crate::pages::updates::Tool {
            enabled: || Ok(false),
            set: |on| {
                fake(|f| f.auto = on);
                Ok(())
            },
            check: || {
                fake(|f| f.update_checks += 1);
                Ok(sill_core::updates::Status::Current)
            },
            download: |_| panic!("no release"),
            reveal: |_, _| {},
            releases: |_| {},
        },
        files: crate::pages::files::Tool {
            inspect: |p| {
                Ok(sill_core::files::Info {
                    folder: None,
                    source: p.to_owned(),
                    normal: r"C:\demo".into(),
                    extended: r"\\?\C:\demo".into(),
                    units: 7,
                    bytes: 10,
                    locks: sill_core::files::Locks::Report(vec![]),
                })
            },
            hash: |_| Ok("a".repeat(64)),
            compare: |_, _| Ok(false),
            copy: |value, _| fake(|f| f.copied = value),
        },
        layouts: crate::pages::layouts::Tool {
            read: || {
                use sill_core::layouts::*;
                let screen = Screen {
                    id: "DISPLAY1".into(),
                    primary: true,
                    work: Rect {
                        x: 0,
                        y: 0,
                        w: 1920,
                        h: 1040,
                    },
                };
                let mut p = Panel::default();
                p.desktop.screens.push(screen.clone());
                p.desktop.windows.push(Window {
                    title: "editor.exe".into(),
                    identity: Identity {
                        hwnd: 1,
                        pid: 2,
                        start: 3,
                        key: [1; 32],
                    },
                    screen,
                    frame: Rect {
                        x: 12,
                        y: 14,
                        w: 900,
                        h: 500,
                    },
                });
                Ok(p)
            },
            apply: |_, action, _| {
                assert_eq!(action, sill_core::layouts::Action::Save(0));
                fake(|f| f.layout_saved = true);
                Ok(())
            },
            settings: |_| {},
        },
        audio: crate::pages::audio::Tool {
            read: || {
                use sill_core::audio::*;
                let mut p = Panel::default();
                p.state.outputs.push(Output {
                    id: "A".into(),
                    name: "Headphones".into(),
                });
                p.state.defaults = Some(Defaults {
                    media: "A".into(),
                    console: "A".into(),
                });
                p.state.channels.push(Channel {
                    key: "sample".into(),
                    name: "Music".into(),
                    level: fake(|f| f.volume) as f32 / 100.0,
                });
                Ok(p)
            },
            apply: |_, action| {
                if let sill_core::audio::Action::Level(0, n) = action {
                    fake(|f| f.volume = n);
                    Ok(())
                } else {
                    bail!("bad action")
                }
            },
            settings: |_| {},
        },
        home: crate::pages::home::Tool {
            scan: || sill_core::home::Dashboard {
                build: "Windows 11 · 26100".into(),
                ..Default::default()
            },
            save: |_| Ok(()),
        },
        startup: crate::pages::startup::Tool {
            read: || {
                use sill_core::startup::*;
                let saved = fake(|f| f.startup);
                Inventory {
                    items: vec![Item {
                        id: "demo".into(),
                        revision: "1".into(),
                        name: "OneDrive".into(),
                        company: Some("Microsoft Corporation".into()),
                        description: Some("Microsoft OneDrive".into()),
                        source: Source::Run,
                        enabled: Some(!saved),
                        missing: false,
                        access: Access::Ready,
                        saved,
                        path: Some(r"C:\Program Files\Microsoft OneDrive\OneDrive.exe".into()),
                    }],
                    errors: Vec::new(),
                }
            },
            change: |_, action| {
                fake(|f| f.startup = action == sill_core::startup::Action::Disable);
                Ok(())
            },
            settings: |_| {},
        },
        profiles: crate::pages::profiles::Tool {
            list: || Ok(vec!["Desk".to_string()]),
            load: |name| {
                sill_core::profiles::Profile::new(
                    name.to_string(),
                    [Setting::Extensions, Setting::Hidden]
                        .into_iter()
                        .map(|s| sill_core::profiles::Choice {
                            id: Id::Folder(s),
                            value: State::On,
                        })
                        .collect(),
                )
            },
            save: |_| Ok(()),
            remove: |_| Ok(()),
            import: |_| bail!("broken"),
            export: |_, _| Ok(()),
            scan: |profile| {
                [Setting::Extensions, Setting::Hidden]
                    .into_iter()
                    .map(|s| sill_core::profiles::Row {
                        id: Id::Folder(s),
                        status: Ok(Preference {
                            value: if fake(|f| f.edits.contains(&s)) {
                                State::On
                            } else {
                                State::Off
                            },
                            access: Access::Ready,
                        }),
                        target: profile.map(|_| State::On),
                    })
                    .collect()
            },
            apply: |rows| {
                rows.iter()
                    .map(|r| {
                        if let Id::Folder(s) = r.id {
                            fake(|f| f.edits.push(s));
                        }
                        (r.id, Applied::Done)
                    })
                    .collect()
            },
        },
        personalization: personalization::Tool {
            extra: |_| Ok(sill_core::special::Status::Available),
            set_extra: |_, _| Ok(Outcome::Declined),
            read: |s| {
                let value = fake(|f| {
                    f.preferences
                        .iter()
                        .find(|(setting, _)| *setting == s)
                        .map(|(_, v)| *v)
                });
                Ok(Preference {
                    value: value.unwrap_or_else(|| initial(s)),
                    access: if fake(|f| f.breaks) && s == Personal::Computer {
                        Access::Managed
                    } else {
                        Access::Ready
                    },
                })
            },
            apply: |edits| {
                fake(|f| {
                    edits
                        .iter()
                        .map(|e| {
                            f.preferences.retain(|(s, _)| *s != e.setting);
                            f.preferences.push((e.setting, e.after));
                            (e.setting, Applied::Done)
                        })
                        .collect()
                })
            },
        },
        folders: folders::Tool {
            read: |s| {
                Ok(Some(fake(|f| {
                    f.folder_reads += 1;
                    f.edits.contains(&s)
                })))
            },
            set: |s, on| {
                fake(|f| {
                    f.edits.retain(|item| *item != s);
                    if on {
                        f.edits.push(s);
                    }
                });
                Ok(())
            },
        },
        changes: changes::Tool {
            read: || {
                fake(|f| changes::Status {
                    errors: Vec::new(),
                    items: f
                        .edits
                        .iter()
                        .map(|s| Change {
                            id: Id::Folder(*s),
                            before: State::Off,
                            current: State::On,
                            conflict: false,
                        })
                        .chain(f.preferences.iter().map(|&(s, current)| Change {
                            id: Id::Personal(s),
                            before: initial(s),
                            current,
                            conflict: false,
                        }))
                        .collect(),
                    restart_pending: f.pending,
                })
            },
            restore: |items| {
                fake(|f| {
                    f.edits
                        .retain(|s| !items.iter().any(|i| i.id == Id::Folder(*s)));
                    f.preferences
                        .retain(|(s, _)| !items.iter().any(|i| i.id == Id::Personal(*s)))
                });
                items
                    .iter()
                    .map(|item| (item.id, sill_core::changes::ResultKind::Restored))
                    .collect()
            },
        },
        context_menu: CONTEXT_MENU,
        open_warning: open_warning::Tool {
            status: || {
                Ok(sill_core::open_warning::Status {
                    asks: fake(|fake| fake.asks),
                    partial: false,
                    managed: false,
                })
            },
            set: |asks| {
                fake(|fake| {
                    if !fake.declines {
                        fake.asks = asks;
                        return Ok(Outcome::Set);
                    }
                    Ok(Outcome::Declined)
                })
            },
        },
    };

    const CONTEXT_MENU: context_menu::Tool = context_menu::Tool {
        status: || {
            Ok(Status {
                style: fake(|fake| fake.style),
                presenter: Some(Presenter::V2),
                explorer_elevated: false,
                affects_machine: false,
                restart_pending: fake(|f| f.pending),
            })
        },
        set: |style| -> Result<Outcome> {
            fake(|fake| {
                if fake.breaks {
                    bail!("out of order");
                }
                if fake.declines {
                    return Ok(Outcome::Declined);
                }
                if fake.style != style {
                    fake.pending = !fake.pending;
                }
                fake.style = style;
                Ok(Outcome::Set)
            })
        },
        look: || {
            Ok(Running {
                folders: vec![r"C:\a".into()],
                busy: false,
            })
        },
        restart: || {
            fake(|fake| {
                fake.desktop += 1;
                fake.pending = false;
            });
            Ok(Restarted::default())
        },
    };

    async fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Shell>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            neo_look::choose(Look::default().with_motion(Motion::Off), cx);
        });
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                Default::default(),
                size(px(960.), px(640.)),
            ))),
            ..Default::default()
        };
        let (window, shell) = cx
            .update(|cx| {
                gpui_kit::open_window(options, cx, |window, cx| {
                    cx.new(|cx| Shell::new(Page::ContextMenu, Group::Desktop, TOOLS, window, cx))
                })
            })
            .await
            .expect("open test window");
        cx.run_until_parked();
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_top()
        });
        (window, shell)
    }

    /// Draws a frame, does `act`, and lets the background work finish.
    fn step(
        window: AnyWindowHandle,
        cx: &mut TestAppContext,
        act: impl FnOnce(&mut Window, &mut App),
    ) {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            act(window, cx);
        })
        .expect("window is open");
        cx.run_until_parked();
    }

    fn classic_is_on(window: &mut Window) -> bool {
        window.find("classic-menu").checked() == Some(true)
    }

    #[gpui_kit::test]
    async fn updates_only_connect_on_request_or_after_opt_in(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_bottom()
        });
        click("neo-settings-nav-about", cx);
        assert_eq!(fake(|f| f.update_checks), 0);
        click("updates-check", cx);
        assert_eq!(fake(|f| f.update_checks), 1);
        click("updates-auto", cx);
        assert!(fake(|f| f.auto));
        assert_eq!(fake(|f| f.update_checks), 2);
        click("updates-auto", cx);
        assert!(!fake(|f| f.auto));
        assert_eq!(fake(|f| f.update_checks), 2);
    }
    #[gpui_kit::test]
    async fn the_sidebar_opens_the_page_it_names(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_bottom()
        });
        step(window, cx, |window, cx| {
            window.click("neo-settings-nav-about", cx);
        });
        cx.update(|cx| assert_eq!(shell.read(cx).page, Page::About));
    }

    #[gpui_kit::test]
    async fn a_change_asks_for_a_restart_until_explorer_has_had_one(cx: &mut TestAppContext) {
        let (window, _shell) = open(cx).await;
        step(window, cx, |window, cx| {
            assert!(!classic_is_on(window));
            assert!(window.try_find("restart-explorer").is_none());
            window.click("classic-menu", cx);
        });
        assert_eq!(fake(|fake| fake.style), Style::Classic);
        // Back to the menu Explorer still opens: nothing to restart for.
        step(window, cx, |window, cx| {
            assert!(classic_is_on(window));
            assert!(window.try_find("restart-explorer").is_some());
            window.click("classic-menu", cx);
        });
        step(window, cx, |window, cx| {
            assert!(!classic_is_on(window));
            assert!(window.try_find("restart-explorer").is_none());
            window.click("classic-menu", cx);
        });
        // It asks first, and restarts on the yes alone.
        step(window, cx, |window, cx| {
            window.click("restart-explorer", cx)
        });
        assert_eq!(fake(|fake| fake.desktop), 1);
        step(window, cx, |window, cx| window.press("enter", cx));
        assert_eq!(fake(|fake| fake.desktop), 2);
        step(window, cx, |window, _| {
            assert!(classic_is_on(window));
            assert!(window.try_find("restart-explorer").is_none());
        });
    }

    #[gpui_kit::test]
    async fn without_permission_the_switch_goes_back(cx: &mut TestAppContext) {
        let (window, _shell) = open(cx).await;
        fake(|fake| fake.declines = true);
        step(window, cx, |window, cx| window.click("classic-menu", cx));
        step(window, cx, |window, _| {
            assert!(!classic_is_on(window));
            assert!(window.try_find("restart-explorer").is_none());
            assert!(window.try_find("context-menu-failed").is_none());
        });
    }

    #[gpui_kit::test]
    async fn a_change_that_fails_says_so_and_can_be_tried_again(cx: &mut TestAppContext) {
        let (window, _shell) = open(cx).await;
        fake(|fake| fake.breaks = true);
        step(window, cx, |window, cx| window.click("classic-menu", cx));
        fake(|fake| fake.breaks = false);
        step(window, cx, |window, cx| {
            assert!(!classic_is_on(window));
            assert!(window.try_find("context-menu-failed").is_some());
            window.click("classic-menu", cx);
        });
        step(window, cx, |window, _| {
            assert!(classic_is_on(window));
            assert!(window.try_find("context-menu-failed").is_none());
        });
    }

    #[gpui_kit::test]
    async fn an_existing_restart_reminder_survives_opening_the_page(cx: &mut TestAppContext) {
        fake(|f| f.pending = true);
        let (window, _shell) = open(cx).await;
        step(window, cx, |window, _| {
            assert!(window.try_find("restart-explorer").is_some());
        });
    }

    #[gpui_kit::test]
    async fn the_open_warning_is_turned_off_and_on_again(cx: &mut TestAppContext) {
        let (window, _shell) = open(cx).await;
        step(window, cx, |window, cx| {
            window.click("neo-settings-nav-open_warning", cx);
        });
        step(window, cx, |window, cx| {
            window.click("open-without-asking", cx)
        });
        step(window, cx, |window, cx| window.click("confirm-no", cx));
        assert!(fake(|f| f.asks));
        for asks in [false, true] {
            step(window, cx, |window, cx| {
                let quiet = window.find("open-without-asking").checked();
                assert_eq!(quiet, Some(asks));
                window.click("open-without-asking", cx);
            });
            if !asks {
                assert!(fake(|fake| fake.asks));
                step(window, cx, |window, cx| window.click("confirm-yes", cx));
            }
            assert_eq!(fake(|fake| fake.asks), asks);
        }
        fake(|fake| fake.declines = true);
        step(window, cx, |window, cx| {
            window.click("open-without-asking", cx)
        });
        step(window, cx, |window, cx| window.click("confirm-yes", cx));
        step(window, cx, |window, _| {
            assert_eq!(window.find("open-without-asking").checked(), Some(false));
            assert!(window.try_find("open-warning-failed").is_none());
        });
    }

    #[gpui_kit::test]
    async fn changes_follow_the_switches_and_restore_only_after_confirmation(
        cx: &mut TestAppContext,
    ) {
        let (window, shell) = open(cx).await;
        let click = |id: &'static str, cx: &mut TestAppContext| {
            step(window, cx, |window, cx| window.click(id, cx));
        };
        click("neo-settings-nav-folders", cx);
        click("extensions", cx);
        click("hidden", cx);
        assert_eq!(fake(|f| f.edits.len()), 2);
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_bottom()
        });
        click("neo-settings-nav-changes", cx);
        click("restore-hidden", cx);
        assert_eq!(fake(|f| f.edits.clone()), [Setting::Extensions]);
        click("restore-all", cx);
        click("confirm-no", cx);
        assert_eq!(fake(|f| f.edits.len()), 1);
        click("restore-all", cx);
        click("confirm-yes", cx);
        assert!(fake(|f| f.edits.is_empty()));
        step(window, cx, |window, cx| {
            assert!(window.try_find("dismiss-report").is_some());
            window.click("dismiss-report", cx);
        });
        step(window, cx, |window, _| {
            assert!(window.try_find("dismiss-report").is_none())
        });
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_top()
        });
        click("neo-settings-nav-folders", cx);
        step(window, cx, |window, _| {
            assert_eq!(window.find("extensions").checked(), Some(false));
        });
    }

    #[gpui_kit::test]
    async fn applying_a_profile_requires_confirmation_and_only_writes_selected_rows(
        cx: &mut TestAppContext,
    ) {
        let (window, _shell) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-profiles", cx);
        click("profile-extensions", cx);
        click("profile-commit", cx);
        click("confirm-no", cx);
        assert!(fake(|f| f.edits.is_empty()));
        click("profile-commit", cx);
        click("confirm-yes", cx);
        assert_eq!(fake(|f| f.edits.clone()), [Setting::Extensions]);
    }

    #[gpui_kit::test]
    async fn quiet_preset_is_a_preview_and_skips_pinned_buttons(cx: &mut TestAppContext) {
        let (window, _shell) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-quiet", cx);
        click("quiet-preset", cx);
        assert!(fake(|f| f.preferences.is_empty()));
        click("remove-highlights", cx);
        click("personal-apply", cx);
        assert_eq!(
            fake(|f| f.preferences.clone()),
            [
                (Personal::StartTips, State::Off),
                (Personal::WindowsTips, State::Off)
            ]
        );
    }
    #[gpui_kit::test]
    async fn startup_requires_confirmation_and_can_be_restored(cx: &mut TestAppContext) {
        let (window, _shell) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-startup", cx);
        click("startup-demo", cx);
        click("confirm-no", cx);
        assert!(!fake(|f| f.startup));
        click("startup-demo", cx);
        click("confirm-yes", cx);
        assert!(fake(|f| f.startup));
        click("startup-demo", cx);
        click("confirm-yes", cx);
        assert!(!fake(|f| f.startup));
    }
    #[gpui_kit::test]
    async fn explorer_changes_across_groups_and_restores_a_menu_entry(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-advanced", cx);
        click("expand-current", cx);
        step(window, cx, |w, cx| choose_group(w, "2", cx));
        click("send-to", cx);
        click("personal-review", cx);
        assert!(fake(|f| f.preferences.is_empty()));
        click("personal-apply", cx);
        assert_eq!(
            fake(|f| f.preferences.clone()),
            [
                (Personal::Expand, State::On),
                (Personal::SendTo, State::Off)
            ]
        );
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_bottom()
        });
        click("neo-settings-nav-changes", cx);
        click("restore-send-to", cx);
        assert_eq!(
            fake(|f| f.preferences.clone()),
            [(Personal::Expand, State::On)]
        );
    }

    #[gpui_kit::test]
    async fn global_search_opens_home_and_shortcuts_without_mutating_settings(
        cx: &mut TestAppContext,
    ) {
        let (window, shell) = open(cx).await;
        step(window, cx, |w, cx| w.click("open-search", cx));
        assert_eq!(cx.update(|cx| shell.read(cx).page), Page::Home);
        step(window, cx, |w, cx| w.click("quick-quiet", cx));
        assert_eq!(cx.update(|cx| shell.read(cx).page), Page::Quiet);
        assert!(fake(|f| f.preferences.is_empty()));
    }
    #[gpui_kit::test]
    async fn file_picker_checks_on_demand_and_copies_the_selected_format(cx: &mut TestAppContext) {
        let (window, _) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-files", cx);
        assert!(!cx.did_prompt_for_paths());
        click("files-choose", cx);
        cx.simulate_path_prompt_response(|_| Some(vec![r"C:\demo".into()]));
        cx.run_until_parked();
        click("files-extended", cx);
        assert_eq!(fake(|f| f.copied.clone()), r"\\?\C:\demo");
        click("files-hash", cx);
        click("copy-hash", cx);
        assert_eq!(fake(|f| f.copied.clone()), "a".repeat(64));
    }
    #[gpui_kit::test]
    async fn shortcut_conflict_rolls_back_and_quick_actions_navigate(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-quick", cx);
        let count = fake(|f| {
            f.fail_bind = true;
            f.binds
        });
        click("quick-save", cx);
        assert_eq!(fake(|f| f.binds), count + 2);
        click("jump-scenes", cx);
        assert_eq!(cx.update(|cx| shell.read(cx).page), Page::Scenes);
    }
    #[gpui_kit::test]
    async fn recommendations_are_opt_in_and_scene_navigation_is_read_only(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        assert_eq!(fake(|f| f.device_reads), 0);
        click("neo-settings-nav-automation", cx);
        assert_eq!(fake(|f| f.device_reads), 1);
        click("suggestions-scenes", cx);
        assert_eq!(cx.update(|cx| shell.read(cx).page), Page::Scenes);
    }
    #[gpui_kit::test]
    async fn a_missing_playback_device_cannot_be_selected_for_a_scene(cx: &mut TestAppContext) {
        let (window, _) = open(cx).await;
        step(window, cx, |w, cx| w.click("neo-settings-nav-scenes", cx));
        step(window, cx, |w, cx| {
            assert_eq!(w.find("part-1").checked(), Some(false));
            assert_eq!(w.find("part-2").checked(), Some(false));
            w.click("part-1", cx);
        });
        step(window, cx, |w, _| {
            assert_eq!(w.find("part-1").checked(), Some(false))
        });
    }
    #[gpui_kit::test]
    async fn empty_scene_preview_requires_no_writes(cx: &mut TestAppContext) {
        let (window, _) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-scenes", cx);
        click("scene-use-0", cx);
        click("scene-apply", cx);
        click("scene-back", cx);
        click("scene-delete-0", cx);
        click("confirm-no", cx);
    }
    #[gpui_kit::test]
    async fn cancel_checkpoint_keeps_preferences_and_navigates_to_undo(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_bottom()
        });
        for id in ["neo-settings-nav-recovery", "save", "confirm-no", "layouts"] {
            step(window, cx, |w, cx| w.click(id, cx));
        }
        assert_eq!(cx.update(|cx| shell.read(cx).page), Page::Layouts);
    }
    #[gpui_kit::test]
    async fn folder_reports_run_only_with_explicit_input(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_bottom()
        });
        step(window, cx, |w, cx| w.click("neo-settings-nav-batch", cx));
        step(window, cx, |w, cx| w.click("space", cx));
        step(window, cx, |w, cx| w.click("pick-folder", cx));
        cx.simulate_path_prompt_response(|_| Some(vec![r"C:\demo".into()]));
        cx.run_until_parked();
        step(window, cx, |w, cx| w.click("duplicates", cx));
        step(window, cx, |w, _| {
            assert!(w.try_find("apply-batch").is_none())
        });
    }
    #[gpui_kit::test]
    async fn clipboard_navigation_does_not_read_or_capture(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_bottom()
        });
        step(window, cx, |w, cx| {
            w.click("neo-settings-nav-clipboard", cx)
        });
        step(window, cx, |w, _| {
            assert_eq!(w.find("clip-enable").checked(), Some(false))
        });
        assert!(!cx.update(|cx| shell.read(cx).clipboard.read(cx).active()));
    }
    #[gpui_kit::test]
    async fn control_panel_opens_once_and_returns_to_selected_tool(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        step(window, cx, |w, cx| w.click("neo-settings-nav-quick", cx));
        step(window, cx, |w, cx| w.click("open-center", cx));
        let panel = cx.update(|cx| shell.read(cx).center.handle.unwrap());
        step(window, cx, |w, cx| w.click("open-center", cx));
        assert_eq!(cx.update(|cx| shell.read(cx).center.handle), Some(panel));
        step(panel, cx, |w, cx| w.click("reorder", cx));
        step(panel, cx, |w, cx| w.click("reorder", cx));
        step(panel, cx, |w, cx| w.click("control-files", cx));
        assert_eq!(cx.update(|cx| shell.read(cx).page), Page::Files);
        assert_eq!(fake(|f| f.volume), 50);
    }
    #[gpui_kit::test]
    async fn unrelated_page_does_not_query_folder_settings(cx: &mut TestAppContext) {
        let (window, _) = open(cx).await;
        assert_eq!(fake(|f| f.folder_reads), 0);
        step(window, cx, |w, cx| w.click("neo-settings-nav-folders", cx));
        assert_eq!(fake(|f| f.folder_reads), 4);
    }
    #[gpui_kit::test]
    async fn saving_a_layout_requires_confirmation(cx: &mut TestAppContext) {
        let (window, _) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-layouts", cx);
        click("layout-save-0", cx);
        click("confirm-no", cx);
        assert!(!fake(|f| f.layout_saved));
        click("layout-save-0", cx);
        click("confirm-yes", cx);
        assert!(fake(|f| f.layout_saved));
    }
    #[gpui_kit::test]
    async fn volume_controls_change_only_the_requested_session(cx: &mut TestAppContext) {
        let (window, _shell) = open(cx).await;
        let click =
            |id: &'static str, cx: &mut TestAppContext| step(window, cx, |w, cx| w.click(id, cx));
        click("neo-settings-nav-audio", cx);
        click("level-down-0", cx);
        assert_eq!(fake(|f| f.volume), 45);
        click("level-zero-0", cx);
        assert_eq!(fake(|f| f.volume), 0);
    }

    fn choose_group(window: &mut Window, group: &'static str, cx: &mut App) {
        use gpui_kit::{ElementId, SharedString};
        window.click(
            ElementId::from((
                ElementId::from("personal-groups"),
                SharedString::new_static(group),
            )),
            cx,
        );
    }

    #[gpui_kit::test]
    async fn pending_edits_cross_groups_and_only_apply_after_review(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        let click = |id: &'static str, cx: &mut TestAppContext| {
            step(window, cx, |window, cx| window.click(id, cx));
        };
        click("neo-settings-nav-personalization", cx);
        click("desktop-pc", cx);
        click("recycle-bin", cx);
        step(window, cx, |window, cx| choose_group(window, "1", cx));
        click("task-view", cx);
        click("neo-settings-nav-folders", cx);
        click("neo-settings-nav-personalization", cx);
        click("personal-review", cx);
        click("remove-recycle-bin", cx);
        click("personal-back", cx);
        assert!(fake(|f| f.preferences.is_empty()));
        click("personal-review", cx);
        click("personal-apply", cx);
        assert_eq!(
            fake(|f| f.preferences.clone()),
            [
                (Personal::Computer, State::On),
                (Personal::TaskView, State::Off)
            ]
        );
        cx.update(|cx| assert!(!shell.read(cx).personalization.read(cx).pending()));
    }

    #[gpui_kit::test]
    async fn changing_back_or_discarding_a_draft_never_writes(cx: &mut TestAppContext) {
        let (window, _) = open(cx).await;
        let click = |id: &'static str, cx: &mut TestAppContext| {
            step(window, cx, |window, cx| window.click(id, cx));
        };
        click("neo-settings-nav-personalization", cx);
        click("network", cx);
        click("network", cx);
        step(window, cx, |window, cx| {
            assert!(window.try_find("personal-review").is_none());
            choose_group(window, "2", cx);
        });
        click("animation", cx);
        step(window, cx, |window, cx| choose_group(window, "3", cx));
        click("acceleration", cx);
        click("personal-discard", cx);
        step(window, cx, |window, _| {
            assert_eq!(window.find("acceleration").checked(), Some(true))
        });
        assert!(fake(|f| f.preferences.is_empty()));
    }

    #[gpui_kit::test]
    async fn newly_managed_preferences_block_stale_reviews(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
        let click = |id: &'static str, cx: &mut TestAppContext| {
            step(window, cx, |window, cx| window.click(id, cx));
        };
        click("neo-settings-nav-personalization", cx);
        click("desktop-pc", cx);
        click("neo-settings-nav-folders", cx);
        fake(|f| f.breaks = true);
        click("neo-settings-nav-personalization", cx);
        step(window, cx, |window, _| {
            assert!(window.try_find("desktop-pc").is_none())
        });
        click("personal-review", cx);
        click("personal-apply", cx);
        assert!(fake(|f| f.preferences.is_empty()));
        click("remove-desktop-pc", cx);
        cx.update(|cx| assert!(!shell.read(cx).personalization.read(cx).pending()));
    }

    #[gpui_kit::test]
    async fn search_choice_can_be_reviewed_and_restored_from_my_changes(cx: &mut TestAppContext) {
        use gpui_kit::{ElementId, SharedString};
        let (window, shell) = open(cx).await;
        let click = |id: &'static str, cx: &mut TestAppContext| {
            step(window, cx, |window, cx| window.click(id, cx));
        };
        click("neo-settings-nav-personalization", cx);
        step(window, cx, |window, cx| choose_group(window, "1", cx));
        step(window, cx, |window, cx| {
            window.click((ElementId::from("search"), "select-face"), cx)
        });
        step(window, cx, |_, _| {});
        let list = ElementId::from((ElementId::from("search"), "select-list"));
        step(window, cx, |window, cx| {
            window.click((list, SharedString::from("option-3")), cx)
        });
        click("personal-review", cx);
        assert!(fake(|f| f.preferences.is_empty()));
        click("personal-apply", cx);
        assert_eq!(
            fake(|f| f.preferences.clone()),
            [(Personal::Search, State::Label)]
        );
        step(window, cx, |_, cx| {
            shell.read(cx).nav_scroll.scroll_to_bottom()
        });
        click("neo-settings-nav-changes", cx);
        click("restore-search", cx);
        assert!(fake(|f| f.preferences.is_empty()));
    }
}
