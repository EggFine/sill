//! The context menu page: a switch for the classic menu, what decides it,
//! and the restart of Explorer that makes a change show.

use anyhow::Result;
use gpui_kit::*;
use neo_look::{BODY, CONTROL};
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::Outcome;
use sill_core::context_menu::{self, Presenter, Status, Style};
use sill_core::explorer::{self, Restarted, Running};

use super::in_background;
use crate::app_text;

/// What the page asks of Windows; the tests put in their own.
#[derive(Clone, Copy)]
pub struct Tool {
    pub status: fn() -> Result<Status>,
    pub set: fn(Style) -> Result<Outcome>,
    pub desktop: fn() -> Option<u32>,
    pub look: fn() -> Result<Running>,
    pub restart: fn() -> Result<Restarted>,
}

impl Tool {
    pub const WINDOWS: Tool = Tool {
        status: context_menu::status,
        set: context_menu::set,
        desktop: explorer::desktop_process,
        look: explorer::look,
        restart: explorer::restart,
    };
}

/// What the page is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    Idle,
    /// Setting the menu, perhaps while Windows asks for permission.
    Setting(Style),
    /// Looking at what a restart would interrupt, then asking.
    Asking,
    Restarting,
}

/// What did not work, by its key under `context_menu.failed`, and why.
struct Failure {
    what: &'static str,
    why: SharedString,
}

/// The menu Explorer opens: the one that was set when it started.
#[derive(Clone, Copy)]
struct Shown {
    desktop: Option<u32>,
    style: Style,
}

pub struct ContextMenuPage {
    tool: Tool,
    status: Option<Status>,
    shown: Option<Shown>,
    work: Work,
    failure: Option<Failure>,
    /// What runs in the background; a new one drops the one before.
    task: Option<Task<()>>,
    _activation: Subscription,
}

impl ContextMenuPage {
    pub fn new(tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Something else may have changed it while the user was away.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && this.work == Work::Idle {
                this.read(window, cx);
            }
        });
        let mut page = Self {
            tool,
            status: None,
            shown: None,
            work: Work::Idle,
            failure: None,
            task: None,
            _activation: activation,
        };
        page.read(window, cx);
        page
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.tool;
        let read = move || ((tool.desktop)(), (tool.status)());
        self.task = Some(in_background(
            window,
            cx,
            read,
            |this, (desktop, status), _, _| {
                this.heard(desktop, status);
            },
        ));
    }

    fn heard(&mut self, desktop: Option<u32>, status: Result<Status>) {
        match status {
            Ok(status) => {
                // An Explorer not met before started with what is set.
                if self.shown.is_none_or(|shown| shown.desktop != desktop) {
                    let style = status.style;
                    self.shown = Some(Shown { desktop, style });
                }
                self.status = Some(status);
                self.failure.take_if(|failure| failure.what == "read");
            }
            Err(err) => self.fail("read", &err),
        }
    }

    fn fail(&mut self, what: &'static str, err: &anyhow::Error) {
        let why = format!("{err:#}").into();
        self.failure = Some(Failure { what, why });
    }

    fn set(&mut self, style: Style, window: &mut Window, cx: &mut Context<Self>) {
        self.work = Work::Setting(style);
        self.failure = None;
        let tool = self.tool;
        let set = move || ((tool.set)(style), (tool.desktop)(), (tool.status)());
        self.task = Some(in_background(
            window,
            cx,
            set,
            |this, (set, desktop, status), window, cx| {
                this.work = Work::Idle;
                this.heard(desktop, status);
                match set {
                    Ok(Outcome::Set) => {}
                    Ok(Outcome::Declined) => {
                        Toast::info(app_text!("declined")).show(window, cx);
                    }
                    Err(err) => this.fail("set", &err),
                }
            },
        ));
    }

    /// Says what a restart interrupts, and restarts on a yes.
    fn ask_to_restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.work = Work::Asking;
        self.failure = None;
        self.task = Some(in_background(
            window,
            cx,
            self.tool.look,
            |this, running, window, cx| {
                this.work = Work::Idle;
                let running = match running {
                    Ok(running) => running,
                    Err(err) => return this.fail("restart", &err),
                };
                let detail = if running.busy {
                    app_text!("context_menu.restart.busy")
                } else if running.folders.is_empty() {
                    app_text!("context_menu.restart.taskbar")
                } else {
                    app_text!(
                        "context_menu.restart.folders",
                        count = running.folders.len()
                    )
                };
                let confirm = Confirm::new(
                    app_text!("context_menu.restart.ask"),
                    app_text!("context_menu.restart.ok"),
                    app_text!("common.actions.cancel"),
                )
                .detail(detail);
                let confirm = if running.busy {
                    confirm.dangerous()
                } else {
                    confirm
                };
                let page = cx.weak_entity();
                confirm.ask(window, cx, move |window, cx| {
                    let _ = page.update(cx, |this, cx| this.restart(window, cx));
                });
            },
        ));
    }

    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.work = Work::Restarting;
        let tool = self.tool;
        let restart = move || ((tool.restart)(), (tool.desktop)(), (tool.status)());
        self.task = Some(in_background(
            window,
            cx,
            restart,
            |this, (restarted, desktop, status), window, cx| {
                this.work = Work::Idle;
                this.heard(desktop, status);
                match restarted {
                    Ok(Restarted { lost }) if lost.is_empty() => {}
                    Ok(Restarted { lost }) => {
                        let folders = lost.join(", ");
                        Toast::warning(app_text!("context_menu.restart.lost", folders = folders))
                            .autohide(false)
                            .show(window, cx);
                    }
                    Err(err) => this.fail("restart", &err),
                }
            },
        ));
    }

    /// Whether Explorer still opens another menu than the one that is set.
    fn needs_restart(&self) -> bool {
        let set = self.status.map(|status| status.style);
        self.shown.map(|shown| shown.style) != set
    }

    fn render_setting(&self, status: Status, cx: &mut Context<Self>) -> Div {
        let quiet = cx.theme().muted_foreground;
        let value = |text: SharedString| {
            h_flex()
                .h(CONTROL)
                .text_size(BODY)
                .text_color(quiet)
                .child(text)
        };
        let row = |label, note| SettingRow::new(label).note(note).wide(true);
        let card = inset(cx).w_full().flex().flex_col().gap_3();
        let classic = row(
            app_text!("context_menu.classic.label"),
            app_text!("context_menu.classic.note"),
        );
        let Some(presenter) = status.presenter else {
            return card.child(classic.control(value(app_text!("context_menu.classic.only"))));
        };

        // While it is being set, what was asked for.
        let style = match self.work {
            Work::Setting(style) => style,
            _ => status.style,
        };
        let classic = classic.control(
            h_flex().h(CONTROL).child(
                Switch::new("classic-menu")
                    .accessibility_label(app_text!("context_menu.classic.label"))
                    .checked(style == Style::Classic)
                    .disabled(self.work != Work::Idle)
                    .on_click(cx.listener(|this, on: &bool, window, cx| {
                        let style = if *on { Style::Classic } else { Style::Modern };
                        this.set(style, window, cx);
                    })),
            ),
        );
        let (scope, scope_note) = if status.explorer_elevated {
            (
                app_text!("context_menu.scope.machine"),
                app_text!("context_menu.scope.note_machine"),
            )
        } else {
            (
                app_text!("context_menu.scope.user"),
                app_text!("context_menu.scope.note_user"),
            )
        };
        let component = match presenter {
            Presenter::V1 => app_text!("context_menu.component.v1"),
            Presenter::V2 => app_text!("context_menu.component.v2"),
        };
        card.child(classic)
            .child(separator(cx))
            .child(row(app_text!("context_menu.scope.label"), scope_note).control(value(scope)))
            .child(separator(cx))
            .child(
                row(
                    app_text!("context_menu.component.label"),
                    app_text!("context_menu.component.note"),
                )
                .control(value(component)),
            )
    }

    fn render_restart(&self, cx: &mut Context<Self>) -> Div {
        inset(cx).w_full().child(
            SettingRow::new(app_text!("context_menu.restart.label"))
                .note(app_text!("context_menu.restart.note"))
                .control(
                    Button::new("restart-explorer")
                        .outline()
                        .label(app_text!("context_menu.restart.button"))
                        .loading(matches!(self.work, Work::Asking | Work::Restarting))
                        .disabled(self.work != Work::Idle)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.ask_to_restart(window, cx)),
                        ),
                )
                .wide(true),
        )
    }

    fn render_failure(&self, failure: &Failure, cx: &mut Context<Self>) -> InlineErrorAlert {
        let alert = InlineErrorAlert::new("context-menu-failed")
            .title(app_text!(&format!("context_menu.failed.{}", failure.what)))
            .detail(failure.why.clone());
        if failure.what == "read" {
            alert.on_retry(cx.listener(|this, _, window, cx| this.read(window, cx)))
        } else {
            alert.on_dismiss(cx.listener(|this, _, _, cx| {
                this.failure = None;
                cx.notify();
            }))
        }
    }
}

impl Render for ContextMenuPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failure = self.failure.as_ref();
        let failure = failure.map(|failure| self.render_failure(failure, cx));
        let restart = (self.needs_restart() || self.work == Work::Restarting)
            .then(|| self.render_restart(cx));
        let body = match self.status {
            Some(status) => Some(self.render_setting(status, cx).into_any_element()),
            // The failure says why there is nothing to show.
            None if failure.is_some() => None,
            None => Some(
                Spinner::new("context-menu-reading")
                    .label(app_text!("reading"))
                    .into_any_element(),
            ),
        };
        v_flex()
            .w_full()
            .gap_4()
            .children(failure)
            .children(body)
            .children(restart)
    }
}
