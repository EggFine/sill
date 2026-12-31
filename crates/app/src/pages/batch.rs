use super::in_background;
use crate::app_text;
use anyhow::Result;
use gpui_kit::{
    base::input::{InputEvent, InputState},
    *,
};
use neo_ui::{Input, prelude::*, settings::SettingRow};
use sill_core::{
    batch::{self, Change, History, Plan, Report},
    file_menu, files,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
type Preview = fn(&Path, &str, &str, bool, &AtomicBool) -> Result<Plan>;
#[derive(Clone, Copy)]
pub struct Tool {
    history: fn() -> Result<History>,
    menu: fn() -> Result<bool>,
    verbs: fn(bool, bool) -> Result<()>,
    apply: fn(&History, Change) -> Result<()>,
    preview: Preview,
    analyze: fn(&Path, bool, &AtomicBool) -> Result<Report>,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        history: batch::history,
        menu: file_menu::enabled,
        verbs: file_menu::change,
        apply: batch::apply,
        preview: batch::preview,
        analyze: batch::analyze,
    };
    #[cfg(test)]
    pub const TEST: Self = Self {
        history: || Ok(History::default()),
        menu: || Ok(false),
        verbs: |_, _| panic!("registry"),
        apply: |_, _| panic!("write"),
        preview: |_, _, _, _, _| anyhow::bail!("no files"),
        analyze: |_, _, _| Ok(Report::default()),
    };
}
#[derive(Clone)]
enum Job {
    Load,
    Scan(PathBuf, bool),
    Preview(PathBuf, String, String, bool),
    Write(Change),
    Menu(bool, bool),
}
enum List {
    Report(Report, bool),
    Preview(Plan),
}
const PAGE: usize = 32;
fn bytes(value: u64) -> String {
    for (n, u) in [
        (1u64 << 40, "TiB"),
        (1 << 30, "GiB"),
        (1 << 20, "MiB"),
        (1 << 10, "KiB"),
    ] {
        if value >= n {
            return format!("{:.2} {u}", value as f64 / n as f64);
        }
    }
    format!("{value} B")
}
pub struct BatchPage {
    tool: Tool,
    fields: Vec<Entity<InputState>>,
    regex: bool,
    menu: Option<bool>,
    history: Option<History>,
    list: Option<List>,
    message: Option<SharedString>,
    task: Option<Task<()>>,
    stop: Option<Arc<AtomicBool>>,
    page: usize,
    show: bool,
    rev: u64,
}
impl BatchPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            fields: Vec::new(),
            regex: false,
            menu: None,
            history: None,
            list: None,
            message: None,
            task: None,
            stop: None,
            page: 0,
            show: false,
            rev: 0,
        }
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.fields.is_empty() {
            for _ in 0..3 {
                let input = cx.new(|cx| InputState::new(w, cx));
                cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.invalidate();
                        cx.notify();
                    }
                })
                .detach();
                self.fields.push(input);
            }
        }
        self.run(Job::Load, w, cx);
    }
    fn invalidate(&mut self) {
        self.rev += 1;
        self.list = None;
        self.page = 0;
        self.message = None;
    }
    fn folder(&self, cx: &App) -> Result<PathBuf> {
        files::pasted(&self.fields[0].read(cx).value())
    }
    fn choose(&mut self, w: &Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(app_text!("paths.choose")),
        });
        self.task = Some(cx.spawn_in(w, async move |view, cx| {
            let result = rx.await.map_err(anyhow::Error::from).and_then(|v| v);
            let _ = view.update_in(cx, |this, w, cx| {
                this.task = None;
                match result {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.first() {
                            this.path(path, w, cx)
                        }
                    }
                    Err(e) => this.message = Some(e.to_string().into()),
                    _ => {}
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    fn path(&mut self, p: &Path, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = p.to_str() {
            self.fields[0].update(cx, |input, cx| input.set_value(s.to_string(), w, cx));
            self.invalidate();
        } else {
            self.message = Some(app_text!("paths.one"));
        }
        cx.notify();
    }
    fn run(&mut self, job: Job, w: &mut Window, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let tool = self.tool;
        let history = self.history.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let scan = matches!(job, Job::Scan(..) | Job::Preview(..));
        let write = matches!(job, Job::Write(_) | Job::Menu(..));
        self.stop = scan.then(|| stop.clone());
        self.invalidate();
        let rev = self.rev;
        self.task = Some(in_background(
            w,
            cx,
            move || {
                let result = (|| -> Result<Option<List>> {
                    match job {
                        Job::Load => Ok(None),
                        Job::Scan(p, dup) => {
                            Ok(Some(List::Report((tool.analyze)(&p, dup, &stop)?, dup)))
                        }
                        Job::Preview(p, a, b, r) => {
                            Ok(Some(List::Preview((tool.preview)(&p, &a, &b, r, &stop)?)))
                        }
                        Job::Write(c) => {
                            (tool.apply)(
                                &history.ok_or_else(|| anyhow::anyhow!("refresh history"))?,
                                c,
                            )?;
                            Ok(None)
                        }
                        Job::Menu(on, zh) => {
                            (tool.verbs)(on, zh)?;
                            Ok(None)
                        }
                    }
                })();
                (result, (tool.history)(), (tool.menu)())
            },
            move |this, (r, h, m), _, _| {
                this.task = None;
                this.stop = None;
                this.message = h
                    .as_ref()
                    .err()
                    .or(m.as_ref().err())
                    .map(|e| e.to_string().into());
                this.history = h.ok();
                this.menu = m.ok();
                match r {
                    Ok(list) if this.rev == rev => {
                        this.list = list;
                        if write && this.message.is_none() {
                            this.message = Some(app_text!("batch.finished"));
                        }
                    }
                    Err(e) => this.message = Some(format!("{e:#}").into()),
                    _ => {}
                }
            },
        ));
    }
    fn act(
        &self,
        key: &'static str,
        label: SharedString,
        job: Job,
        note: SharedString,
        cx: &mut Context<Self>,
    ) -> Button {
        let rev = self.rev;
        Button::new(key)
            .small()
            .outline()
            .label(label.clone())
            .disabled(self.task.is_some())
            .on_click(cx.listener(move |_, _, w, cx| {
                let view = cx.weak_entity();
                let job = job.clone();
                Confirm::new(
                    label.clone(),
                    label.clone(),
                    app_text!("common.actions.cancel"),
                )
                .detail(note.clone())
                .ask(w, cx, move |w, cx| {
                    let _ = view.update(cx, |this, cx| {
                        if this.rev == rev {
                            this.run(job.clone(), w, cx)
                        }
                    });
                });
            }))
    }
    fn scan(
        &self,
        key: &'static str,
        label: SharedString,
        kind: Option<bool>,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(key)
            .small()
            .outline()
            .label(label)
            .on_click(cx.listener(move |this, _, w, cx| match this.folder(cx) {
                Ok(p) => {
                    let job = if let Some(dup) = kind {
                        Job::Scan(p, dup)
                    } else {
                        Job::Preview(
                            p,
                            this.fields[1].read(cx).value().to_string(),
                            this.fields[2].read(cx).value().to_string(),
                            this.regex,
                        )
                    };
                    this.run(job, w, cx);
                }
                Err(_) => {
                    this.message = Some(app_text!("batch.path"));
                    cx.notify();
                }
            }))
    }
    fn report(&self, r: &Report, dup: bool, cx: &mut Context<Self>) -> Div {
        let mut out = v_flex()
            .gap_2()
            .child(div().font_semibold().child(app_text!(
                "batch.status",
                files = r.files,
                bytes = bytes(r.bytes),
                skip = r.skipped
            )));
        if r.truncated {
            out = out.child(app_text!("batch.limit"));
        }
        let count = if dup {
            r.duplicates.iter().map(|(_, p)| p.len()).sum()
        } else {
            r.sizes.len()
        };
        if count == 0 {
            return out.child(app_text!("batch.none"));
        }
        let start = self.page * PAGE;
        if count > PAGE {
            out = out.child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new("prev")
                            .small()
                            .outline()
                            .disabled(start == 0)
                            .label(app_text!("batch.prev"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.page = this.page.saturating_sub(1);
                                cx.notify();
                            })),
                    )
                    .child(app_text!(
                        "batch.remaining",
                        start = start + 1,
                        end = (start + PAGE).min(count),
                        all = count
                    ))
                    .child(
                        Button::new("next")
                            .small()
                            .outline()
                            .disabled(start + PAGE >= count)
                            .label(app_text!("batch.next"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.page += 1;
                                cx.notify();
                            })),
                    ),
            );
        }
        if dup {
            for (i, n, path) in r
                .duplicates
                .iter()
                .enumerate()
                .flat_map(|(i, (n, v))| v.iter().map(move |p| (i + 1, *n, p)))
                .skip(start)
                .take(PAGE)
            {
                out = out.child(div().w_full().text_sm().child(format!(
                    "#{i} · {}   {}",
                    bytes(n),
                    path.display()
                )));
            }
        } else {
            for (name, n) in r.sizes.iter().skip(start).take(PAGE) {
                let share = *n as f32 / r.bytes.max(1) as f32;
                out = out.child(
                    v_flex()
                        .gap_1()
                        .child(div().text_sm().child(format!(
                            "{}   {}   {:.1}%",
                            if name.is_empty() {
                                app_text!("batch.root")
                            } else {
                                name.clone().into()
                            },
                            bytes(*n),
                            100. * share
                        )))
                        .child(
                            div().h_1().rounded_full().bg(cx.theme().sidebar).child(
                                div()
                                    .w(relative(share))
                                    .h_full()
                                    .rounded_full()
                                    .bg(cx.theme().primary),
                            ),
                        ),
                );
            }
        }
        out
    }
}
impl Render for BatchPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body =
            v_flex()
                .gap_3()
                .w_full()
                .on_drop(cx.listener(|this, paths: &ExternalPaths, w, cx| {
                    if let [path] = paths.paths()
                        && this.task.is_none()
                    {
                        this.path(path, w, cx);
                    }
                }));
        if self.fields.len() != 3 {
            return body;
        }
        if self.task.is_some() {
            body = body.child(app_text!("batch.busy"));
            if let Some(token) = self.stop.clone() {
                body = body.child(
                    Button::new("abort")
                        .small()
                        .outline()
                        .label(app_text!("batch.abort"))
                        .on_click(move |_, _, _| token.store(true, Ordering::Relaxed)),
                );
            }
            return body;
        }
        if let Some(m) = &self.message {
            body = body.child(inset(cx).child(div().text_sm().child(m.clone())));
        }
        body = body
            .child(div().font_semibold().child(app_text!("batch.path")))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.fields[0])
                                .w_full()
                                .accessibility_label(app_text!("batch.path")),
                        ),
                    )
                    .child(
                        Button::new("pick-folder")
                            .small()
                            .outline()
                            .label(app_text!("paths.choose"))
                            .on_click(cx.listener(|this, _, w, cx| this.choose(w, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(self.scan("space", app_text!("batch.space"), Some(false), cx))
                    .child(self.scan("duplicates", app_text!("batch.duplicates"), Some(true), cx)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("batch.hint")),
            );
        if let Some(List::Report(r, d)) = &self.list {
            body = body.child(inset(cx).child(self.report(r, *d, cx)));
        }
        let mut rename = v_flex().gap_2().child(
            SettingRow::new(app_text!("batch.rename"))
                .wide(true)
                .note(app_text!("batch.help")),
        );
        for (i, text) in [
            (1, app_text!("batch.search")),
            (2, app_text!("batch.replace")),
        ] {
            rename = rename.child(
                h_flex()
                    .gap_2()
                    .child(div().w(rems(7.)).text_sm().child(text.clone()))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.fields[i])
                                .w_full()
                                .accessibility_label(text),
                        ),
                    ),
            );
        }
        rename = rename.child(
            h_flex()
                .flex_wrap()
                .gap_3()
                .child(
                    neo_ui::Checkbox::new("regex")
                        .checked(self.regex)
                        .label(app_text!("batch.regex"))
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            this.regex = *on;
                            this.invalidate();
                            cx.notify();
                        })),
                )
                .child(self.scan("preview", app_text!("batch.preview"), None, cx)),
        );
        if let Some(List::Preview(plan)) = &self.list {
            if plan.rows.is_empty() {
                rename = rename.child(app_text!("batch.none"));
            }
            for row in &plan.rows {
                rename = rename.child(div().text_sm().child(format!("{} → {}", row.old, row.new)));
            }
            if !plan.rows.is_empty() && self.history.is_some() {
                rename = rename.child(self.act(
                    "apply-batch",
                    app_text!("batch.apply", count = plan.rows.len()),
                    Job::Write(Change::Rename(plan.clone())),
                    app_text!("batch.confirm"),
                    cx,
                ));
            }
        }
        body = body.child(inset(cx).child(rename));
        if let Some(h) = &self.history
            && let Some(latest) = h.batches.last()
        {
            let mut history = v_flex()
                .gap_2()
                .child(
                    div()
                        .font_semibold()
                        .child(app_text!("batch.history", count = h.batches.len())),
                )
                .child(div().text_sm().child(latest.root.display().to_string()))
                .child(
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .child(
                            Button::new("list-history")
                                .small()
                                .ghost()
                                .label(app_text!("batch.show"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.show = !this.show;
                                    cx.notify();
                                })),
                        )
                        .child(self.act(
                            "undo-batch",
                            app_text!("batch.undo"),
                            Job::Write(Change::Undo),
                            app_text!("batch.undo_note"),
                            cx,
                        ))
                        .child(self.act(
                            "drop-batch",
                            app_text!("batch.forget"),
                            Job::Write(Change::Forget),
                            app_text!("batch.forget_note"),
                            cx,
                        )),
                );
            if self.show {
                for row in &latest.rows {
                    history =
                        history.child(div().text_sm().child(format!("{} → {}", row.old, row.new)));
                }
            }
            body = body.child(inset(cx).child(history));
        }
        if let Some(on) = self.menu {
            body = body.child(
                inset(cx).child(
                    SettingRow::new(app_text!("batch.menu"))
                        .wide(true)
                        .note(app_text!("batch.menu_note"))
                        .control(self.act(
                            "verbs",
                            if on {
                                app_text!("batch.disable")
                            } else {
                                app_text!("batch.enable")
                            },
                            Job::Menu(!on, neo_i18n::is_zh()),
                            if on {
                                app_text!("batch.remove_note")
                            } else {
                                app_text!("batch.menu_note")
                            },
                            cx,
                        )),
                ),
            );
        }
        body
    }
}
