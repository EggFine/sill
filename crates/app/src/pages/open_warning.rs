//! The Open File warning page: a switch that has Windows run downloaded
//! programs without asking first.

use anyhow::Result;
use gpui_kit::*;
use neo_look::CONTROL;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::Outcome;
use sill_core::open_warning::{self, Status};

use super::in_background;
use crate::app_text;

/// What the page asks of Windows; the tests put in their own.
#[derive(Clone, Copy)]
pub struct Tool {
    pub status: fn() -> Result<Status>,
    pub set: fn(bool) -> Result<Outcome>,
}

impl Tool {
    pub const WINDOWS: Tool = Tool {
        status: open_warning::status,
        set: open_warning::set,
    };
}

/// What did not work, and why.
enum Failure {
    Read(SharedString),
    Set(SharedString),
}

pub struct OpenWarningPage {
    tool: Tool,
    status: Option<Status>,
    /// Whether Windows is to ask, while that is being set.
    setting: Option<bool>,
    failure: Option<Failure>,
    /// What runs in the background; a new one drops the one before.
    task: Option<Task<()>>,
    _activation: Subscription,
}

impl OpenWarningPage {
    pub fn new(tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Something else may have changed it while the user was away.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && this.setting.is_none() {
                this.read(window, cx);
            }
        });
        let mut page = Self {
            tool,
            status: None,
            setting: None,
            failure: None,
            task: None,
            _activation: activation,
        };
        page.read(window, cx);
        page
    }

    pub fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setting.is_some() {
            return;
        }
        let task = in_background(
            window,
            cx,
            self.tool.status,
            |this: &mut Self, status, _, _| {
                this.heard(status);
            },
        );
        self.task = Some(task);
    }

    fn heard(&mut self, status: Result<Status>) {
        match status {
            Ok(status) => {
                self.status = Some(status);
                self.failure
                    .take_if(|failure| matches!(failure, Failure::Read(_)));
            }
            Err(err) => self.failure = Some(Failure::Read(format!("{err:#}").into())),
        }
    }

    fn set(&mut self, asks: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.setting = Some(asks);
        self.failure = None;
        let tool = self.tool;
        let set = move || ((tool.set)(asks), (tool.status)());
        let task = in_background(
            window,
            cx,
            set,
            |this: &mut Self, (set, status), window, cx| {
                this.setting = None;
                this.heard(status);
                match set {
                    Ok(Outcome::Set) => {}
                    Ok(Outcome::Declined) => Toast::info(app_text!("declined")).show(window, cx),
                    Err(err) => this.failure = Some(Failure::Set(format!("{err:#}").into())),
                }
            },
        );
        self.task = Some(task);
    }

    fn render_failure(&self, failure: &Failure, cx: &mut Context<Self>) -> InlineErrorAlert {
        let alert = InlineErrorAlert::new("open-warning-failed");
        match failure {
            Failure::Read(why) => alert
                .title(app_text!("open_warning.failed.read"))
                .detail(why.clone())
                .on_retry(cx.listener(|this, _, window, cx| this.read(window, cx))),
            Failure::Set(why) => alert
                .title(app_text!("open_warning.failed.set"))
                .detail(why.clone())
                .on_dismiss(cx.listener(|this, _, _, cx| {
                    this.failure = None;
                    cx.notify();
                })),
        }
    }

    fn confirm_quiet(&self, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        Confirm::new(
            app_text!("open_warning.confirm"),
            app_text!("open_warning.proceed"),
            app_text!("common.actions.cancel"),
        )
        .detail(app_text!("open_warning.quiet.note"))
        .dangerous()
        .ask(window, cx, move |window, cx| {
            let _ = page.update(cx, |this, cx| this.set(false, window, cx));
        });
    }

    fn render_setting(&self, status: Status, cx: &mut Context<Self>) -> Div {
        // While it is being set, what was asked for.
        let asks = self.setting.unwrap_or(status.asks);
        let mut card = inset(cx).w_full().flex().flex_col().gap_3();
        if status.managed || status.partial {
            card = card
                .child(
                    SettingRow::new(app_text!(&format!("state.{}", status.state().id())))
                        .note(if status.managed {
                            app_text!("open_warning.managed")
                        } else {
                            app_text!("open_warning.partial")
                        })
                        .wide(true),
                )
                .child(separator(cx));
        }
        card.child(
            SettingRow::new(app_text!("open_warning.quiet.label"))
                .note(app_text!("open_warning.quiet.note"))
                .control(
                    h_flex().h(CONTROL).child(
                        Switch::new("open-without-asking")
                            .accessibility_label(app_text!("open_warning.quiet.label"))
                            .checked(!asks)
                            .disabled(status.managed || self.setting.is_some())
                            .on_click(cx.listener(|this, on: &bool, window, cx| {
                                if *on {
                                    this.confirm_quiet(window, cx);
                                } else {
                                    this.set(true, window, cx);
                                }
                            })),
                    ),
                )
                .wide(true),
        )
    }
}

impl Render for OpenWarningPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failure = self.failure.as_ref();
        let failure = failure.map(|failure| self.render_failure(failure, cx));
        let body = match self.status {
            Some(status) => Some(self.render_setting(status, cx).into_any_element()),
            // The failure says why there is nothing to show.
            None if failure.is_some() => None,
            None => Some(
                Spinner::new("open-warning-reading")
                    .label(app_text!("reading"))
                    .into_any_element(),
            ),
        };
        v_flex().w_full().gap_4().children(failure).children(body)
    }
}
