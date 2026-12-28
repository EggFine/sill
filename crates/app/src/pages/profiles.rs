//! Save local selections and compare them with this computer, without background sync.
use anyhow::Result;
use gpui_kit::base::input::InputState;
use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use neo_ui::{Checkbox, Input, Select, SelectOption};
use sill_core::changes::Id;
use sill_core::personalization::{Access, Applied};
use sill_core::profiles::{self, Profile, Report, Row};
use std::path::PathBuf;

use super::{changes::ChangesPage, in_background};
use crate::app_text;

#[derive(Clone, Copy)]
pub struct Tool {
    pub list: fn() -> Result<Vec<String>>,
    pub load: fn(&str) -> Result<Profile>,
    pub save: fn(&Profile) -> Result<()>,
    pub remove: fn(&Profile) -> Result<()>,
    pub import: fn(&std::path::Path) -> Result<Profile>,
    pub export: fn(&Profile, &std::path::Path) -> Result<()>,
    pub scan: fn(Option<&Profile>) -> Vec<Row>,
    pub apply: fn(&[Row]) -> Report,
}

impl Tool {
    pub const WINDOWS: Self = Self {
        list: profiles::list,
        load: Profile::local,
        save: Profile::save,
        remove: Profile::remove,
        import: Profile::load,
        export: Profile::export,
        scan: profiles::scan,
        apply: profiles::apply,
    };
}

enum Action {
    Open(Option<String>),
    New,
    Save(Profile),
    Import(PathBuf),
    Export(Profile, PathBuf),
    Remove(Profile),
    Apply(Profile, Vec<Row>),
}

struct Data {
    names: Vec<String>,
    current: Option<Profile>,
    rows: Vec<Row>,
    report: Report,
}

impl Tool {
    fn run(self, action: Action) -> Result<Data> {
        let mut report = Vec::new();
        let current = match action {
            Action::Open(name) => {
                let name = match name {
                    Some(n) => Some(n),
                    None => (self.list)()?.into_iter().next(),
                };
                name.map(|n| (self.load)(&n)).transpose()?
            }
            Action::New => None,
            Action::Save(p) => {
                let now = (self.scan)(None);
                anyhow::ensure!(
                    p.choices.iter().all(|c| now.iter().any(|r| r.id == c.id
                        && r.selectable()
                        && r.status.as_ref().is_ok_and(|s| s.value == c.value))),
                    "settings changed since preview"
                );
                (self.save)(&p)?;
                Some(p)
            }
            Action::Import(path) => {
                let p = (self.import)(&path)?;
                (self.save)(&p)?;
                Some(p)
            }
            Action::Export(p, path) => {
                (self.export)(&p, &path)?;
                Some(p)
            }
            Action::Remove(p) => {
                (self.remove)(&p)?;
                return self.run(Action::Open(None));
            }
            Action::Apply(p, rows) => {
                anyhow::ensure!((self.load)(&p.name)? == p, "profile changed");
                report = (self.apply)(&rows);
                Some(p)
            }
        };
        Ok(Data {
            names: (self.list)()?,
            rows: (self.scan)(current.as_ref()),
            current,
            report,
        })
    }
}

pub struct ProfilesPage {
    tool: Tool,
    name: Entity<InputState>,
    data: Data,
    selected: Vec<Id>,
    all: bool,
    error: Option<SharedString>,
    busy: bool,
    task: Option<Task<()>>,
}

impl ProfilesPage {
    pub fn new(tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            tool,
            name: cx.new(|cx| InputState::new(window, cx)),
            data: Data {
                names: Vec::new(),
                current: None,
                rows: Vec::new(),
                report: Vec::new(),
            },
            selected: Vec::new(),
            all: false,
            error: None,
            busy: false,
            task: None,
        }
    }

    pub fn compare(&mut self, name: String, w: &mut Window, cx: &mut Context<Self>) {
        self.run(Action::Open(Some(name)), w, cx);
    }
    pub fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let action = if self.data.current.is_none() && !self.data.rows.is_empty() {
            Action::New
        } else {
            Action::Open(self.data.current.as_ref().map(|p| p.name.clone()))
        };
        self.run(action, window, cx);
    }

    fn run(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let tool = self.tool;
        let refreshing = matches!(action, Action::New) && self.data.current.is_none();
        let saved = matches!(action, Action::Save(_) | Action::Import(_));
        let exported = matches!(action, Action::Export(..));
        self.task = Some(in_background(
            window,
            cx,
            move || tool.run(action),
            move |this, out, window, cx| {
                this.busy = false;
                match out {
                    Ok(data) => {
                        if refreshing {
                            this.selected.retain(|id| {
                                data.rows.iter().any(|next| {
                                    next.id == *id
                                        && next.selectable()
                                        && this.data.rows.contains(next)
                                })
                            });
                        } else {
                            this.selected.clear();
                        }
                        this.data = data;
                        this.all = false;
                        if saved || exported {
                            Toast::success(if exported {
                                app_text!("profiles.exported")
                            } else {
                                app_text!("profiles.saved")
                            })
                            .show(window, cx);
                        }
                        if saved {
                            this.name.update(cx, |v, cx| v.set_value("", window, cx));
                        }
                    }
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
            },
        ));
    }

    fn file(&mut self, profile: Option<Profile>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let save = profile.as_ref().map(|p| {
            cx.prompt_for_new_path(
                &std::env::current_dir().unwrap_or_default(),
                Some(&format!("{}.json", p.name)),
            )
        });
        let open = profile.is_none().then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(app_text!("profiles.import")),
            })
        });
        self.busy = true;
        self.task = Some(cx.spawn_in(window, async move |view, cx| {
            let picked = match (save, open, profile) {
                (Some(rx), _, Some(p)) => rx
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|x| x)
                    .map(|path| path.map(|f| Action::Export(p, f))),
                (_, Some(rx), _) => rx
                    .await
                    .map_err(anyhow::Error::from)
                    .and_then(|x| x)
                    .map(|paths| paths.and_then(|mut v| v.pop()).map(Action::Import)),
                _ => Ok(None),
            };
            let _ = view.update_in(cx, |this, window, cx| {
                this.busy = false;
                match picked {
                    Ok(Some(action)) => this.run(action, window, cx),
                    Ok(None) => {}
                    Err(e) => this.error = Some(format!("{e:#}").into()),
                }
                cx.notify();
            });
        }));
    }

    fn confirm(&self, profile: Profile, remove: bool, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let rows = self.picked();
        let (message, label) = if remove {
            (
                app_text!("profiles.delete_confirm", name = profile.name.as_str()),
                app_text!("profiles.delete"),
            )
        } else {
            (
                app_text!("profiles.apply_confirm", count = rows.len()),
                app_text!("personal.apply", count = rows.len()),
            )
        };
        Confirm::new(message, label, app_text!("common.actions.cancel"))
            .detail(if remove {
                app_text!("profiles.delete_note")
            } else {
                app_text!("profiles.apply_note")
            })
            .ask(window, cx, move |window, cx| {
                let _ = page.update(cx, |this, cx| {
                    let action = if remove {
                        Action::Remove(profile.clone())
                    } else {
                        Action::Apply(profile.clone(), rows.clone())
                    };
                    this.run(action, window, cx);
                });
            });
    }

    fn picked(&self) -> Vec<Row> {
        self.data
            .rows
            .iter()
            .filter(|r| r.selectable() && self.selected.contains(&r.id))
            .cloned()
            .collect()
    }

    pub fn actions(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.data.rows.is_empty() {
            return None;
        }
        let saving = self.data.current.is_none();
        let count = self.selected.len();
        let all = self.data.rows.iter().filter(|r| r.selectable()).count();
        Some(
            h_flex()
                .flex_wrap()
                .gap_2()
                .justify_between()
                .child(
                    Button::new("profile-all")
                        .small()
                        .ghost()
                        .disabled(self.busy || all == 0)
                        .label(if all != 0 && all == count {
                            app_text!("profiles.none")
                        } else {
                            app_text!("profiles.all")
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected.clear();
                            if count != all {
                                this.selected.extend(
                                    this.data
                                        .rows
                                        .iter()
                                        .filter(|r| r.selectable())
                                        .map(|r| r.id),
                                );
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("profile-commit")
                        .primary()
                        .label(if saving {
                            app_text!("profiles.save", count = count)
                        } else {
                            app_text!("personal.apply", count = count)
                        })
                        .disabled(count == 0 || self.busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(p) = &this.data.current {
                                this.confirm(p.clone(), false, window, cx);
                            } else {
                                let name = this.name.read(cx).value().trim().to_owned();
                                match profiles::capture(name, &this.picked()) {
                                    Ok(p) => this.run(Action::Save(p), window, cx),
                                    Err(_) => {
                                        this.error = Some(app_text!("profiles.invalid"));
                                        cx.notify();
                                    }
                                }
                            }
                        })),
                ),
        )
    }
}

fn note(row: &Row) -> SharedString {
    let status = match &row.status {
        Ok(s) => s,
        Err(_) => return app_text!("personal.read_error"),
    };
    let value = app_text!(&format!("state.{}", status.value.id()));
    let mut text = match row.target {
        Some(v) if v != status.value => {
            format!("{} → {}", value, app_text!(&format!("state.{}", v.id())))
        }
        _ => value.to_string(),
    };
    let blocked = match status.access {
        Access::Conflict => Some(app_text!("personal.conflict")),
        Access::Managed => Some(app_text!("personal.managed")),
        Access::IconsHidden => Some(app_text!("personal.icons_hidden")),
        Access::Unsupported => Some(app_text!("personal.unsupported")),
        Access::Ready if row.target.is_none() && !row.selectable() => {
            Some(app_text!("profiles.default"))
        }
        _ => None,
    };
    if let Some(reason) = blocked {
        text.push_str(&format!(" · {reason}"));
    }
    text.into()
}

impl Render for ProfilesPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_3();
        let mut bar = h_flex().flex_wrap().w_full().gap_2();
        if !self.data.names.is_empty() {
            let options = self
                .data
                .names
                .iter()
                .enumerate()
                .map(|(i, n)| SelectOption::new(i, n.clone()))
                .collect();
            let selected = self
                .data
                .current
                .as_ref()
                .and_then(|p| self.data.names.iter().position(|n| n == &p.name));
            bar = bar.child(
                Select::new("profile-select", options)
                    .placeholder(app_text!("profiles.choose"))
                    .accessibility_label(app_text!("profiles.choose"))
                    .w(rems(12.))
                    .selected(selected)
                    .disabled(self.busy)
                    .on_change(cx.listener(|this, i: &usize, window, cx| {
                        if let Some(n) = this.data.names.get(*i) {
                            this.run(Action::Open(Some(n.clone())), window, cx);
                        }
                    })),
            );
        }
        if self.data.current.is_some() || self.data.rows.is_empty() {
            bar = bar.child(
                Button::new("profile-new")
                    .outline()
                    .label(app_text!("profiles.new"))
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.run(Action::New, window, cx))),
            );
        }
        bar = bar.child(
            Button::new("profile-import")
                .outline()
                .label(app_text!("profiles.import"))
                .disabled(self.busy)
                .on_click(cx.listener(|this, _, window, cx| this.file(None, window, cx))),
        );
        if let Some(p) = &self.data.current {
            let export = p.clone();
            let del = p.clone();
            bar = bar
                .child(
                    Button::new("profile-export")
                        .outline()
                        .label(app_text!("profiles.export"))
                        .disabled(self.busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.file(Some(export.clone()), window, cx)
                        })),
                )
                .child(
                    Button::new("profile-delete")
                        .ghost()
                        .label(app_text!("profiles.delete"))
                        .disabled(self.busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.confirm(del.clone(), true, window, cx)
                        })),
                );
        }
        body = body.child(bar);
        if let Some(err) = &self.error {
            body = body.child(
                inset(cx).child(
                    SettingRow::new(app_text!("profiles.failed"))
                        .wide(true)
                        .note(err.clone()),
                ),
            );
        }
        if self.busy {
            return body.child(Spinner::new("profiles-loading").label(app_text!("reading")));
        }
        if self.data.rows.is_empty() {
            return body;
        }
        if self.data.current.is_none() {
            body = body
                .child(
                    inset(cx).child(
                        SettingRow::new(app_text!("profiles.name"))
                            .note(app_text!("profiles.name_note"))
                            .wide(true)
                            .control(
                                Input::new(&self.name)
                                    .accessibility_label(app_text!("profiles.name"))
                                    .w(rems(11.)),
                            ),
                    ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(app_text!("profiles.pick")),
                );
        } else {
            let changed = self.data.rows.iter().filter(|r| r.difference()).count();
            let ready = self.data.rows.iter().filter(|r| r.selectable()).count();
            body = body.child(
                inset(cx).child(
                    SettingRow::new(app_text!(
                        "profiles.summary",
                        count = self.data.rows.len(),
                        changed = changed
                    ))
                    .note(app_text!(
                        "profiles.ready",
                        ready = ready,
                        blocked = changed - ready
                    ))
                    .wide(true)
                    .control(
                        Button::new("profile-refresh")
                            .outline()
                            .small()
                            .label(app_text!("profiles.refresh"))
                            .on_click(cx.listener(|this, _, window, cx| this.read(window, cx))),
                    ),
                ),
            );
            if !self.data.report.is_empty() {
                let mut report = v_flex().gap_1().text_sm();
                for (id, outcome) in &self.data.report {
                    let outcome = match outcome {
                        Applied::Done => app_text!("personal.done"),
                        Applied::Failed(e) => app_text!("changes.error", reason = e.as_str()),
                        Applied::NotRun => app_text!("changes.not_run"),
                    };
                    report = report
                        .child(div().child(format!("{} · {outcome}", ChangesPage::label(*id))));
                }
                body = body.child(inset(cx).child(report));
            }
            body = body.child(
                Checkbox::new("profile-show-all")
                    .label(app_text!("profiles.show"))
                    .checked(self.all)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.all = *on;
                        cx.notify();
                    })),
            );
            if changed == 0 && !self.all {
                return body.child(div().text_sm().child(app_text!("profiles.matching")));
            }
        }
        let mut card = inset(cx).w_full().flex().flex_col().gap_2();
        for (index, r) in self
            .data
            .rows
            .iter()
            .filter(|r| self.all || r.target.is_none() || r.difference())
            .enumerate()
        {
            if index > 0 {
                card = card.child(separator(cx));
            }
            let id = r.id;
            let label = ChangesPage::label(id);
            card = card.child(
                SettingRow::new(label.clone())
                    .wide(true)
                    .note(note(r))
                    .control(
                        Checkbox::new(SharedString::from(format!("profile-{}", id.name())))
                            .accessibility_label(label)
                            .checked(self.selected.contains(&id))
                            .disabled(!r.selectable())
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                this.selected.retain(|s| *s != id);
                                if *on {
                                    this.selected.push(id);
                                }
                                cx.notify();
                            })),
                    ),
            );
        }
        body.child(card)
    }
}
