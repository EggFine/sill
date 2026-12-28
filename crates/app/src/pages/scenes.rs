//! Scene capture and explicit review. All system access runs on a worker.
use super::in_background;
use crate::app_text;
use anyhow::Result;
use gpui_kit::{base::input::InputState, *};
use neo_ui::{Checkbox, Input, prelude::*, settings::SettingRow};
use sill_core::scenes::{self, Action as Change, Panel, Parts, Scene, Step};

#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn() -> Result<Panel>,
    pub apply: fn(&Panel, Change) -> Result<()>,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        read: scenes::scan,
        apply: scenes::apply,
    };
}

pub struct ScenesPage {
    tool: Tool,
    data: Panel,
    name: Option<Entity<InputState>>,
    parts: Parts,
    review: Option<Change>,
    requested: Option<String>,
    busy: bool,
    error: Option<SharedString>,
    done: bool,
    task: Option<Task<()>>,
}
fn percent(bits: u32) -> String {
    format!("{:.0}%", f32::from_bits(bits) * 100.)
}
fn theme(t: Option<bool>) -> SharedString {
    match t {
        Some(true) => app_text!("state.light"),
        Some(false) => app_text!("state.dark"),
        None => app_text!("scenes.inherited"),
    }
}
fn summary(p: &Panel, s: &Scene) -> SharedString {
    let a = s
        .output
        .as_ref()
        .map(|d| {
            p.output_name(&d.media)
                .map(SharedString::from)
                .unwrap_or_else(|| app_text!("scenes.unavailable"))
        })
        .unwrap_or_else(|| "—".into());
    app_text!(
        "scenes.summary",
        n = s.windows.len(),
        a = a.to_string(),
        v = s.level.map(percent).unwrap_or_else(|| "—".into()),
        t = s.themes.iter().flatten().count()
    )
}
fn describe(p: &Panel, step: &Step) -> String {
    match step {
        Step::Position(m) => format!(
            "{} → ({}, {}) {} × {}",
            m.before.title, m.after.x, m.after.y, m.after.w, m.after.h
        ),
        Step::Output(a, b) => {
            let names = |d: &sill_core::audio::Defaults| {
                let id = |key: &str| p.output_name(key).unwrap_or("—").to_owned();
                if d.media == d.console {
                    id(&d.media)
                } else {
                    format!("{} / {}", id(&d.console), id(&d.media))
                }
            };
            format!(
                "{} · {} → {}",
                app_text!("scenes.outputs"),
                names(a),
                names(b)
            )
        }
        Step::Volume(_, a, b) => format!(
            "{} · {} → {}",
            app_text!("scenes.volume"),
            percent(*a),
            percent(*b)
        ),
        Step::Theme(i, a, b) => format!(
            "{} · {} → {}",
            if *i == 0 {
                app_text!("personal.name.system-theme")
            } else {
                app_text!("personal.name.apps-theme")
            },
            theme(*a),
            theme(*b)
        ),
    }
}
impl ScenesPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            data: Panel::default(),
            name: None,
            parts: Parts::ALL,
            review: None,
            requested: None,
            busy: false,
            error: None,
            done: false,
            task: None,
        }
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.name
            .get_or_insert_with(|| cx.new(|cx| InputState::new(w, cx)));
        self.start(None, w, cx);
    }
    pub fn review_scene(&mut self, name: String, w: &mut Window, cx: &mut Context<Self>) {
        self.requested = Some(name);
        self.read(w, cx);
    }
    fn start(&mut self, change: Option<Change>, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let data = self.data.clone();
        let save = matches!(change, Some(Change::Save(..)));
        let tool = self.tool;
        self.busy = true;
        self.error = None;
        self.review = None;
        self.done = false;
        self.task = Some(in_background(
            w,
            cx,
            move || {
                let result = change.map(|a| (tool.apply)(&data, a)).transpose();
                (result, (tool.read)())
            },
            move |this, (result, read), w, cx| {
                this.busy = false;
                match result {
                    Ok(Some(())) => {
                        this.done = true;
                        if save && let Some(name) = &this.name {
                            name.update(cx, |input, cx| input.set_value("", w, cx));
                        }
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                    _ => {}
                }
                let requested = this.requested.take();
                match read {
                    Ok(p) => {
                        this.data = p;
                        if let Some(name) =
                            requested.filter(|name| this.data.saved.iter().any(|s| s.name == *name))
                        {
                            this.review = Some(Change::Switch(name, false));
                        }
                    }
                    Err(e) => {
                        this.data = Panel::default();
                        this.error = Some(format!("{e:#}").into());
                    }
                }
            },
        ));
    }
    fn confirm(
        &self,
        change: Change,
        title: SharedString,
        button: SharedString,
        detail: SharedString,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = cx.weak_entity();
        Confirm::new(title, button, app_text!("common.actions.cancel"))
            .detail(detail)
            .ask(w, cx, move |w, cx| {
                let _ = view.update(cx, |this, cx| this.start(Some(change.clone()), w, cx));
            });
    }
    fn button(
        &self,
        id: String,
        title: SharedString,
        change: Change,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        Button::new(SharedString::from(id))
            .small()
            .outline()
            .label(title)
            .disabled(self.busy)
            .on_click(cx.listener(move |this, _, w, cx| match &change {
                Change::Delete(name) => this.confirm(
                    change.clone(),
                    app_text!("scenes.delete"),
                    app_text!("scenes.delete"),
                    app_text!("scenes.remove", name = name.clone()),
                    w,
                    cx,
                ),
                Change::Forget => this.confirm(
                    change.clone(),
                    app_text!("scenes.forget"),
                    app_text!("scenes.forget"),
                    app_text!("scenes.forget_note"),
                    w,
                    cx,
                ),
                _ => {
                    this.review = Some(change.clone());
                    this.error = None;
                    this.done = false;
                    cx.notify();
                }
            }))
    }
}
impl Render for ScenesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_3();
        if let Some(e) = &self.error {
            body = body.child(
                inset(cx).child(SettingRow::new(app_text!("scenes.failed")).note(e.clone())),
            );
        }
        if self.busy {
            return body.child(div().text_sm().child(app_text!("reading")));
        }
        if self.done {
            body = body.child(div().text_sm().child(app_text!("scenes.done")));
        }
        if !self.data.errors.is_empty() {
            body = body.child(div().text_sm().child(app_text!("scenes.limited")));
        }
        if let Some(change) = self.review.clone() {
            let undo = change == Change::Undo;
            let name = if let Change::Switch(name, _) = &change {
                SharedString::from(name.clone())
            } else {
                app_text!("scenes.undo")
            };
            let plan = self.data.preview(&change).unwrap_or_default();
            let warn=plan.steps.iter().any(|s|matches!(s,Step::Position(m) if !m.after.visible(&self.data.layout.desktop.screens)));
            let label = if undo {
                app_text!("scenes.undo")
            } else {
                app_text!("scenes.apply")
            };
            body = body
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("scene-back")
                                .small()
                                .outline()
                                .label(app_text!("scenes.cancel"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.review = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("scene-apply")
                                .small()
                                .primary()
                                .label(label.clone())
                                .disabled(plan.steps.is_empty())
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    if warn {
                                        this.confirm(
                                            change.clone(),
                                            label.clone(),
                                            label.clone(),
                                            app_text!("scenes.warning"),
                                            w,
                                            cx,
                                        );
                                    } else {
                                        this.start(Some(change.clone()), w, cx);
                                    }
                                })),
                        ),
                )
                .child(inset(cx).child(SettingRow::new(name).note(app_text!(
                    "scenes.preview",
                    count = plan.steps.len(),
                    skip = plan.skipped
                ))))
                .child(div().text_sm().child(if plan.steps.is_empty() {
                    app_text!("scenes.same")
                } else {
                    app_text!("scenes.skip")
                }));
            for item in &plan.steps {
                body =
                    body.child(inset(cx).child(div().text_sm().child(describe(&self.data, item))));
            }
            return body;
        }
        let mut tools = h_flex().flex_wrap().gap_2().child(
            Button::new("scene-refresh")
                .small()
                .outline()
                .label(app_text!("profiles.refresh"))
                .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
        );
        if self.data.has_undo() {
            tools = tools
                .child(self.button(
                    "scene-undo".into(),
                    app_text!("scenes.undo"),
                    Change::Undo,
                    cx,
                ))
                .child(self.button(
                    "scene-forget".into(),
                    app_text!("scenes.forget"),
                    Change::Forget,
                    cx,
                ));
        }
        body = body.child(tools);
        for (i, s) in self.data.saved.iter().enumerate() {
            let mut controls = h_flex().gap_1().flex_wrap().child(self.button(
                format!("scene-use-{i}"),
                app_text!("scenes.switch"),
                Change::Switch(s.name.clone(), false),
                cx,
            ));
            if !s.windows.is_empty() {
                controls = controls.child(self.button(
                    format!("scene-layout-{i}"),
                    app_text!("scenes.only"),
                    Change::Switch(s.name.clone(), true),
                    cx,
                ));
            }
            controls = controls.child(self.button(
                format!("scene-delete-{i}"),
                app_text!("scenes.delete"),
                Change::Delete(s.name.clone()),
                cx,
            ));
            body = body.child(
                inset(cx)
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(SettingRow::new(s.name.clone()).note(summary(&self.data, s)))
                    .child(controls),
            );
        }
        if self.data.saved.is_empty() {
            body = body.child(div().text_sm().child(app_text!("scenes.empty")));
        }
        let Some(name) = &self.name else {
            return body;
        };
        let mut checks = h_flex().gap_3().flex_wrap();
        let available = self.data.available_parts();
        let mut any = false;
        for (i, (label, on, enabled)) in [
            (
                app_text!("scenes.windows"),
                self.parts.windows,
                available.windows,
            ),
            (
                app_text!("scenes.outputs"),
                self.parts.output,
                available.output,
            ),
            (
                app_text!("scenes.volume"),
                self.parts.level,
                available.level && self.parts.output,
            ),
            (
                app_text!("scenes.themes"),
                self.parts.themes,
                available.themes,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            any |= on && enabled;
            checks = checks.child(
                Checkbox::new(SharedString::from(format!("part-{i}")))
                    .checked(on && enabled)
                    .disabled(!enabled)
                    .label(label)
                    .on_click(cx.listener(move |this, value: &bool, _, cx| {
                        match i {
                            0 => this.parts.windows = *value,
                            1 => this.parts.output = *value,
                            2 => this.parts.level = *value,
                            _ => this.parts.themes = *value,
                        }
                        cx.notify();
                    })),
            );
        }
        body.child(
            inset(cx)
                .w_full()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    SettingRow::new(app_text!("scenes.name"))
                        .note(app_text!("scenes.hint"))
                        .wide(true)
                        .control(
                            Input::new(name)
                                .accessibility_label(app_text!("scenes.name"))
                                .w(rems(11.)),
                        ),
                )
                .child(checks)
                .when(!any, |d| {
                    d.child(div().text_sm().child(app_text!("scenes.select")))
                })
                .child(
                    h_flex().child(
                        Button::new("scene-save")
                            .disabled(!any)
                            .small()
                            .primary()
                            .label(app_text!("scenes.save"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                let Some(input) = &this.name else {
                                    return;
                                };
                                let name = input.read(cx).value().trim().to_owned();
                                match this.data.capture(&name, this.parts) {
                                    Ok(s) => this.confirm(
                                        Change::Save(name.clone(), this.parts),
                                        name.into(),
                                        app_text!("scenes.save"),
                                        summary(&this.data, &s),
                                        w,
                                        cx,
                                    ),
                                    Err(e) => {
                                        this.error = Some(e.to_string().into());
                                        cx.notify();
                                    }
                                }
                            })),
                    ),
                ),
        )
    }
}
