//! Restore specific backups or the set the user confirmed.

use anyhow::Result;
use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::Outcome;
use sill_core::changes::{self, Change, Id, State};
use sill_core::context_menu::{self, Presenter, Scope};

use super::{folders, in_background};
use crate::app_text;

pub struct Status {
    pub items: Vec<Change>,
    pub restart_pending: bool,
}

#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn() -> Result<Status>,
    pub restore: fn(&[Change]) -> Result<Outcome>,
}

impl Tool {
    pub const WINDOWS: Self = Self {
        read: || {
            Ok(Status {
                items: changes::list()?,
                restart_pending: context_menu::status()?.restart_pending,
            })
        },
        restore: changes::restore,
    };
}

pub struct ChangesPage {
    tool: Tool,
    status: Option<Status>,
    restoring: bool,
    failure: Option<SharedString>,
    task: Option<Task<()>>,
    _activation: Subscription,
}

impl ChangesPage {
    pub fn new(tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read(window, cx);
            }
        });
        Self {
            tool,
            status: None,
            restoring: false,
            failure: None,
            task: None,
            _activation: activation,
        }
    }

    pub fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.restoring {
            self.run(Vec::new(), window, cx);
        }
    }

    fn run(&mut self, selection: Vec<Change>, window: &mut Window, cx: &mut Context<Self>) {
        self.restoring = !selection.is_empty();
        self.failure = None;
        let tool = self.tool;
        self.task = Some(in_background(
            window,
            cx,
            move || {
                let result = if selection.is_empty() {
                    Ok(Outcome::Set)
                } else {
                    (tool.restore)(&selection)
                };
                (result, (tool.read)())
            },
            |this, (result, status), window, cx| {
                this.restoring = false;
                match status {
                    Ok(status) => this.status = Some(status),
                    Err(err) => {
                        this.status = None;
                        this.failure = Some(format!("{err:#}").into());
                    }
                }
                match result {
                    Ok(Outcome::Set) => {}
                    Ok(Outcome::Declined) => {
                        Toast::info(app_text!("changes.stopped")).show(window, cx)
                    }
                    Err(err) => this.failure = Some(format!("{err:#}").into()),
                }
            },
        ));
    }

    fn confirm(&self, selection: Vec<Change>, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        Confirm::new(
            app_text!("changes.confirm", count = selection.len()),
            app_text!("changes.restore"),
            app_text!("common.actions.cancel"),
        )
        .detail(app_text!("changes.confirm_note"))
        .ask(window, cx, move |window, cx| {
            let _ = page.update(cx, |this, cx| this.run(selection.clone(), window, cx));
        });
    }

    fn row(&self, item: Change, cx: &mut Context<Self>) -> SettingRow {
        let label = match item.id {
            Id::Folder(s) => folders::title(s),
            Id::Warning => app_text!("page.open_warning.title"),
            Id::Menu(presenter, _) => app_text!(
                "changes.menu",
                component = match presenter {
                    Presenter::V1 => app_text!("context_menu.component.v1"),
                    Presenter::V2 => app_text!("context_menu.component.v2"),
                }
            ),
        };
        let state = |value: State| app_text!(&format!("state.{}", value.id()));
        let scope = match item.id {
            Id::Menu(_, Scope::Machine) => app_text!("changes.machine"),
            Id::Warning => app_text!("changes.admin"),
            _ => app_text!("context_menu.scope.user"),
        };
        let mut note = app_text!(
            "changes.detail",
            before = state(item.before),
            current = state(item.current),
            scope = scope
        )
        .to_string();
        if item.conflict {
            note.push_str(" · ");
            note.push_str(&app_text!("changes.conflict"));
        }
        SettingRow::new(label).note(note).wide(true).control(
            Button::new(SharedString::from(format!("restore-{}", item.id.name())))
                .outline()
                .label(app_text!("changes.restore"))
                .disabled(item.conflict || self.restoring)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run(vec![item], window, cx);
                })),
        )
    }
}

impl Render for ChangesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_4();
        if let Some(why) = &self.failure {
            body = body.child(
                InlineErrorAlert::new("changes-error")
                    .title(app_text!("changes.failed"))
                    .detail(why.clone())
                    .on_retry(cx.listener(|this, _, window, cx| this.read(window, cx))),
            );
        }
        let Some(status) = &self.status else {
            if self.failure.is_none() {
                body = body.child(Spinner::new("changes-loading").label(app_text!("reading")));
            }
            return body;
        };
        if status.restart_pending {
            body = body.child(
                inset(cx).child(
                    SettingRow::new(app_text!("context_menu.restart.label"))
                        .note(app_text!("changes.restart"))
                        .wide(true),
                ),
            );
        }
        if status.items.is_empty() {
            return body.child(
                inset(cx).id("changes-empty").child(
                    SettingRow::new(app_text!("changes.empty"))
                        .note(app_text!("changes.empty_note"))
                        .wide(true),
                ),
            );
        }
        let selection: Vec<_> = status
            .items
            .iter()
            .copied()
            .filter(|c| !c.conflict)
            .collect();
        let summary = SettingRow::new(app_text!("changes.count", count = status.items.len()))
            .note(app_text!("changes.hint"))
            .wide(true)
            .control(
                Button::new("restore-all")
                    .outline()
                    .label(app_text!("changes.all"))
                    .loading(self.restoring)
                    .disabled(selection.is_empty() || self.restoring)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.confirm(selection.clone(), window, cx);
                    })),
            );
        let mut card = inset(cx).w_full().flex().flex_col().gap_3();
        for (index, &item) in status.items.iter().enumerate() {
            if index != 0 {
                card = card.child(separator(cx));
            }
            card = card.child(self.row(item, cx));
        }
        body.child(summary).child(card)
    }
}
