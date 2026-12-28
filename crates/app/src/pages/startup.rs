//! Startup changes are reviewed one at a time. No programs are launched.
use super::in_background;
use crate::app_text;
use anyhow::Result;
use gpui_kit::*;
use neo_ui::prelude::*;
use neo_ui::settings::SettingRow;
use neo_ui::{Select, SelectOption};
use sill_core::startup::{self, Access, Action as Operation, Inventory, Item};

#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn() -> Inventory,
    pub change: fn(&Item, Operation) -> Result<()>,
    pub settings: fn(&mut App),
}
impl Tool {
    pub const WINDOWS: Self = Self {
        read: startup::list,
        change: startup::change,
        settings: |cx| cx.open_url("ms-settings:startupapps"),
    };
}

pub struct StartupPage {
    tool: Tool,
    inventory: Inventory,
    filter: usize,
    error: Option<SharedString>,
    busy: bool,
    task: Option<Task<()>>,
}
impl StartupPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            inventory: Inventory::default(),
            filter: 0,
            error: None,
            busy: false,
            task: None,
        }
    }
    pub fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run(None, window, cx);
    }
    fn run(
        &mut self,
        edit: Option<(Item, Operation)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.error = None;
        self.busy = true;
        let tool = self.tool;
        self.task = Some(in_background(
            window,
            cx,
            move || {
                let out = edit.map(|(item, action)| (tool.change)(&item, action));
                (out, (tool.read)())
            },
            |this, (out, list), window, cx| {
                this.busy = false;
                this.inventory = list;
                match out {
                    Some(Err(e)) => this.error = Some(format!("{e:#}").into()),
                    Some(Ok(())) => Toast::success(app_text!("startup.done")).show(window, cx),
                    None => {}
                }
            },
        ));
    }
    fn confirm(&self, item: Item, action: Operation, window: &mut Window, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        let label = app_text!(&format!("startup.{}", action.id()));
        let title = app_text!(
            "startup.confirm",
            action = label.as_ref(),
            name = item.name.as_str()
        );
        let path = item.path.as_deref().unwrap_or_default();
        Confirm::new(title, label, app_text!("common.actions.cancel"))
            .detail(format!("{}\n{path}", app_text!("startup.detail")))
            .ask(window, cx, move |window, cx| {
                let _ = page.update(cx, |this, cx| {
                    this.run(Some((item.clone(), action)), window, cx)
                });
            });
    }

    fn row(&self, item: &Item, cx: &mut Context<Self>) -> Div {
        let state = match item.enabled {
            Some(true) => app_text!("startup.enabled"),
            Some(false) => app_text!("startup.disabled"),
            None => app_text!("startup.unknown"),
        };
        let source = app_text!(&format!("startup.{}", item.source.id()));
        let mut notes = vec![state, source];
        if item.missing {
            notes.push(app_text!("startup.missing"));
        }
        match item.access {
            Access::Machine => notes.push(app_text!("startup.read_only")),
            Access::Managed => notes.push(app_text!("personal.managed")),
            Access::Unknown => notes.push(app_text!("startup.unsupported")),
            Access::Conflict => notes.push(app_text!("personal.conflict")),
            Access::Ready if item.saved => notes.push(app_text!("startup.saved")),
            _ => {}
        }
        let mut row = SettingRow::new(item.name.clone()).wide(true).note(
            notes
                .iter()
                .map(|s| s.as_ref())
                .collect::<Vec<&str>>()
                .join(" · "),
        );
        if let Some(action) = item.action() {
            let target = item.clone();
            row = row.control(
                Button::new(SharedString::from(format!("startup-{}", item.id)))
                    .small()
                    .outline()
                    .disabled(self.busy)
                    .label(app_text!(&format!("startup.{}", action.id())))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.confirm(target.clone(), action, w, cx)
                    })),
            );
        }
        let mut card = inset(cx).flex().flex_col().w_full().gap_1().child(row);
        let secondary = |s: SharedString| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(s)
        };
        if let Some(path) = &item.path {
            card = card.child(secondary(path.clone().into()));
        }
        let description = [item.company.as_deref(), item.description.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
        if !description.is_empty() {
            card = card.child(secondary(description.into()));
        }
        card
    }
}

impl Render for StartupPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().w_full().gap_3();
        let items = &self.inventory.items;
        let enabled = items.iter().filter(|i| i.enabled == Some(true)).count();
        let missing = items.iter().filter(|i| i.missing).count();
        let labels = [
            "all",
            "enabled",
            "disabled",
            "filter_missing",
            "filter_saved",
        ]
        .map(|key| app_text!(&format!("startup.{key}")));
        let choose = cx.listener(|this, index: &usize, _, cx| {
            this.filter = *index;
            cx.notify();
        });
        let filters = if window.viewport_size().width < px(920.) {
            let options = labels
                .into_iter()
                .enumerate()
                .map(|(ix, label)| SelectOption::new(ix, label))
                .collect();
            Select::new("startup-compact", options)
                .selected(Some(self.filter))
                .accessibility_label(app_text!("startup.filter"))
                .w(rems(11.))
                .on_change(choose)
                .into_any_element()
        } else {
            let mut tabs = Segmented::new("startup-filter")
                .trough()
                .small()
                .selected_index(self.filter);
            for label in labels {
                tabs = tabs.child(label);
            }
            tabs.on_click(choose).into_any_element()
        };
        body = body
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .justify_between()
                    .child(filters)
                    .child(
                        Button::new("startup-refresh")
                            .small()
                            .outline()
                            .label(app_text!("profiles.refresh"))
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
                    ),
            )
            .child(
                inset(cx).child(
                    SettingRow::new(app_text!(
                        "startup.summary",
                        total = items.len(),
                        enabled = enabled,
                        missing = missing
                    ))
                    .note(app_text!("startup.about"))
                    .wide(true)
                    .control(
                        Button::new("startup-settings")
                            .small()
                            .outline()
                            .label(app_text!("startup.settings"))
                            .on_click(cx.listener(|this, _, _, cx| (this.tool.settings)(cx))),
                    ),
                ),
            );
        if self.busy {
            return body.child(Spinner::new("startup-loading").label(app_text!("reading")));
        }
        if let Some(e) = &self.error {
            body = body.child(
                inset(cx).child(SettingRow::new(app_text!("profiles.failed")).note(e.clone())),
            );
        }
        for err in &self.inventory.errors {
            body = body.child(
                div()
                    .text_sm()
                    .child(format!("{} · {err}", app_text!("personal.read_error"))),
            );
        }
        let mut any = false;
        for item in items.iter().filter(|i| match self.filter {
            1 => i.enabled == Some(true),
            2 => i.enabled == Some(false),
            3 => i.missing,
            4 => i.saved,
            _ => true,
        }) {
            any = true;
            body = body.child(self.row(item, cx));
        }
        if !any {
            body = body.child(div().text_sm().child(app_text!("startup.empty")));
        }
        body
    }
}
