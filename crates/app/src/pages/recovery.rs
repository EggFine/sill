use super::in_background;
use crate::{app_text, nav::Page};
use anyhow::Result;
use gpui_kit::*;
use neo_ui::{prelude::*, settings::SettingRow};
use sill_core::recovery::{self, Action as Op, Panel};
#[derive(Clone, Copy)]
pub struct Tool {
    read: fn() -> Result<Panel>,
    apply: fn(&Panel, Op) -> Result<()>,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        read: recovery::scan,
        apply: recovery::apply,
    };
    #[cfg(test)]
    pub const TEST: Self = Self {
        read: || Ok(Panel::default()),
        apply: |_, _| panic!("not confirmed"),
    };
}
pub struct Go(pub Page);
pub struct RecoveryPage {
    tool: Tool,
    data: Option<Panel>,
    message: Option<SharedString>,
    task: Option<Task<()>>,
}
impl EventEmitter<Go> for RecoveryPage {}
impl RecoveryPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            data: None,
            message: None,
            task: None,
        }
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.run(None, w, cx)
    }
    fn run(&mut self, op: Option<Op>, w: &mut Window, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let shown = self.data.clone();
        let tool = self.tool;
        self.message = None;
        self.task = Some(in_background(
            w,
            cx,
            move || {
                let result = shown.zip(op).map(|(p, c)| (tool.apply)(&p, c)).transpose();
                (result, (tool.read)())
            },
            move |this, (result, data), _, _| {
                this.task = None;
                if let Some(e) = result
                    .err()
                    .or_else(|| data.as_ref().err().map(|e| anyhow::anyhow!("{e:#}")))
                {
                    this.message = Some(e.to_string().into());
                } else if op.is_some() {
                    this.message = Some(if op == Some(Op::Swap) {
                        app_text!("restorepoint.done")
                    } else {
                        app_text!("personal.done")
                    });
                }
                this.data = data.ok();
            },
        ));
    }
    fn change(&self, key: &'static str, op: Op, cx: &mut Context<Self>) -> Button {
        let label = app_text!(&format!("restorepoint.{key}"));
        let hint = if key == "retry" { "swap" } else { key };
        let shown = self.data.clone();
        Button::new(key)
            .small()
            .outline()
            .label(label.clone())
            .on_click(cx.listener(move |_, _, w, cx| {
                let view = cx.weak_entity();
                let check = shown.clone();
                Confirm::new(
                    label.clone(),
                    label.clone(),
                    app_text!("common.actions.cancel"),
                )
                .detail(app_text!(&format!("restorepoint.{hint}_note")))
                .ask(w, cx, move |w, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.data == check {
                            this.run(Some(op), w, cx);
                        }
                    });
                });
            }))
    }
}
impl Render for RecoveryPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_3();
        if self.task.is_some() {
            return body.child(app_text!("reading"));
        }
        if let Some(m) = &self.message {
            body = body.child(div().text_sm().child(m.clone()));
        }
        let mut row = h_flex().flex_wrap().gap_2();
        for page in [
            Page::Changes,
            Page::Scenes,
            Page::Layouts,
            Page::Audio,
            Page::Startup,
            Page::Batch,
            Page::Quick,
        ] {
            let count = self.data.as_ref().and_then(|p| {
                p.available
                    .iter()
                    .find(|(k, _)| *k == page.id())
                    .map(|(_, n)| *n)
            });
            let label = count.map_or_else(
                || page.title(),
                |n| format!("{} · {}", page.title(), n).into(),
            );
            row = row.child(
                Button::new(page.id())
                    .small()
                    .outline()
                    .label(label)
                    .icon(page.icon())
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Go(page)))),
            );
        }
        body = body.child(
            inset(cx).child(
                v_flex()
                    .gap_2()
                    .child(
                        SettingRow::new(app_text!("restorepoint.tools"))
                            .note(app_text!("restorepoint.undo")),
                    )
                    .child(row),
            ),
        );
        if let Some(p) = &self.data {
            let mut card = v_flex().gap_2().child(
                SettingRow::new(app_text!("restorepoint.point"))
                    .note(app_text!("restorepoint.hint")),
            );
            let mut controls = h_flex().flex_wrap().gap_2();
            if !p.pending() {
                controls = controls.child(self.change("save", Op::Capture, cx));
            }
            if let Some(version) = p.version() {
                let diff = p.diff();
                card = card.child(div().text_sm().font_semibold().child(app_text!(
                    "restorepoint.saved",
                    version = version.to_string(),
                    count = diff.len()
                )));
                if !diff.is_empty() || p.pending() {
                    controls = controls.child(self.change(
                        if p.pending() { "retry" } else { "swap" },
                        Op::Swap,
                        cx,
                    ));
                    card = card.child(
                        div().text_sm().child(
                            diff.into_iter()
                                .map(|i| app_text!(&format!("restorepoint.group{i}")).to_string())
                                .collect::<Vec<_>>()
                                .join(" · "),
                        ),
                    );
                }
                if !p.pending() {
                    controls = controls.child(self.change("clear", Op::Forget, cx));
                }
            }
            body = body.child(inset(cx).child(card.child(controls)));
        }
        body.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(app_text!("restorepoint.back")),
        )
        .child(
            Button::new("recovery-read")
                .small()
                .outline()
                .label(app_text!("profiles.refresh"))
                .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
        )
    }
}
