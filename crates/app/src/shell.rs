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
use crate::pages::changes::{self, ChangesPage};
use crate::pages::context_menu::{self, ContextMenuPage};
use crate::pages::folders::{self, FoldersPage};
use crate::pages::open_warning::{self, OpenWarningPage};
use crate::{APP_NAME, app_icon, app_text};

const SIDEBAR_WIDTH: Rems = Rems(13.);
/// How wide a page's column grows at most.
const PAGE_WIDTH: Rems = Rems(48.);

/// What the pages ask of Windows.
#[derive(Clone, Copy)]
pub struct Tools {
    pub folders: folders::Tool,
    pub changes: changes::Tool,
    pub context_menu: context_menu::Tool,
    pub open_warning: open_warning::Tool,
}

impl Tools {
    pub const WINDOWS: Tools = Tools {
        folders: folders::Tool::WINDOWS,
        changes: changes::Tool::WINDOWS,
        context_menu: context_menu::Tool::WINDOWS,
        open_warning: open_warning::Tool::WINDOWS,
    };
}

pub struct Shell {
    page: Page,
    folders: Entity<FoldersPage>,
    changes: Entity<ChangesPage>,
    context_menu: Entity<ContextMenuPage>,
    open_warning: Entity<OpenWarningPage>,
    nav_scroll: SmoothScroll,
    page_scroll: SmoothScroll,
    reveal: ThemeReveal,
    focus: FocusHandle,
}

impl Shell {
    pub fn new(page: Page, tools: Tools, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let changes = cx.new(|cx| ChangesPage::new(tools.changes, window, cx));
        if page == Page::Changes {
            changes.update(cx, |view, cx| view.read(window, cx));
        }
        Self {
            page,
            folders: cx.new(|cx| FoldersPage::new(tools.folders, window, cx)),
            changes,
            context_menu: cx.new(|cx| ContextMenuPage::new(tools.context_menu, window, cx)),
            open_warning: cx.new(|cx| OpenWarningPage::new(tools.open_warning, window, cx)),
            nav_scroll: SmoothScroll::new(),
            page_scroll: SmoothScroll::new(),
            reveal: ThemeReveal::new(),
            focus,
        }
    }

    fn open(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if page != self.page {
            // A change or restore on another page may have invalidated
            // this page's snapshot without the window losing focus.
            match page {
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
            // In place of the search box, until there is something to search.
            .center(div())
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
                NavItem::new(page.id(), page.icon(), page.title()).active(page == self.page)
            })
            .collect();
        Sidebar::new(&self.nav_scroll)
            .width(SIDEBAR_WIDTH)
            .items(items)
            .on_select(move |id: &SharedString, window, cx| {
                if let Some(page) = Page::from_id(id) {
                    let _ = shell.update(cx, |this, cx| this.open(page, window, cx));
                }
            })
    }

    fn render_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = self.page;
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
            Page::Folders => self.folders.clone().into_any_element(),
            Page::Changes => self.changes.clone().into_any_element(),
            Page::ContextMenu => self.context_menu.clone().into_any_element(),
            Page::OpenWarning => self.open_warning.clone().into_any_element(),
            Page::About => About::new(app_icon(), APP_NAME, env!("CARGO_PKG_VERSION"))
                .legal(vec!["Copyright © 2026 EggFine".into()], vec![], vec![])
                .into_any_element(),
        };
        let order = Page::ALL.iter().position(|each| *each == page).unwrap_or(0) as isize;
        div()
            .id("page")
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme.background)
            .rounded_tl(radius_xl(cx))
            .border_t_1()
            .border_l_1()
            .border_color(theme.border)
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
                                .pb_12()
                                .gap_6()
                                .child(header)
                                .child(body),
                        ),
                    ),
            )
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
    use crate::pages::{changes, context_menu, folders, open_warning};
    use sill_core::changes::{Change, Id, State};
    use sill_core::folders::Setting;

    /// A Windows of the tests' own: nothing here reaches the real one.
    struct Fake {
        style: Style,
        desktop: u32,
        declines: bool,
        breaks: bool,
        asks: bool,
        pending: bool,
        edits: Vec<Setting>,
    }

    thread_local! {
        // Background work runs on the test's own thread.
        static FAKE: RefCell<Fake> = const {
            RefCell::new(Fake { style: Style::Modern, desktop: 1, declines: false, breaks: false, asks: true, pending: false, edits: Vec::new() })
        };
    }

    fn fake<T>(with: impl FnOnce(&mut Fake) -> T) -> T {
        FAKE.with_borrow_mut(with)
    }

    const TOOLS: Tools = Tools {
        folders: folders::Tool {
            read: |s| Ok(Some(fake(|f| f.edits.contains(&s)))),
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
                        .collect(),
                    restart_pending: f.pending,
                })
            },
            restore: |items| {
                fake(|f| {
                    f.edits
                        .retain(|s| !items.iter().any(|i| i.id == Id::Folder(*s)))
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
                    cx.new(|cx| Shell::new(Page::ContextMenu, TOOLS, window, cx))
                })
            })
            .await
            .expect("open test window");
        cx.run_until_parked();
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
    async fn the_sidebar_opens_the_page_it_names(cx: &mut TestAppContext) {
        let (window, shell) = open(cx).await;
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
        let (window, _shell) = open(cx).await;
        let click = |id: &'static str, cx: &mut TestAppContext| {
            step(window, cx, |window, cx| window.click(id, cx));
        };
        click("neo-settings-nav-folders", cx);
        click("extensions", cx);
        click("hidden", cx);
        assert_eq!(fake(|f| f.edits.len()), 2);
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
        click("neo-settings-nav-folders", cx);
        step(window, cx, |window, _| {
            assert_eq!(window.find("extensions").checked(), Some(false));
        });
    }
}
