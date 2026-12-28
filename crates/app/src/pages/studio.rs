use super::{in_background, layouts::display_label};
use crate::app_text;
use anyhow::Result;
use gpui_kit::{base::input::InputState, *};
use neo_ui::{Checkbox, Input, prelude::*, settings::SettingRow};
use sill_core::{
    layouts::Rect,
    studio::{self, Draft, Edit, Library},
};
#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn() -> Result<Library>,
    pub apply: fn(&Library, Edit) -> Result<()>,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        read: studio::scan,
        apply: studio::apply,
    };
    #[cfg(test)]
    pub const TEST: Self = Self {
        read: || Ok(Library::default()),
        apply: |_, _| panic!("unreviewed change"),
    };
}
struct Drag {
    index: usize,
    start: Point<Pixels>,
    frame: Rect,
}
pub struct StudioPage {
    tool: Tool,
    data: Library,
    draft: Draft,
    name: Option<Entity<InputState>>,
    drag: Option<Drag>,
    front: usize,
    selected: Option<String>,
    task: Option<Task<()>>,
    message: Option<SharedString>,
}
impl StudioPage {
    pub fn new(tool: Tool) -> Self {
        let data = Library::default();
        Self {
            tool,
            draft: data.current(),
            data,
            name: None,
            drag: None,
            front: 0,
            selected: None,
            task: None,
            message: None,
        }
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.name.is_none() {
            let field = cx.new(|cx| InputState::new(w, cx));
            cx.observe(&field, |_, _, cx| cx.notify()).detach();
            self.name = Some(field);
        }
        self.run(None, w, cx);
    }
    fn run(&mut self, op: Option<Edit>, w: &mut Window, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let tool = self.tool;
        let shown = self.data.clone();
        self.drag = None;
        self.message = None;
        self.task = Some(in_background(
            w,
            cx,
            move || {
                if let Some(op) = op {
                    (tool.apply)(&shown, op)?;
                    Ok(((tool.read)()?, true))
                } else {
                    (tool.read)().map(|v| (v, false))
                }
            },
            |this, result, _, _| {
                this.task = None;
                match result {
                    Ok((lib, done)) => {
                        this.data = lib;
                        this.draft = this.data.current();
                        this.selected = None;
                        this.front = 0;
                        if done {
                            this.message = Some(app_text!("studio.done"))
                        }
                    }
                    Err(e) => this.message = Some(format!("{e:#}").into()),
                }
            },
        ));
    }
    fn op(
        &self,
        id: String,
        label: SharedString,
        edit: Edit,
        detail: Option<SharedString>,
        cx: &mut Context<Self>,
    ) -> Button {
        let disabled = self.task.is_some()
            || matches!(&edit,Edit::Save(n,_)|Edit::Copy(_,n)|Edit::Rename(_,n) if n.is_empty());
        Button::new(SharedString::from(id))
            .small()
            .outline()
            .label(label.clone())
            .disabled(disabled)
            .on_click(cx.listener(move |this, _, w, cx| {
                let edit = edit.clone();
                if let Some(text) = detail.clone() {
                    let view = cx.weak_entity();
                    Confirm::new(text, label.clone(), app_text!("common.actions.cancel")).ask(
                        w,
                        cx,
                        move |w, cx| {
                            let _ = view.update(cx, |this, cx| this.run(Some(edit.clone()), w, cx));
                        },
                    );
                } else {
                    this.run(Some(edit), w, cx);
                }
            }))
    }
    fn board(&self, k: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let s = &self.data.state.desktop.screens[k];
        let r = s.work;
        let scale = (290. / r.w.max(1) as f32).min(170. / r.h.max(1) as f32);
        let mut map = div()
            .id(("map", k))
            .relative()
            .overflow_hidden()
            .bg(cx.theme().sidebar)
            .border_1()
            .border_color(cx.theme().border)
            .rounded_md()
            .w(px(r.w as f32 * scale))
            .h(px(r.h as f32 * scale))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button != Some(MouseButton::Left) {
                    this.drag = None;
                    return;
                }
                if let Some(d) = &this.drag
                    && let Some(tile) = this.draft.tiles.get_mut(d.index)
                    && tile.display == Some(k)
                {
                    let delta = e.position - d.start;
                    tile.place(
                        r,
                        d.frame.x + ((delta.x.as_f32() / scale).round() as i32),
                        d.frame.y + ((delta.y.as_f32() / scale).round() as i32),
                    );
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            );
        let mut order = (0..self.draft.tiles.len()).collect::<Vec<_>>();
        order.sort_by_key(|i| *i == self.front);
        for i in order {
            let t = &self.draft.tiles[i];
            if t.display != Some(k) || !t.enabled || t.live.is_none() || !t.rect.valid() {
                continue;
            }
            let rect = t.rect;
            let front = i == self.front;
            map = map.child(
                div()
                    .id(("tile", i))
                    .absolute()
                    .cursor_pointer()
                    .rounded_sm()
                    .border_1()
                    .border_color(cx.theme().primary)
                    .bg(if front {
                        cx.theme().primary
                    } else {
                        cx.theme().background
                    })
                    .text_color(if front {
                        cx.theme().primary_foreground
                    } else {
                        cx.theme().foreground
                    })
                    .top(px((rect.y - r.y) as f32 * scale))
                    .left(px((rect.x - r.x) as f32 * scale))
                    .w(px((rect.w as f32 * scale).max(14.)))
                    .h(px((rect.h as f32 * scale).max(14.)))
                    .overflow_hidden()
                    .text_xs()
                    .px_1()
                    .child(format!("{}  {}", i + 1, self.draft.saved[i].title))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            this.drag = Some(Drag {
                                index: i,
                                start: e.position,
                                frame: rect,
                            });
                            this.front = i;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            );
        }
        v_flex()
            .gap_1()
            .child(div().text_sm().font_semibold().child(format!(
                "{}   {} × {}",
                display_label(&s.id),
                r.w,
                r.h
            )))
            .child(map)
    }
}
impl Render for StudioPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_3().w_full();
        let Some(input) = &self.name else { return body };
        let name = input.read(cx).value().trim().to_owned();
        let state = &self.data.state;
        let screens = &state.desktop.screens;
        let mut actions = h_flex().gap_2().flex_wrap().child(
            Button::new("studio-reload")
                .small()
                .outline()
                .label(app_text!("profiles.refresh"))
                .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
        );
        for (i, _) in state
            .slots
            .iter()
            .enumerate()
            .filter(|(_, v)| !v.is_empty())
        {
            let label = app_text!("layouts.slot", slot = i + 1);
            actions = actions.child(
                Button::new(("legacy", i))
                    .small()
                    .outline()
                    .label(label.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.draft = this.data.from_windows(&this.data.state.slots[i]);
                        this.selected = Some(label.to_string());
                        cx.notify();
                    })),
            );
        }
        body = body.child(actions);
        if let Some(m) = &self.message {
            body = body.child(div().text_sm().child(m.clone()));
        }
        if self.task.is_some() {
            return body.child(app_text!("reading"));
        }
        body = body
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Input::new(input)
                            .w(rems(16.))
                            .accessibility_label(app_text!("studio.name")),
                    )
                    .child(self.op(
                        "lib-save".into(),
                        app_text!("studio.save"),
                        Edit::Save(name.clone(), self.draft.clone()),
                        None,
                        cx,
                    )),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("studio.name")),
            );
        if !self.data.entries.is_empty() {
            body = body.child(div().font_semibold().child(app_text!("studio.saved")));
        }
        for (i, e) in self.data.entries.iter().enumerate() {
            let mut line = h_flex().flex_wrap().gap_1().child(
                Button::new(("preview", i))
                    .small()
                    .primary()
                    .label(app_text!("studio.edit"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let entry = &this.data.entries[i];
                        this.draft = this.data.draft(entry);
                        this.selected = Some(entry.name.clone());
                        this.front = 0;
                        this.message = None;
                        cx.notify();
                    })),
            );
            for (key, op) in [
                (if e.starred { "unstar" } else { "star" }, Edit::Star(i)),
                ("rename", Edit::Rename(i, name.clone())),
                ("copy", Edit::Copy(i, name.clone())),
                ("delete", Edit::Remove(i)),
            ] {
                let label = app_text!(&format!("studio.{key}"));
                line = line.child(self.op(
                    format!("{key}-{i}"),
                    label.clone(),
                    op,
                    (key == "delete").then(|| format!("{} · {}", label, e.name).into()),
                    cx,
                ));
            }
            body = body.child(
                inset(cx).child(
                    SettingRow::new(e.name.clone())
                        .wide(true)
                        .note(app_text!("layouts.count", count = e.windows.len()))
                        .control(line),
                ),
            );
        }
        body = body.child(
            div().font_semibold().child(
                self.selected
                    .clone()
                    .map(SharedString::from)
                    .unwrap_or_else(|| app_text!("studio.now")),
            ),
        );
        let mut maps = h_flex().flex_wrap().gap_3();
        for k in 0..screens.len() {
            maps = maps.child(self.board(k, cx));
        }
        body = body.child(maps).child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(if self.draft.tiles.is_empty() {
                    app_text!("studio.none")
                } else {
                    app_text!("studio.select")
                }),
        );
        for (i, t) in self.draft.tiles.iter().enumerate() {
            let src = &self.draft.saved[i];
            let mut line = h_flex().flex_wrap().gap_1().child(
                Checkbox::new(("use-window", i))
                    .checked(t.enabled)
                    .label(format!("{} · {}", i + 1, src.title))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.draft.tiles[i].enabled = *on;
                        this.front = i;
                        cx.notify();
                    })),
            );
            if t.live.is_none() {
                let candidates = self.data.candidates(&self.draft, i);
                line = line.child(if candidates.is_empty() {
                    app_text!("studio.missing")
                } else {
                    app_text!("studio.ambiguous")
                });
                for j in candidates {
                    let w = &state.desktop.windows[j];
                    line = line.child(
                        Button::new(SharedString::from(format!("pair-{i}-{j}")))
                            .small()
                            .outline()
                            .label(format!(
                                "#{} {} ({}, {})",
                                j + 1,
                                display_label(&w.screen.id),
                                w.frame.x,
                                w.frame.y
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.draft.tiles[i].live = Some(j);
                                this.front = i;
                                cx.notify();
                            })),
                    );
                }
            } else {
                line = line
                    .child(
                        Button::new(("front", i))
                            .small()
                            .outline()
                            .label(format!(
                                "#{}  ({}, {})  {} × {}",
                                t.live.unwrap_or_default() + 1,
                                t.rect.x,
                                t.rect.y,
                                t.rect.w,
                                t.rect.h
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.front = i;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(("unpair", i))
                            .small()
                            .ghost()
                            .label(app_text!("studio.reset"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.draft.tiles[i].live = None;
                                cx.notify();
                            })),
                    );
            }
            if t.display.is_none() {
                line = line.child(app_text!("studio.device"));
            }
            let from = t
                .display
                .map(|j| screens[j].work)
                .unwrap_or(src.screen.work);
            for (k, s) in screens.iter().enumerate() {
                line = line.child(
                    Button::new(SharedString::from(format!("dest-{i}-{k}")))
                        .small()
                        .outline()
                        .label(display_label(&s.id))
                        .disabled(t.display == Some(k) && t.rect.visible(screens))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.draft.tiles[i].retarget(k, from, &this.data.state.desktop.screens);
                            this.front = i;
                            cx.notify();
                        })),
                );
            }
            body = body.child(inset(cx).child(line));
        }
        match self.data.plan(&self.draft) {
            Ok(moves) if !moves.is_empty() => {
                body = body.child(self.op(
                    "place-windows".into(),
                    app_text!("studio.apply", count = moves.len()),
                    Edit::Place(self.draft.clone()),
                    Some(app_text!("studio.confirm")),
                    cx,
                ))
            }
            Err(e) => body = body.child(format!("{e:#}")),
            _ => {}
        }
        body
    }
}
