//! Manual check or explicitly enabled check-and-download at startup.
use super::in_background;
use crate::app_text;
use anyhow::Result;
use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::{
    home,
    updates::{self, Release, Status},
};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub struct Tool {
    pub enabled: fn() -> Result<bool>,
    pub set: fn(bool) -> Result<()>,
    pub check: fn() -> Result<Status>,
    pub download: fn(&Release) -> Result<PathBuf>,
    pub reveal: fn(&Path, &mut App),
    pub releases: fn(&mut App),
}
impl Tool {
    pub const WINDOWS: Self = Self {
        enabled: || Ok(home::preferences()?.check_updates),
        set: |on| home::save(home::Command::Updates(on)),
        check: updates::check,
        download: updates::download,
        reveal: |path, cx| cx.reveal_path(path),
        releases: |cx| cx.open_url(updates::RELEASES),
    };
}
enum Work {
    Start,
    Set(bool),
    Check,
    Download(Release),
}
enum Response {
    Enabled(bool),
    Checked(Status),
    Ready(PathBuf),
}
pub struct Updates {
    tool: Tool,
    auto: bool,
    state: Option<Status>,
    archive: Option<PathBuf>,
    error: Option<SharedString>,
    busy: bool,
    task: Option<Task<()>>,
}
impl Updates {
    pub fn new(tool: Tool, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            tool,
            auto: false,
            state: None,
            archive: None,
            error: None,
            busy: false,
            task: None,
        };
        view.run(Work::Start, w, cx);
        view
    }
    pub fn available(&self) -> bool {
        matches!(self.state, Some(Status::Available(_)))
    }
    fn run(&mut self, work: Work, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let tool = self.tool;
        self.task = Some(in_background(
            w,
            cx,
            move || match work {
                Work::Start => (tool.enabled)().map(Response::Enabled),
                Work::Set(on) => (tool.set)(on).map(|()| Response::Enabled(on)),
                Work::Check => (tool.check)().map(Response::Checked),
                Work::Download(r) => (tool.download)(&r).map(Response::Ready),
            },
            |this, out, w, cx| {
                this.busy = false;
                match out {
                    Ok(Response::Enabled(on)) => {
                        this.auto = on;
                        if on {
                            this.run(Work::Check, w, cx);
                        }
                    }
                    Ok(Response::Checked(status)) => {
                        this.archive = None;
                        this.state = Some(status.clone());
                        if this.auto
                            && let Status::Available(release) = status
                        {
                            this.run(Work::Download(release), w, cx);
                        }
                    }
                    Ok(Response::Ready(path)) => this.archive = Some(path),
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
            },
        ));
    }
}
impl Render for Updates {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("updates-check")
                            .small()
                            .primary()
                            .disabled(self.busy)
                            .label(if self.busy {
                                app_text!("updates.busy")
                            } else {
                                app_text!("updates.check")
                            })
                            .on_click(cx.listener(|this, _, w, cx| this.run(Work::Check, w, cx))),
                    )
                    .child(
                        Button::new("updates-releases")
                            .small()
                            .outline()
                            .label(app_text!("updates.releases"))
                            .on_click(cx.listener(|this, _, _, cx| (this.tool.releases)(cx))),
                    ),
            )
            .child(
                inset(cx).child(
                    SettingRow::new(app_text!("updates.auto"))
                        .note(app_text!("updates.note"))
                        .wide(true)
                        .control(
                            Switch::new("updates-auto")
                                .accessibility_label(app_text!("updates.auto"))
                                .checked(self.auto)
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, on: &bool, w, cx| {
                                    this.run(Work::Set(*on), w, cx)
                                })),
                        ),
                ),
            );
        if let Some(e) = &self.error {
            body = body.child(
                inset(cx).child(SettingRow::new(app_text!("updates.error")).note(e.clone())),
            );
        }
        if let Some(status) = &self.state {
            match status {
                Status::Unpublished => {
                    body = body.child(div().text_sm().child(app_text!("updates.none")))
                }
                Status::Current => {
                    body = body.child(div().text_sm().child(app_text!("updates.current")))
                }
                Status::Available(release) => {
                    let mut row =
                        SettingRow::new(app_text!("updates.new", version = release.version()))
                            .wide(true);
                    if let Some(path) = self.archive.clone() {
                        row =
                            row.note(app_text!("updates.ready")).control(
                                Button::new("updates-show")
                                    .small()
                                    .outline()
                                    .label(app_text!("updates.show"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        (this.tool.reveal)(&path, cx)
                                    })),
                            );
                    } else {
                        let r = release.clone();
                        row = row.note(release.name()).control(
                            Button::new("updates-download")
                                .small()
                                .outline()
                                .disabled(self.busy)
                                .label(app_text!("updates.download"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.run(Work::Download(r.clone()), w, cx)
                                })),
                        );
                    }
                    body = body.child(inset(cx).child(row));
                }
            }
        }
        body
    }
}
