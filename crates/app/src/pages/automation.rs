//! Observe connected devices only after opt-in. Suggestions always lead to a review.
use super::in_background;
use crate::app_text;
use anyhow::Result;
use gpui_kit::*;
use neo_ui::{prelude::*, settings::SettingRow};
use sill_core::automation::{self, Action as Change, Match, Panel, Source, Watcher};
use std::time::Duration;

#[derive(Clone, Copy)]
pub struct Tool {
    pub enabled: fn() -> Result<bool>,
    pub read: fn() -> Result<Panel>,
    pub save: fn(&Panel, Change) -> Result<()>,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        enabled: automation::enabled,
        read: automation::scan,
        save: automation::save,
    };
}
fn dock_label(event: automation::DockEvent) -> SharedString {
    match event {
        automation::DockEvent::Removed => app_text!("studio.detached"),
        automation::DockEvent::Added => app_text!("studio.reconnect"),
        automation::DockEvent::Swapped => app_text!("studio.change"),
    }
}
pub enum Notice {
    Dock(SharedString),
    Layouts(bool),
    Suggested(String),
    Review(String),
    Scenes,
}
pub struct AutomationPage {
    condition: Option<Entity<gpui_kit::base::input::InputState>>,
    tool: Tool,
    data: Panel,
    dock: automation::DockWatcher,
    changed: Option<automation::DockEvent>,
    watcher: Watcher,
    busy: bool,
    requested: bool,
    error: Option<SharedString>,
    task: Option<Task<()>>,
    timer: Option<Task<()>>,
    dismissed: Option<String>,
}
impl EventEmitter<Notice> for AutomationPage {}
fn label(source: Source) -> SharedString {
    match source {
        Source::Screens => app_text!("automation.displays"),
        Source::Outputs => app_text!("automation.audio"),
        Source::Both => app_text!("automation.both"),
    }
}
fn names(list: &Option<Vec<(String, String)>>, displays: bool) -> SharedString {
    match list {
        None => app_text!("automation.unknown"),
        Some(items) if items.is_empty() => app_text!("automation.none"),
        Some(items) => items
            .iter()
            .map(|(_, n)| {
                if displays {
                    super::layouts::display_label(n).to_string()
                } else {
                    n.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" · ")
            .into(),
    }
}
impl AutomationPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            condition: None,
            tool,
            data: Panel::default(),
            dock: Default::default(),
            changed: None,
            watcher: Watcher::default(),
            busy: false,
            requested: false,
            error: None,
            task: None,
            timer: None,
            dismissed: None,
        }
    }
    pub fn has_alert(&self) -> bool {
        self.changed.is_some() || self.suggestion().is_some()
    }
    pub fn suggestion(&self) -> Option<&str> {
        self.watcher.suggestion()
    }
    pub fn init(&mut self, visible: bool, w: &mut Window, cx: &mut Context<Self>) {
        if visible {
            self.read(w, cx);
            return;
        }
        let enabled = self.tool.enabled;
        self.busy = true;
        self.task = Some(in_background(w, cx, enabled, |this, status, w, cx| {
            this.busy = false;
            if status.unwrap_or(false) || this.requested {
                this.read(w, cx);
            }
        }));
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            self.requested = true;
            return;
        }
        self.condition
            .get_or_insert_with(|| cx.new(|cx| gpui_kit::base::input::InputState::new(w, cx)));
        self.run(None, w, cx);
    }
    fn schedule(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.timer = None;
        if self.data.enabled() {
            self.timer = Some(cx.spawn_in(w, async move |view, cx| {
                cx.background_executor().timer(Duration::from_secs(8)).await;
                let _ = view.update_in(cx, |this, w, cx| this.read(w, cx));
            }));
        }
    }
    fn run(&mut self, change: Option<Change>, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.timer = None;
        self.requested = false;
        self.busy = true;
        self.error = None;
        let tool = self.tool;
        let shown = self.data.clone();
        let edit = change.is_some();
        self.task = Some(in_background(
            w,
            cx,
            move || {
                let result = change.map(|action| (tool.save)(&shown, action)).transpose();
                (result, (tool.read)())
            },
            move |this, (result, data), w, cx| {
                this.busy = false;
                if let Err(e) = result {
                    this.error = Some(format!("{e:#}").into());
                }
                match data {
                    Ok(data) => {
                        if edit
                            || !data.enabled()
                            || this.data.rules() != data.rules()
                            || this.data.triggers != data.triggers
                        {
                            this.watcher = Watcher::default();
                            this.dismissed = None;
                        }
                        if !data.enabled() {
                            this.dock = Default::default();
                            this.changed = None;
                        } else if let Some(event) = this.dock.next_event(&data.devices) {
                            this.changed = Some(event);
                            cx.emit(Notice::Dock(dock_label(event)));
                        }
                        this.data = data;
                        if this.data.enabled()
                            && this.watcher.observe(this.data.recommendation())
                            && let Some(name) = this.suggestion()
                        {
                            cx.emit(Notice::Suggested(name.to_owned()));
                        }
                    }
                    Err(e) => {
                        this.error = Some(format!("{e:#}").into());
                        this.watcher = Watcher::default();
                    }
                }
                if this.requested {
                    this.read(w, cx);
                } else {
                    this.schedule(w, cx);
                }
            },
        ));
    }
    fn trigger(&self, i: usize, scene: Option<String>, cx: &mut Context<Self>) -> Button {
        let label = scene.as_ref().map_or_else(
            || app_text!("automation.remove"),
            |name| app_text!("schedule.bind", name = name.clone()),
        );
        let id = if scene.is_some() {
            "rule-add"
        } else {
            "rule-delete"
        };
        Button::new((id, i))
            .small()
            .outline()
            .label(label.clone())
            .disabled(self.busy)
            .on_click(cx.listener(move |this, _, w, cx| {
                let (action, title, detail) = if let Some(name) = &scene {
                    let Some(field) = &this.condition else { return };
                    let raw = field.read(cx).value().to_string();
                    let Ok(cond) = automation::Condition::parse(&raw) else {
                        this.error = Some(app_text!("schedule.invalid"));
                        cx.notify();
                        return;
                    };
                    (
                        Change::Add(name.clone(), raw),
                        app_text!("schedule.confirm"),
                        format!("{} → {}", cond.label(), name),
                    )
                } else {
                    let Some(t) = this.data.triggers.get(i) else {
                        return;
                    };
                    (
                        Change::Drop(i),
                        app_text!("schedule.remove"),
                        format!("{} → {}", t.condition.label(), t.scene),
                    )
                };
                let view = cx.weak_entity();
                let shown = this.data.clone();
                Confirm::new(title, label.clone(), app_text!("common.actions.cancel"))
                    .detail(detail)
                    .ask(w, cx, move |w, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if this.data.triggers == shown.triggers
                                && this.data.scenes == shown.scenes
                                && !this.busy
                            {
                                this.run(Some(action.clone()), w, cx);
                            } else {
                                this.error = Some(app_text!("automation.error"));
                                cx.notify();
                            }
                        });
                    });
            }))
    }
    fn change_button(
        &self,
        id: String,
        change: Change,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (text, detail, enabled) = match &change {
            Change::Bind(name, source) => (
                label(*source),
                app_text!("automation.replace", name = name.clone()),
                self.data.devices.supports(*source),
            ),
            Change::Remove(name) => (
                app_text!("automation.remove"),
                app_text!("automation.remove_note", name = name.clone()),
                true,
            ),
            Change::Enable(_) | Change::Add(..) | Change::Drop(_) => unreachable!(),
        };
        Button::new(SharedString::from(id))
            .small()
            .outline()
            .label(text)
            .disabled(!enabled || self.busy)
            .on_click(cx.listener(move |this, _, w, cx| {
                let view = cx.weak_entity();
                let change = change.clone();
                let (title, info, button) = match &change {
                    Change::Bind(_, source) => {
                        let devices = &this.data.devices;
                        let values = match source {
                            Source::Screens => names(&devices.screens, true),
                            Source::Outputs => names(&devices.outputs, false),
                            Source::Both => format!(
                                "{}\n{}",
                                names(&devices.screens, true),
                                names(&devices.outputs, false)
                            )
                            .into(),
                        };
                        (detail.clone(), values, app_text!("automation.confirm"))
                    }
                    _ => (
                        app_text!("automation.remove"),
                        detail.clone(),
                        app_text!("automation.remove"),
                    ),
                };
                let confirmed = this.data.clone();
                Confirm::new(title, button, app_text!("common.actions.cancel"))
                    .detail(info)
                    .ask(w, cx, move |w, cx| {
                        let _ = view.update(cx, |this, cx| {
                            if this.data.devices == confirmed.devices
                                && this.data.rules() == confirmed.rules()
                                && this.data.scenes == confirmed.scenes
                                && !this.busy
                            {
                                this.run(Some(change.clone()), w, cx);
                            } else {
                                this.error = Some(app_text!("automation.error"));
                                cx.notify();
                            }
                        });
                    });
            }))
    }
}
impl Render for AutomationPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_3().child(
            inset(cx).child(
                SettingRow::new(app_text!("automation.toggle"))
                    .wide(true)
                    .note(app_text!("automation.hint"))
                    .control(
                        Switch::new("suggestions-toggle")
                            .checked(self.data.enabled())
                            .disabled(self.busy)
                            .accessibility_label(app_text!("automation.toggle"))
                            .on_click(cx.listener(|this, v: &bool, w, cx| {
                                this.run(Some(Change::Enable(*v)), w, cx)
                            })),
                    ),
            ),
        );
        if let Some(event) = self.changed {
            body = body.child(
                inset(cx).child(
                    SettingRow::new(dock_label(event)).wide(true).control(
                        Button::new("review-dock")
                            .small()
                            .outline()
                            .label(app_text!("studio.go"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.changed = None;
                                cx.emit(Notice::Layouts(event == automation::DockEvent::Removed));
                                cx.notify();
                            })),
                    ),
                ),
            );
        }
        if let Some(e) = &self.error {
            body = body.child(
                inset(cx).child(SettingRow::new(app_text!("automation.error")).note(e.clone())),
            );
        }
        if self.data.enabled() {
            if let Some(name) = self.suggestion().map(str::to_owned) {
                let title = app_text!("automation.suggest", name = name.clone());
                body = body.child(
                    inset(cx)
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().font_semibold().child(title))
                        .child(
                            h_flex()
                                .gap_2()
                                .flex_wrap()
                                .child(
                                    Button::new("suggestion-review")
                                        .small()
                                        .primary()
                                        .label(app_text!("scenes.switch"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.suggestion() == Some(name.as_str()) {
                                                this.dismissed = Some(name.clone());
                                                this.watcher.dismiss();
                                                cx.emit(Notice::Review(name.clone()));
                                                cx.notify();
                                            }
                                        })),
                                )
                                .child(
                                    Button::new("suggestion-dismiss")
                                        .small()
                                        .outline()
                                        .label(app_text!("automation.dismiss"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.dismissed = this.suggestion().map(str::to_owned);
                                            this.watcher.dismiss();
                                            cx.notify();
                                        })),
                                ),
                        ),
                );
            } else {
                let message = match self.data.recommendation() {
                    Match::None => app_text!("automation.no_match"),
                    Match::Conflict => app_text!("automation.conflict"),
                    Match::Unavailable => app_text!("automation.unavailable"),
                    Match::One(n) if self.dismissed.as_deref() == Some(n.as_str()) => {
                        app_text!("automation.dismissed")
                    }
                    Match::One(_) => app_text!("automation.stable"),
                };
                body = body.child(div().text_sm().child(message));
            }
        }
        body = body
            .child(
                h_flex()
                    .justify_between()
                    .child(div().font_semibold().child(app_text!("automation.current")))
                    .child(
                        Button::new("suggestions-refresh")
                            .small()
                            .outline()
                            .disabled(self.busy)
                            .label(app_text!("profiles.refresh"))
                            .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
                    ),
            )
            .child(
                inset(cx)
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        SettingRow::new(label(Source::Screens))
                            .note(names(&self.data.devices.screens, true)),
                    )
                    .child(separator(cx))
                    .child(
                        SettingRow::new(label(Source::Outputs))
                            .note(names(&self.data.devices.outputs, false)),
                    ),
            );
        if !self.data.rules().is_empty() {
            body = body.child(div().font_semibold().child(app_text!("automation.rules")));
            for (i, r) in self.data.rules().iter().enumerate() {
                body = body.child(
                    inset(cx).child(
                        SettingRow::new(r.name.clone())
                            .wide(true)
                            .note(if self.data.exists(r) {
                                label(r.source)
                            } else {
                                app_text!("automation.missing")
                            })
                            .control(self.change_button(
                                format!("remove-rule-{i}"),
                                Change::Remove(r.name.clone()),
                                cx,
                            )),
                    ),
                );
            }
        }
        for (i, t) in self.data.triggers.iter().enumerate() {
            let note = if self.data.current(t) {
                t.condition.label().into()
            } else {
                app_text!("automation.missing")
            };
            body = body.child(
                inset(cx).child(
                    SettingRow::new(t.scene.clone())
                        .wide(true)
                        .note(note)
                        .control(self.trigger(i, None, cx)),
                ),
            );
        }
        if self.data.scenes.is_empty() {
            return body.child(
                inset(cx).child(
                    SettingRow::new(app_text!("automation.first"))
                        .wide(true)
                        .control(
                            Button::new("suggestions-scenes")
                                .small()
                                .outline()
                                .label(app_text!("page.scenes.title"))
                                .on_click(cx.listener(|_, _, _, cx| cx.emit(Notice::Scenes))),
                        ),
                ),
            );
        }
        if let Some(field) = &self.condition {
            let mut actions = h_flex().flex_wrap().gap_1();
            for (i, (name, _)) in self.data.scenes.iter().enumerate() {
                actions = actions.child(self.trigger(i, Some(name.clone()), cx));
            }
            body = body.child(
                inset(cx).child(
                    v_flex()
                        .gap_2()
                        .child(div().font_semibold().child(app_text!("schedule.title")))
                        .child(div().text_sm().child(app_text!("schedule.hint")))
                        .child(
                            neo_ui::Input::new(field)
                                .w_full()
                                .accessibility_label(app_text!("schedule.title")),
                        )
                        .child(actions),
                ),
            );
        }
        body = body
            .child(
                div()
                    .font_semibold()
                    .child(app_text!("automation.condition")),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("automation.rule_hint")),
            );
        for (i, (name, _)) in self.data.scenes.iter().enumerate() {
            let mut buttons = h_flex().gap_1().flex_wrap();
            for source in [Source::Screens, Source::Outputs, Source::Both] {
                buttons = buttons.child(self.change_button(
                    format!("rule-{i}-{source:?}"),
                    Change::Bind(name.clone(), source),
                    cx,
                ));
            }
            body = body
                .child(inset(cx).child(SettingRow::new(name.clone()).wide(true).control(buttons)));
        }
        body
    }
}
