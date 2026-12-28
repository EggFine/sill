//! Stage preferences across groups. Only the review page can start a write.

use std::rc::Rc;

use anyhow::Result;
use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use neo_ui::{Select, SelectOption};
use sill_core::changes::State;
use sill_core::personalization::{self, Access, Applied, Edit, Group, Report, Setting, Status};

use super::in_background;
use crate::app_text;
use sill_core::Outcome;
use sill_core::special::{Feature, Status as Extra};

#[derive(Clone, Copy)]
pub struct Tool {
    pub extra: fn(Feature) -> Result<Extra>,
    pub set_extra: fn(Feature, bool) -> Result<Outcome>,
    pub read: fn(Setting) -> Result<Status>,
    pub apply: fn(&[Edit]) -> Report,
}

impl Tool {
    pub const WINDOWS: Self = Self {
        extra: Feature::status,
        set_extra: Feature::set,
        read: Setting::status,
        apply: personalization::apply,
    };
}

pub fn title(setting: Setting) -> SharedString {
    app_text!(&format!("personal.name.{}", setting.id()))
}

fn value(state: State) -> SharedString {
    app_text!(&format!("state.{}", state.id()))
}

type Options = Rc<[SelectOption<State>]>;

pub struct PersonalizationPage {
    group: Group,
    extra: Option<Result<Extra>>,
    extra_error: Option<SharedString>,
    tool: Tool,
    values: Vec<(Setting, Result<Status>)>,
    pending: Vec<Edit>,
    reviewing: bool,
    applying: bool,
    report: Report,
    options: Vec<(Setting, Options)>,
    chinese: bool,
    task: Option<Task<()>>,
    _activation: Subscription,
}

impl PersonalizationPage {
    pub fn new(group: Group, tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read(window, cx);
            }
        });
        let mut page = Self {
            group,
            extra: None,
            extra_error: None,
            tool,
            values: Vec::new(),
            pending: Vec::new(),
            reviewing: false,
            applying: false,
            report: Vec::new(),
            chinese: neo_i18n::is_zh(),
            options: Vec::new(),
            task: None,
            _activation: activation,
        };
        page.read(window, cx);
        page
    }

    pub fn open_group(&mut self, group: Group, w: &mut Window, cx: &mut Context<Self>) {
        if self.groups().contains(&group) && !self.applying {
            self.group = group;
            self.reviewing = false;
            self.extra = None;
            self.extra_error = None;
            self.read(w, cx);
        }
    }
    pub fn pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.applying {
            self.start(Vec::new(), window, cx);
        }
    }

    fn groups(&self) -> &'static [Group] {
        if Group::QUIET.contains(&self.group) {
            &Group::QUIET
        } else if Group::EXPLORER.contains(&self.group) {
            &Group::EXPLORER
        } else {
            &Group::ALL
        }
    }
    fn settings(&self) -> &'static [Setting] {
        if Group::QUIET.contains(&self.group) {
            &Setting::QUIET
        } else if Group::EXPLORER.contains(&self.group) {
            &Setting::EXPLORER
        } else {
            &Setting::ALL
        }
    }
    fn extra_feature(&self) -> Option<Feature> {
        match self.group {
            Group::SearchContent => Some(Feature::Web),
            Group::Navigation => Some(Feature::Drives),
            Group::Views => Some(Feature::Downloads),
            _ => None,
        }
    }
    fn preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let added = personalization::quiet_preset(self.values.iter().filter_map(|(s, v)| {
            if self.pending.iter().any(|e| e.setting == *s) {
                None
            } else {
                v.as_ref().ok().map(|v| (*s, *v))
            }
        }));
        if added.is_empty() && self.pending.is_empty() {
            Toast::success(app_text!("quiet.empty")).show(window, cx);
            return;
        }
        self.report.clear();
        self.pending.extend(added);
        self.reviewing = true;
        cx.notify();
    }

    fn separate(
        &mut self,
        feature: Feature,
        restore: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.applying {
            return;
        }
        self.applying = true;
        let tool = self.tool;
        self.task = Some(in_background(
            window,
            cx,
            move || (tool.set_extra)(feature, restore),
            |this, out, window, cx| {
                this.extra_error = match out {
                    Ok(Outcome::Set) => None,
                    Ok(Outcome::Declined) => Some(app_text!("declined")),
                    Err(e) => Some(format!("{e:#}").into()),
                };
                this.applying = false;
                this.read(window, cx);
            },
        ));
    }

    fn special_row(&self, feature: Feature, cx: &mut Context<Self>) -> Div {
        let title = app_text!(&format!("special.{}", feature.id()));
        let note = app_text!(&format!("special.{}-note", feature.id()));
        let row = SettingRow::new(title.clone()).wide(true);
        let mut card = inset(cx).w_full().flex().flex_col().gap_2();
        let status = match &self.extra {
            Some(Ok(status)) => *status,
            Some(Err(e)) => return card.child(row.note(format!("{e:#}"))),
            None => return card,
        };
        let restore = status.can_restore();
        let text = match status {
            Extra::Available => note.clone(),
            Extra::Active => format!("{} · {note}", app_text!("special.active")).into(),
            Extra::Managed => app_text!("personal.managed"),
            Extra::Conflict => app_text!("personal.conflict"),
            Extra::Unsupported => app_text!("personal.unsupported"),
            Extra::OpenDownloads | Extra::ReopenDownloads => app_text!("special.open_downloads"),
            Extra::Ungrouped => app_text!("special.ungrouped"),
            Extra::Interrupted => app_text!("special.interrupted"),
        };
        if let Some(e) = &self.extra_error {
            card = card.child(div().text_sm().child(e.clone()));
        }
        if !restore && status != Extra::Available {
            let mut row = row.note(text);
            if feature == Feature::Downloads {
                row = row.control(
                    Button::new("special-refresh")
                        .small()
                        .outline()
                        .label(app_text!("profiles.refresh"))
                        .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
                );
            }
            return card.child(row);
        }
        card.child(
            row.note(text).control(
                Button::new("special-action")
                    .small()
                    .outline()
                    .label(if restore {
                        app_text!("special.restore")
                    } else {
                        app_text!("special.hide")
                    })
                    .disabled(self.applying)
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let view = cx.weak_entity();
                        let label = if restore {
                            app_text!("special.undo", name = title.as_ref())
                        } else {
                            app_text!("special.confirm", name = title.as_ref())
                        };
                        Confirm::new(
                            label,
                            app_text!("special.confirm_apply"),
                            app_text!("common.actions.cancel"),
                        )
                        .detail(note.clone())
                        .ask(window, cx, move |window, cx| {
                            let _ =
                                view.update(cx, |v, cx| v.separate(feature, restore, window, cx));
                        });
                    })),
            ),
        )
    }

    fn start(&mut self, edits: Vec<Edit>, window: &mut Window, cx: &mut Context<Self>) {
        let tool = self.tool;
        let settings = self.settings();
        let feature = self.extra_feature();
        self.applying = !edits.is_empty();
        self.task = Some(in_background(
            window,
            cx,
            move || {
                let report = (!edits.is_empty()).then(|| (tool.apply)(&edits));
                let values = settings
                    .iter()
                    .copied()
                    .map(|s| (s, (tool.read)(s)))
                    .collect::<Vec<_>>();
                (report, values, feature.map(tool.extra))
            },
            |this, (report, values, extra), window, cx| {
                this.extra = extra;
                this.values = values;
                this.applying = false;
                if let Some(report) = report {
                    this.pending.retain(|edit| {
                        !report
                            .iter()
                            .any(|(s, r)| *s == edit.setting && *r == Applied::Done)
                    });
                    this.reviewing = this.pending();
                    if this.reviewing {
                        this.report = report;
                    } else {
                        Toast::success(app_text!("personal.applied", count = report.len()))
                            .show(window, cx);
                        this.report.clear();
                    }
                }
            },
        ));
    }

    fn stage(&mut self, setting: Setting, before: State, after: State, cx: &mut Context<Self>) {
        if self.applying {
            return;
        }
        self.pending.retain(|e| e.setting != setting);
        if before != after {
            self.pending.push(Edit {
                setting,
                before,
                after,
            });
        }
        self.report.clear();
        cx.notify();
    }

    fn stale(&self, edit: &Edit) -> bool {
        !self.values.iter().any(|(s, v)| {
            *s == edit.setting
                && v.as_ref().is_ok_and(|status| {
                    status.access == Access::Ready && status.value == edit.before
                })
        })
    }

    fn options(&mut self, setting: Setting) -> Options {
        if self.chinese != neo_i18n::is_zh() {
            self.options.clear();
            self.chinese = neo_i18n::is_zh();
        }
        if let Some((_, options)) = self.options.iter().find(|(s, _)| *s == setting) {
            return options.clone();
        }
        let options: Options = setting
            .options()
            .iter()
            .map(|&v| SelectOption::new(v, value(v)))
            .collect();
        self.options.push((setting, options.clone()));
        options
    }

    fn row(&mut self, setting: Setting, status: Status, cx: &mut Context<Self>) -> SettingRow {
        let label = title(setting);
        let mut row = SettingRow::new(label.clone()).wide(true).items_center();
        match status.access {
            Access::Ready => {}
            Access::Managed => return row.note(app_text!("personal.managed")),
            Access::IconsHidden => return row.note(app_text!("personal.icons_hidden")),
            Access::Unsupported => return row.note(app_text!("personal.unsupported")),
            Access::Conflict => return row.note(app_text!("personal.conflict")),
        }
        let before = status.value;
        let mut selected = before;
        if let Some(edit) = self.pending.iter().find(|e| e.setting == setting) {
            selected = edit.after;
            row = row.note(if self.stale(edit) {
                app_text!("personal.changed")
            } else {
                format!("{} → {}", value(before), value(selected)).into()
            });
        }
        if matches!(before, State::On | State::Off) {
            row.control(
                Switch::new(setting.id())
                    .checked(selected == State::On)
                    .accessibility_label(label)
                    .disabled(self.applying)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.stage(setting, before, State::switch(Some(*on)), cx);
                    })),
            )
        } else {
            row.control(
                Select::new(setting.id(), self.options(setting))
                    .selected((selected != State::Inherited).then_some(selected))
                    .placeholder(value(State::Inherited))
                    .accessibility_label(label)
                    .disabled(self.applying)
                    .on_change(cx.listener(move |this, v: &State, _, cx| {
                        this.stage(setting, before, *v, cx);
                    }))
                    .w(rems(10.5)),
            )
        }
    }

    fn review(&self, cx: &mut Context<Self>) -> Div {
        let stale = self.pending.iter().any(|e| self.stale(e));
        let mut panel = v_flex()
            .w_full()
            .gap_3()
            .child(div().font_semibold().child(app_text!("personal.review")))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(if stale {
                        app_text!("personal.stale")
                    } else {
                        app_text!("personal.notice")
                    }),
            );
        if !self.report.is_empty() {
            let done = self
                .report
                .iter()
                .filter(|(_, r)| *r == Applied::Done)
                .count();
            let failed = self
                .report
                .iter()
                .filter(|(_, r)| matches!(r, Applied::Failed(_)))
                .count();
            let rest = self.report.len() - done - failed;
            let mut report = v_flex().gap_1().text_sm().child(app_text!(
                "personal.partial",
                done = done,
                failed = failed,
                rest = rest
            ));
            for (setting, result) in &self.report {
                let text = match result {
                    Applied::Done => app_text!("personal.done"),
                    Applied::Failed(why) => app_text!("changes.error", reason = why.as_str()),
                    Applied::NotRun => app_text!("changes.not_run"),
                };
                report = report.child(div().child(format!("{} · {text}", title(*setting))));
            }
            panel = panel.child(inset(cx).child(report));
        }
        let mut card = inset(cx).w_full().flex().flex_col().gap_2();
        for (i, edit) in self.pending.iter().enumerate() {
            if i > 0 {
                card = card.child(separator(cx));
            }
            let setting = edit.setting;
            let mut note = format!("{} → {}", value(edit.before), value(edit.after));
            if self.stale(edit) {
                note.push_str(" · ");
                note.push_str(&app_text!("personal.changed"));
            }
            card = card.child(
                SettingRow::new(title(setting))
                    .wide(true)
                    .items_center()
                    .note(note)
                    .control(
                        Button::new(SharedString::from(format!("remove-{}", setting.id())))
                            .ghost()
                            .small()
                            .label(app_text!("personal.remove"))
                            .disabled(self.applying)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending.retain(|item| item.setting != setting);
                                this.reviewing = this.pending();
                                this.report.clear();
                                cx.notify();
                            })),
                    ),
            );
        }
        panel.child(card)
    }
    /// Kept outside the scrolling content so the primary action remains
    /// reachable even with a long review or a small window.
    pub fn actions(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.pending() {
            return None;
        }
        let actions = if self.reviewing {
            let stale = self.pending.iter().any(|edit| self.stale(edit));
            h_flex()
                .justify_end()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("personal-back")
                        .outline()
                        .label(app_text!("personal.back"))
                        .disabled(self.applying)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reviewing = false;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("personal-apply")
                        .primary()
                        .label(app_text!("personal.apply", count = self.pending.len()))
                        .disabled(stale || self.applying)
                        .loading(self.applying)
                        .on_click(cx.listener(|this, _, window, cx| {
                            if !this.applying && !this.pending.iter().any(|e| this.stale(e)) {
                                this.start(this.pending.clone(), window, cx);
                            }
                        })),
                )
        } else {
            h_flex()
                .gap_2()
                .justify_end()
                .flex_wrap()
                .child(
                    Button::new("personal-discard")
                        .ghost()
                        .label(app_text!("personal.discard"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pending.clear();
                            this.report.clear();
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("personal-review")
                        .primary()
                        .label(app_text!("personal.pending", count = self.pending.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.reviewing = true;
                            cx.notify();
                        })),
                )
        };
        Some(actions)
    }
}

impl Render for PersonalizationPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.reviewing {
            return self.review(cx);
        }
        let mut tabs = Segmented::new("personal-groups").trough().small();
        for (index, group) in self.groups().iter().enumerate() {
            tabs = tabs.child(app_text!(&format!("personal.group.{}", group.id())));
            if self.group == *group {
                tabs = tabs.selected_index(index);
            }
        }
        let mut body = v_flex()
            .w_full()
            .gap_3()
            .child(tabs.on_click(cx.listener(|this, ix: &usize, window, cx| {
                if this.applying {
                    return;
                }
                this.group = this.groups()[*ix];
                this.extra = None;
                this.extra_error = None;
                this.read(window, cx);
                cx.notify();
            })))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!(&format!("personal.guide.{}", self.group.id()))),
            );
        if self.values.is_empty() {
            return body.child(Spinner::new("personal-loading").label(app_text!("reading")));
        }
        let group = self.group;
        if Group::QUIET.contains(&group) {
            body = body.child(
                inset(cx).child(
                    SettingRow::new(app_text!("quiet.preview"))
                        .wide(true)
                        .control(
                            Button::new("quiet-preset")
                                .outline()
                                .small()
                                .label(app_text!("quiet.preset"))
                                .disabled(self.applying)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.preset(window, cx)),
                                ),
                        ),
                ),
            );
        }
        let mut card = inset(cx).w_full().flex().flex_col().gap_2();
        for (i, s) in self
            .settings()
            .iter()
            .copied()
            .filter(|s| s.group() == group)
            .enumerate()
        {
            if i > 0 {
                card = card.child(separator(cx));
            }
            let Some((_, value)) = self.values.iter().find(|(setting, _)| *setting == s) else {
                continue;
            };
            match value {
                Ok(status) => card = card.child(self.row(s, *status, cx)),
                Err(e) => {
                    card = card.child(
                        InlineErrorAlert::new(s.id())
                            .title(title(s))
                            .detail(format!("{} · {e:#}", app_text!("personal.read_error")))
                            .on_retry(cx.listener(|this, _, window, cx| this.read(window, cx))),
                    )
                }
            }
        }
        body = body.child(card);
        if let Some(feature) = self.extra_feature() {
            body = body.child(self.special_row(feature, cx));
        }
        body
    }
}
