//! Local file diagnostics. Never keep a history of file selections.
use super::in_background;
use crate::app_text;
use anyhow::Result;
use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use sill_core::files::{self, Info, Locks};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub struct Tool {
    pub inspect: fn(&Path) -> Result<Info>,
    pub hash: fn(&Path) -> Result<String>,
    pub compare: fn(&Path, &Path) -> Result<bool>,
    pub copy: fn(String, &mut App),
}
impl Tool {
    pub const WINDOWS: Self = Self {
        inspect: files::inspect,
        hash: files::hash,
        compare: files::compare,
        copy: |value, cx| cx.write_to_clipboard(ClipboardItem::new_string(value)),
    };
}

enum Job {
    Inspect(PathBuf),
    Hash(PathBuf),
    Compare(PathBuf, PathBuf),
}
enum Output {
    Info(Info),
    Hash(String),
    Compared(PathBuf, bool),
}
pub struct FilesPage {
    tool: Tool,
    info: Option<Info>,
    hash: Option<String>,
    compared: Option<(PathBuf, bool)>,
    error: Option<SharedString>,
    copied: bool,
    busy: bool,
    task: Option<Task<()>>,
}
impl FilesPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            info: None,
            hash: None,
            compared: None,
            error: None,
            copied: false,
            busy: false,
            task: None,
        }
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(info) = &self.info {
            self.run(Job::Inspect(info.source.clone()), w, cx);
        }
    }
    fn choose(&mut self, compare: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(if compare {
                app_text!("files.compare")
            } else {
                app_text!("files.choose")
            }),
        });
        self.busy = true;
        self.task = Some(cx.spawn_in(w, async move |view, cx| {
            let result = rx
                .await
                .map_err(anyhow::Error::from)
                .and_then(|x| x)
                .map(|paths| paths.and_then(|mut v| v.pop()));
            let _ = view.update_in(cx, |this, w, cx| {
                this.busy = false;
                match result {
                    Ok(Some(path)) => {
                        let job = match (&this.info, compare) {
                            (Some(info), true) => Job::Compare(info.source.clone(), path),
                            _ => Job::Inspect(path),
                        };
                        this.run(job, w, cx);
                    }
                    Ok(None) => {}
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn run(&mut self, job: Job, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        self.hash = None;
        self.compared = None;
        self.copied = false;
        if matches!(job, Job::Inspect(_)) {
            self.info = None;
        }
        let tool = self.tool;
        self.task = Some(in_background(
            w,
            cx,
            move || match job {
                Job::Inspect(p) => (tool.inspect)(&p).map(Output::Info),
                Job::Hash(p) => (tool.hash)(&p).map(Output::Hash),
                Job::Compare(a, b) => (tool.compare)(&a, &b).map(|same| Output::Compared(b, same)),
            },
            |this, out, _, _| {
                this.busy = false;
                match out {
                    Ok(Output::Info(i)) => this.info = Some(i),
                    Ok(Output::Hash(s)) => this.hash = Some(s),
                    Ok(Output::Compared(p, same)) => this.compared = Some((p, same)),
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
            },
        ));
    }
    fn copy(
        &self,
        id: &'static str,
        label: SharedString,
        value: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        Button::new(id)
            .small()
            .outline()
            .label(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                (this.tool.copy)(value.clone(), cx);
                this.copied = true;
                cx.notify();
            }))
    }
}

impl Render for FilesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut actions = h_flex().gap_2().flex_wrap().child(
            Button::new("files-choose")
                .small()
                .primary()
                .disabled(self.busy)
                .label(app_text!("files.choose"))
                .on_click(cx.listener(|this, _, w, cx| this.choose(false, w, cx))),
        );
        if self.info.is_some() {
            actions = actions.child(
                Button::new("files-refresh")
                    .small()
                    .outline()
                    .disabled(self.busy)
                    .label(app_text!("profiles.refresh"))
                    .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
            );
        }
        if self.busy {
            actions = actions.child(div().text_sm().child(app_text!("files.working")));
        }
        let mut body = v_flex().w_full().gap_3().child(actions);
        if let Some(error) = &self.error {
            body = body.child(
                inset(cx).child(SettingRow::new(app_text!("files.error")).note(error.clone())),
            );
        }
        let Some(info) = &self.info else {
            return body
                .child(inset(cx).child(
                    SettingRow::new(app_text!("files.hint")).note(app_text!("files.note")),
                ));
        };
        let mut path = inset(cx)
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_sm().child(info.normal.clone()))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!(
                        "files.size",
                        bytes = info.bytes,
                        units = info.units
                    )),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(self.copy(
                        "files-copy",
                        app_text!("files.path"),
                        info.normal.clone(),
                        cx,
                    ))
                    .child(self.copy(
                        "files-extended",
                        app_text!("files.extended"),
                        info.extended.clone(),
                        cx,
                    )),
            );
        if self.copied {
            path = path.child(div().text_sm().child(app_text!("files.copied")));
        }
        body = body
            .child(path)
            .child(div().font_semibold().child(app_text!("files.holders")));
        match &info.locks {
            Locks::LongPath => body = body.child(inset(cx).child(app_text!("files.long"))),
            Locks::Unavailable(reason) => {
                body =
                    body.child(inset(cx).child(
                        SettingRow::new(app_text!("files.unavailable")).note(reason.clone()),
                    ))
            }
            Locks::Report(rows) if rows.is_empty() => {
                body = body.child(div().text_sm().child(app_text!("files.none")))
            }
            Locks::Report(rows) => {
                for row in rows {
                    body =
                        body.child(inset(cx).child(
                            SettingRow::new(row.name.clone()).note(format!("PID {}", row.pid)),
                        ));
                }
            }
        }
        let target = info.source.clone();
        body = body
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("files-hash")
                            .small()
                            .outline()
                            .disabled(self.busy)
                            .label(app_text!("files.hash"))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.run(Job::Hash(target.clone()), w, cx)
                            })),
                    )
                    .child(
                        Button::new("files-compare")
                            .small()
                            .outline()
                            .disabled(self.busy)
                            .label(app_text!("files.compare"))
                            .on_click(cx.listener(|this, _, w, cx| this.choose(true, w, cx))),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("files.note")),
            );
        if let Some(hash) = &self.hash {
            body = body.child(
                inset(cx).child(
                    SettingRow::new("SHA-256")
                        .note(format!("{}\n{}", &hash[..32], &hash[32..]))
                        .wide(true)
                        .control(self.copy("copy-hash", app_text!("files.copy"), hash.clone(), cx)),
                ),
            );
        }
        if let Some((path, same)) = &self.compared {
            body = body.child(
                inset(cx).child(
                    SettingRow::new(if *same {
                        app_text!("files.same")
                    } else {
                        app_text!("files.different")
                    })
                    .note(path.display().to_string()),
                ),
            );
        }
        body
    }
}
