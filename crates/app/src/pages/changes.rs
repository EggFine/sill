//! Restore specific backups or the set the user confirmed.

use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::changes::{self, Change, Id, Report, ResultKind, State};
use sill_core::context_menu::{self, Presenter, Scope};

use super::{folders, in_background, personalization};
use crate::app_text;

pub struct Status {
    pub items: Vec<Change>,
    pub restart_pending: bool,
    pub errors: Vec<(Option<Id>, String)>,
}

#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn() -> Status,
    pub restore: fn(&[Change]) -> Report,
}

impl Tool {
    pub const WINDOWS: Self = Self {
        read: || {
            let inventory = changes::list();
            let mut errors: Vec<_> = inventory
                .errors
                .into_iter()
                .map(|(id, why)| (Some(id), why))
                .collect();
            let restart_pending = match context_menu::status() {
                Ok(menu) => menu.restart_pending,
                Err(e) => {
                    errors.push((None, format!("{e:#}")));
                    false
                }
            };
            Status {
                items: inventory.items,
                restart_pending,
                errors,
            }
        },
        restore: changes::restore,
    };
}

pub struct ChangesPage {
    tool: Tool,
    status: Option<Status>,
    restoring: bool,
    report: Report,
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
            report: Vec::new(),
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

        let tool = self.tool;
        self.task = Some(in_background(
            window,
            cx,
            move || {
                let report = (!selection.is_empty()).then(|| (tool.restore)(&selection));
                (report, (tool.read)())
            },
            |this, (report, status), _, _| {
                this.restoring = false;
                this.status = Some(status);
                if let Some(report) = report {
                    this.report = report;
                }
            },
        ));
    }

    fn confirm(&self, selection: Vec<Change>, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        Confirm::new(
            app_text!(
                "changes.confirm",
                count = selection.iter().filter(|i| !i.conflict).count()
            ),
            app_text!("changes.restore"),
            app_text!("common.actions.cancel"),
        )
        .detail(app_text!("changes.confirm_note"))
        .ask(window, cx, move |window, cx| {
            let _ = page.update(cx, |this, cx| this.run(selection.clone(), window, cx));
        });
    }

    pub(super) fn label(id: Id) -> SharedString {
        match id {
            Id::Folder(s) => folders::title(s),
            Id::Personal(s) => personalization::title(s),
            Id::Warning => app_text!("page.open_warning.title"),
            Id::Special(s) => app_text!(&format!("special.{}", s.id())),
            Id::Menu(presenter, _) => app_text!(
                "changes.menu",
                component = match presenter {
                    Presenter::V1 => app_text!("context_menu.component.v1"),
                    Presenter::V2 => app_text!("context_menu.component.v2"),
                }
            ),
        }
    }

    fn row(&self, item: Change, cx: &mut Context<Self>) -> SettingRow {
        let label = Self::label(item.id);
        let state = |value: State| app_text!(&format!("state.{}", value.id()));
        let scope = match item.id {
            Id::Menu(_, Scope::Machine) => app_text!("changes.machine"),
            Id::Special(sill_core::special::Feature::Drives) => app_text!("changes.machine"),
            Id::Warning | Id::Special(sill_core::special::Feature::Web) => {
                app_text!("changes.admin")
            }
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
        let Some(status) = &self.status else {
            return body.child(Spinner::new("changes-loading").label(app_text!("reading")));
        };
        if !self.report.is_empty() {
            let mut results = v_flex().id("restore-report").w_full().gap_1().text_sm();
            for (id, result) in &self.report {
                let action = match result {
                    ResultKind::Restored => app_text!("changes.restored"),
                    ResultKind::Skipped => app_text!("changes.skipped"),
                    ResultKind::Declined => app_text!("changes.cancelled"),
                    ResultKind::Failed(why) => app_text!("changes.error", reason = why.as_str()),
                    ResultKind::NotRun => app_text!("changes.not_run"),
                };
                results = results.child(div().child(format!("{} · {action}", Self::label(*id))));
            }
            body = body.child(
                inset(cx)
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        SettingRow::new(app_text!("changes.report"))
                            .wide(true)
                            .control(
                                Button::new("dismiss-report")
                                    .ghost()
                                    .small()
                                    .label(app_text!("changes.dismiss"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.report.clear();
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(results),
            );
        }
        for (index, (id, why)) in status.errors.iter().enumerate() {
            let label = id
                .map(Self::label)
                .unwrap_or_else(|| app_text!("context_menu.restart.label"));
            body = body.child(
                InlineErrorAlert::new(SharedString::from(format!("changes-error-{index}")))
                    .title(app_text!("changes.unreadable", name = label))
                    .detail(why.clone())
                    .on_retry(cx.listener(|this, _, window, cx| this.read(window, cx))),
            );
        }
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
            if !status.errors.is_empty() {
                return body;
            }
            return body.child(
                inset(cx).id("changes-empty").child(
                    SettingRow::new(app_text!("changes.empty"))
                        .note(app_text!("changes.empty_note"))
                        .wide(true),
                ),
            );
        }
        let selection = status.items.clone();
        let summary = SettingRow::new(app_text!("changes.count", count = status.items.len()))
            .note(app_text!("changes.hint"))
            .wide(true)
            .control(
                Button::new("restore-all")
                    .outline()
                    .label(app_text!("changes.all"))
                    .loading(self.restoring)
                    .disabled(selection.iter().all(|i| i.conflict) || self.restoring)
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
