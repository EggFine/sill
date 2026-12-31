//! Playback endpoints and individual sessions. Never hold a COM pointer in a view.
use super::in_background;
use crate::app_text;
use anyhow::Result;
use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::audio::{self, Action as Change, Panel};

#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn() -> Result<Panel>,
    pub apply: fn(&Panel, Change) -> Result<()>,
    pub settings: fn(&mut App),
}
impl Tool {
    pub const WINDOWS: Self = Self {
        read: audio::scan,
        apply: audio::apply,
        settings: |cx| cx.open_url("ms-settings:sound"),
    };
}

pub struct AudioPage {
    tool: Tool,
    data: Panel,
    busy: bool,
    error: Option<SharedString>,
    task: Option<Task<()>>,
}
impl AudioPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            data: Panel::default(),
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
        self.busy = true;
        self.error = None;
        self.task = Some(in_background(
            w,
            cx,
            move || {
                let result = change.map(|c| (tool.apply)(&data, c)).transpose();
                (result, (tool.read)())
            },
            |this, (out, data), _, _| {
                this.busy = false;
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
        title: SharedString,
        change: Change,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        Button::new(SharedString::from(id))
            .outline()
            .small()
            .label(title)
            .disabled(self.busy)
            .on_click(cx.listener(move |this, _, w, cx| this.start(Some(change), w, cx)))
    }
}
impl Render for AudioPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_3().child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("audio-refresh")
                        .small()
                        .outline()
                        .label(app_text!("profiles.refresh"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
                )
                .child(
                    Button::new("audio-system")
                        .small()
                        .ghost()
                        .label(app_text!("audio.settings"))
                        .on_click(cx.listener(|this, _, _, cx| (this.tool.settings)(cx))),
                ),
        );
        if let Some(error) = &self.error {
            body = body.child(
                inset(cx).child(SettingRow::new(app_text!("audio.error")).note(error.clone())),
            );
        }
        let panel = &self.data;
        let state = &panel.state;
        if state.outputs.is_empty() {
            return body.child(
                inset(cx).child(
                    SettingRow::new(if self.busy {
                        app_text!("reading")
                    } else {
                        app_text!("audio.empty")
                    })
                    .note(app_text!("audio.connect")),
                ),
            );
        }
        if let Some(action) = panel.previous() {
            body = body.child(self.button(
                "audio-previous".into(),
                app_text!("control.previous"),
                action,
                cx,
            ));
        }
        let mut outputs = inset(cx).w_full().flex().flex_col().gap_2();
        for (i, output) in state.outputs.iter().enumerate() {
            if i > 0 {
                outputs = outputs.child(separator(cx));
            }
            let mut row = SettingRow::new(output.name.clone()).wide(true);
            if state
                .defaults
                .as_ref()
                .is_some_and(|d| d.media == output.id && d.console == output.id)
            {
                row = row.note(app_text!("audio.current"));
            } else if panel.output_conflict() || state.defaults.is_none() {
                row = row.note(app_text!("audio.unavailable"));
            } else {
                if state
                    .defaults
                    .as_ref()
                    .is_some_and(|d| d.media == output.id)
                {
                    row = row.note(app_text!("audio.media"));
                }
                row = row.control(self.button(
                    format!("output-{i}"),
                    app_text!("audio.switch"),
                    Change::Output(i),
                    cx,
                ));
            }
            outputs = outputs.child(row);
        }
        if panel.output_saved() && !panel.output_conflict() {
            outputs = outputs.child(self.button(
                "output-undo".into(),
                app_text!("audio.undo"),
                Change::RestoreOutput,
                cx,
            ));
        }
        body = body
            .child(outputs)
            .child(div().font_semibold().child(app_text!("audio.levels")))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("audio.note")),
            );
        if state.channels.is_empty() {
            return body.child(div().text_sm().child(app_text!("audio.silent")));
        }
        for (i, c) in state.channels.iter().enumerate() {
            let name = if c.name.is_empty() {
                app_text!("audio.master")
            } else {
                c.name.clone().into()
            };
            let level = c.percent();
            let mut row = SettingRow::new(format!("{name} · {level}%")).wide(true);
            if panel.level_conflict(c) {
                row = row.note(app_text!("personal.conflict"));
            } else {
                let mut bar = h_flex().gap_1().flex_wrap();
                for (key, label, value) in [
                    ("zero", "0%", 0),
                    ("down", "−5", level.saturating_sub(5)),
                    ("up", "+5", (level + 5).min(100)),
                ] {
                    bar = bar.child(self.button(
                        format!("level-{key}-{i}"),
                        label.into(),
                        Change::Level(i, value),
                        cx,
                    ));
                }
                if panel.level_saved(c) {
                    bar = bar.child(self.button(
                        format!("level-reset-{i}"),
                        app_text!("changes.restore"),
                        Change::RestoreLevel(i),
                        cx,
                    ));
                }
                row = row.control(bar);
            }
            body = body.child(inset(cx).child(row));
        }
        body
    }
}
