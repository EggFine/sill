//! Preview window placement before moving anything.
use super::in_background;
use crate::app_text;
use anyhow::Result;
use gpui_kit::*;
use neo_ui::Checkbox;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::layouts::{self, Action as Change, Panel};

#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn() -> Result<Panel>,
    pub apply: fn(&Panel, Change, &[usize]) -> Result<()>,
    pub settings: fn(&mut App),
}
impl Tool {
    pub const WINDOWS: Self = Self {
        read: layouts::scan,
        apply: layouts::apply_selected,
        settings: |cx| cx.open_url("ms-settings:display"),
    };
}

/// The primary screen sorts first, so the list index can differ from
/// the number Windows shows on the physical display.
pub(super) fn display_label(id: &str) -> SharedString {
    match id
        .strip_prefix(r"\\.\DISPLAY")
        .or_else(|| id.strip_prefix("DISPLAY"))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    {
        Some(n) => app_text!("rescue.move", n = n.to_owned()),
        None => id.to_owned().into(),
    }
}

pub struct LayoutsPage {
    tool: Tool,
    data: Panel,
    review: Option<Change>,
    excluded: Vec<usize>,
    busy: bool,
    error: Option<SharedString>,
    task: Option<Task<()>>,
}
impl LayoutsPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            data: Panel::default(),
            review: None,
            excluded: vec![],
            busy: false,
            error: None,
            task: None,
        }
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.start(None, w, cx);
    }
    fn start(&mut self, change: Option<Change>, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let tool = self.tool;
        let data = self.data.clone();
        let excluded = self.excluded.clone();
        self.review = None;
        self.busy = true;
        self.error = None;
        self.task = Some(in_background(
            w,
            cx,
            move || {
                let result = change
                    .map(|c| (tool.apply)(&data, c, &excluded))
                    .transpose();
                (result, (tool.read)())
            },
            |this, (out, data), _, _| {
                this.busy = false;
                this.excluded.clear();
                if let Err(e) = out {
                    this.error = Some(format!("{e:#}").into());
                }
                match data {
                    Ok(data) => this.data = data,
                    Err(e) => {
                        this.data = Panel::default();
                        this.error = Some(format!("{e:#}").into());
                    }
                }
            },
        ));
    }

    fn button(
        &self,
        id: String,
        label: SharedString,
        change: Change,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let plan = self.data.selected(change, &self.excluded);
        let disabled = if matches!(change, Change::Save(_)) {
            self.data.desktop.windows.is_empty()
        } else {
            plan.moves.is_empty()
        };
        Button::new(SharedString::from(id))
            .small()
            .outline()
            .label(label)
            .disabled(disabled || self.busy)
            .on_click(cx.listener(move |this, _, w, cx| {
                if this.review.is_none()
                    && this.data.selected(change, &this.excluded).moves.len() > 6
                {
                    this.review = Some(change);
                    cx.notify();
                    return;
                }
                let (title, detail, button) = if let Change::Save(i) = change {
                    (
                        app_text!("layouts.replace", slot = i + 1),
                        app_text!("layouts.detail"),
                        app_text!("layouts.save"),
                    )
                } else {
                    let plan = this.data.selected(change, &this.excluded);
                    let mut rows = plan
                        .moves
                        .iter()
                        .take(6)
                        .map(|m| {
                            format!(
                                "{} → ({}, {}) {} × {}",
                                m.before.title, m.after.x, m.after.y, m.after.w, m.after.h
                            )
                        })
                        .collect::<Vec<_>>();
                    if let Change::Rescue(i) | Change::Gather(i) | Change::Move(_, i) = change
                        && let Some(screen) = this.data.desktop.screens.get(i)
                    {
                        rows.insert(0, display_label(&screen.id).to_string());
                    }
                    if plan.moves.len() > 6 {
                        rows.push(format!("… +{}", plan.moves.len() - 6));
                    }
                    if plan.skipped > 0 {
                        rows.push(app_text!("layouts.skip", count = plan.skipped).to_string());
                    }
                    (
                        app_text!("layouts.check", count = plan.moves.len()),
                        rows.join("\n").into(),
                        app_text!("layouts.move"),
                    )
                };
                let warn = change == Change::Undo
                    && this
                        .data
                        .preview(change)
                        .moves
                        .iter()
                        .any(|m| !m.after.visible(&this.data.desktop.screens));
                let page = cx.weak_entity();
                let confirmed = this.data.clone();
                let excluded = this.excluded.clone();
                Confirm::new(title, button, app_text!("common.actions.cancel"))
                    .detail(detail)
                    .ask(w, cx, move |w, cx| {
                        let page = page.clone();
                        let confirmed = confirmed.clone();
                        let excluded = excluded.clone();
                        let submit = move |w: &mut Window, cx: &mut App| {
                            let _ = page.update(cx, |this, cx| {
                                if this.data == confirmed && this.excluded == excluded {
                                    this.start(Some(change), w, cx);
                                } else {
                                    this.read(w, cx);
                                }
                            });
                        };
                        if warn {
                            Confirm::new(
                                app_text!("rescue.offscreen"),
                                app_text!("rescue.undo"),
                                app_text!("common.actions.cancel"),
                            )
                            .dangerous()
                            .ask(w, cx, submit);
                        } else {
                            submit(w, cx);
                        }
                    });
            }))
    }
}
impl Render for LayoutsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_3().child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("layouts-refresh")
                        .outline()
                        .small()
                        .label(app_text!("profiles.refresh"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
                )
                .child(self.button(
                    "layout-undo".into(),
                    app_text!("layouts.undo"),
                    Change::Undo,
                    cx,
                ))
                .child(
                    Button::new("layouts-settings")
                        .ghost()
                        .small()
                        .label(app_text!("layouts.settings"))
                        .on_click(cx.listener(|this, _, _, cx| (this.tool.settings)(cx))),
                ),
        );
        if let Some(e) = &self.error {
            body = body.child(
                inset(cx).child(SettingRow::new(app_text!("layouts.error")).note(e.clone())),
            );
        }
        if let Some(action) = self.review {
            let plan = self.data.selected(action, &self.excluded);
            let mut list = v_flex().gap_2().child(
                div()
                    .font_semibold()
                    .child(app_text!("layouts.check", count = plan.moves.len())),
            );
            for m in plan.moves {
                list = list.child(div().text_sm().child(format!(
                    "{} → ({}, {}) {} × {}",
                    m.before.title, m.after.x, m.after.y, m.after.w, m.after.h
                )));
            }
            return list.child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("review-back")
                            .label(app_text!("common.actions.cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.review = None;
                                cx.notify();
                            })),
                    )
                    .child(self.button("review-go".into(), app_text!("layouts.move"), action, cx)),
            );
        }
        let desktop = &self.data.desktop;
        let candidates = self.data.preview(Change::Rescue(0)).moves;
        let mut rescue = inset(cx).w_full().flex().flex_col().gap_2().child(
            SettingRow::new(app_text!("rescue.title")).note(if candidates.is_empty() {
                app_text!("rescue.none")
            } else {
                app_text!("rescue.count", count = candidates.len())
            }),
        );
        for m in &candidates {
            let id = m.before.identity.hwnd;
            let rect = m.before.frame;
            rescue = rescue.child(
                Checkbox::new(SharedString::from(format!("recover-{id}")))
                    .checked(!self.excluded.contains(&id))
                    .disabled(self.busy)
                    .label(format!("{} · ({}, {})", m.before.title, rect.x, rect.y))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.excluded.retain(|&other| other != id);
                        if !on {
                            this.excluded.push(id);
                        }
                        cx.notify();
                    })),
            );
        }
        body = body.child(rescue);
        for (i, screen) in desktop.screens.iter().enumerate() {
            let name = if screen.primary {
                format!(
                    "{} · {}",
                    display_label(&screen.id),
                    app_text!("layouts.primary")
                )
            } else {
                display_label(&screen.id).to_string()
            };
            let mut row = SettingRow::new(name).wide(true).note(format!(
                "{} × {} · ({}, {})",
                screen.work.w, screen.work.h, screen.work.x, screen.work.y
            ));
            let mut buttons = h_flex().gap_1().flex_wrap();
            if !candidates.is_empty() {
                buttons = buttons.child(self.button(
                    format!("rescue-{i}"),
                    app_text!("rescue.to"),
                    Change::Rescue(i),
                    cx,
                ));
            }
            if desktop.screens.len() > 1 {
                buttons = buttons.child(self.button(
                    format!("gather-{i}"),
                    app_text!("layouts.gather"),
                    Change::Gather(i),
                    cx,
                ));
            }
            if desktop.screens.len() > 1 || !candidates.is_empty() {
                row = row.control(buttons);
            }
            body = body.child(inset(cx).child(row));
        }
        let mut group = inset(cx).w_full().flex().flex_col().gap_2();
        for (i, slot) in self.data.slots.iter().enumerate() {
            if i > 0 {
                group = group.child(separator(cx));
            }
            let skipped = self.data.preview(Change::Recall(i)).skipped;
            let note = if skipped == 0 {
                app_text!("layouts.count", count = slot.len())
            } else {
                app_text!("layouts.skip", count = skipped)
            };
            group = group.child(
                SettingRow::new(app_text!("layouts.slot", slot = i + 1))
                    .note(note)
                    .wide(true)
                    .control(
                        h_flex()
                            .gap_2()
                            .child(self.button(
                                format!("layout-save-{i}"),
                                app_text!("layouts.save"),
                                Change::Save(i),
                                cx,
                            ))
                            .child(self.button(
                                format!("layout-recall-{i}"),
                                app_text!("layouts.recall"),
                                Change::Recall(i),
                                cx,
                            )),
                    ),
            );
        }
        body = body
            .child(group)
            .child(
                div()
                    .font_semibold()
                    .child(app_text!("layouts.current", count = desktop.windows.len())),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("layouts.note")),
            );
        for (index, w) in desktop.windows.iter().enumerate() {
            let mut row = SettingRow::new(w.title.clone())
                .note(format!(
                    "{} · ({}, {}) {} × {}",
                    display_label(&w.screen.id),
                    w.frame.x,
                    w.frame.y,
                    w.frame.w,
                    w.frame.h
                ))
                .wide(true);
            if desktop.screens.len() > 1 {
                let mut actions = h_flex().gap_1().flex_wrap();
                for (i, s) in desktop.screens.iter().enumerate() {
                    if s.id != w.screen.id {
                        actions = actions.child(self.button(
                            format!("move-{index}-{i}"),
                            display_label(&s.id),
                            Change::Move(index, i),
                            cx,
                        ));
                    }
                }
                row = row.control(actions);
            }
            body = body.child(inset(cx).child(row));
        }
        body
    }
}
