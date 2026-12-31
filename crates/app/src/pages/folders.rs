//! Four per-user File Explorer settings.

use anyhow::Result;
use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::folders::Setting;

use super::in_background;
use crate::app_text;

#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn(Setting) -> Result<Option<bool>>,
    pub set: fn(Setting, bool) -> Result<()>,
}

impl Tool {
    pub const WINDOWS: Self = Self {
        read: Setting::status,
        set: Setting::set,
    };
}

pub fn title(setting: Setting) -> SharedString {
    app_text!(&format!("folders.{}.title", setting.id()))
}

pub struct FoldersPage {
    tool: Tool,
    values: Vec<(Setting, Option<bool>)>,
    setting: Option<(Setting, bool)>,
    failure: Option<SharedString>,
    task: Option<Task<()>>,
    _activation: Subscription,
}

impl FoldersPage {
    pub fn new(tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read(window, cx);
            }
        });
        let mut page = Self {
            tool,
            values: Vec::new(),
            setting: None,
            failure: None,
            task: None,
            _activation: activation,
        };
        page.read(window, cx);
        page
    }

    pub fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setting.is_none() {
            self.run(None, window, cx);
        }
    }

    fn run(&mut self, edit: Option<(Setting, bool)>, window: &mut Window, cx: &mut Context<Self>) {
        self.setting = edit;
        self.failure = None;
        let tool = self.tool;
        self.task = Some(in_background(
            window,
            cx,
            move || {
                let write = edit.map(|(s, on)| (tool.set)(s, on)).transpose();
                let values = Setting::ALL
                    .into_iter()
                    .map(|s| (tool.read)(s).map(|value| (s, value)))
                    .collect::<Result<Vec<_>>>();
                (write, values)
            },
            |this, (write, values), _, _| {
                this.setting = None;
                match values {
                    Ok(values) => this.values = values,
                    Err(err) => {
                        this.values.clear();
                        this.failure = Some(format!("{err:#}").into());
                    }
                }
                if let Err(err) = write {
                    this.failure = Some(format!("{err:#}").into());
                }
            },
        ));
    }
}

impl Render for FoldersPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_4();
        if let Some(reason) = &self.failure {
            body = body.child(
                InlineErrorAlert::new("folders-error")
                    .title(app_text!("folders.failed"))
                    .detail(reason.clone())
                    .on_retry(cx.listener(|this, _, window, cx| this.read(window, cx))),
            );
        } else if self.values.is_empty() {
            return body.child(Spinner::new("folders-loading").label(app_text!("reading")));
        }
        let mut card = inset(cx).w_full().flex().flex_col().gap_3();
        for (index, &(setting, current)) in self.values.iter().enumerate() {
            if index != 0 {
                card = card.child(separator(cx));
            }
            let shown = match self.setting {
                Some((s, on)) if s == setting => Some(on),
                _ => current,
            };
            let row = SettingRow::new(title(setting)).wide(true);
            let row = if let Some(on) = shown {
                row.note(app_text!(&format!("folders.{}.note", setting.id())))
                    .control(
                        Switch::new(setting.id())
                            .accessibility_label(title(setting))
                            .checked(on)
                            .disabled(self.setting.is_some())
                            .on_click(cx.listener(move |this, on: &bool, window, cx| {
                                this.run(Some((setting, *on)), window, cx);
                            })),
                    )
            } else {
                row.note(app_text!("folders.unsupported"))
            };
            card = card.child(row);
        }
        body.child(card)
    }
}
