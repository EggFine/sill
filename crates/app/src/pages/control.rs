//! Lightweight tray window with its own mixer. Only the wake lease outlives the window.
use super::{audio::AudioPage, in_background};
use crate::{app_text, nav::Page, shell::Tools};
use anyhow::Result;
use gpui_kit::*;
use neo_ui::prelude::*;
use sill_core::{
    controls::{self, Pin, Wake},
    layouts::Window as Target,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

#[derive(Clone, Copy)]
pub struct Tool {
    pub load: fn() -> Vec<String>,
    pub save: fn(&[String]) -> Result<()>,
    pub wake: fn(u32) -> Result<Wake>,
    pub active: fn() -> Option<Target>,
    pub pins: fn(Option<Target>) -> Vec<(Target, Pin)>,
    pub toggle: fn(&Target, bool) -> Result<()>,
    pub scenes: fn() -> Result<Vec<String>>,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        load: controls::order,
        save: controls::save,
        wake: Wake::start,
        active: controls::foreground,
        pins: controls::targets,
        toggle: controls::toggle,
        scenes: || {
            Ok(sill_core::scenes::list()?
                .into_iter()
                .map(|s| s.name)
                .collect())
        },
    };
    #[cfg(test)]
    pub const TEST: Self = Self {
        load: || controls::ITEMS.map(str::to_owned).to_vec(),
        save: |_| Ok(()),
        wake: |_| anyhow::bail!("mock"),
        active: || None,
        pins: |_| vec![],
        toggle: |_, _| panic!("pin"),
        scenes: || Ok(vec!["Office".into()]),
    };
}
type Lease = Rc<RefCell<Option<Wake>>>;
#[derive(Default)]
pub struct Host {
    pub handle: Option<AnyWindowHandle>,
    pub opening: bool,
    pub lease: Lease,
}
pub struct Go(pub Page, pub Option<String>);
pub struct Center {
    tool: Tool,
    order: Vec<String>,
    sorting: bool,
    mixer: Entity<AudioPage>,
    lease: Lease,
    pins: Vec<(Target, Pin)>,
    scenes: Vec<String>,
    message: Option<SharedString>,
    task: Option<Task<()>>,
    timer: Option<Task<()>>,
}
impl EventEmitter<Go> for Center {}
impl Center {
    pub fn open(
        tools: Tools,
        lease: Lease,
        cx: &mut App,
    ) -> Task<Result<(AnyWindowHandle, Entity<Self>)>> {
        let active = (tools.control.active)();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(466.), px(568.)), cx)),
            window_min_size: Some(size(px(380.), px(360.))),
            titlebar: Some(TitlebarOptions {
                title: Some("Sill".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |w, cx| {
            let mixer = cx.new(|_| AudioPage::new(tools.audio));
            mixer.update(cx, |v, cx| v.read(w, cx));
            cx.new(|cx| {
                let mut this = Self {
                    tool: tools.control,
                    order: vec![],
                    sorting: false,
                    mixer,
                    lease,
                    pins: vec![],
                    scenes: vec![],
                    message: None,
                    task: None,
                    timer: None,
                };
                this.read(active, None, w, cx);
                this.tick(w, cx);
                this
            })
        })
    }
    fn tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.timer = None;
        if self
            .lease
            .borrow()
            .as_ref()
            .is_some_and(|v| v.minutes() > 0)
        {
            self.timer = Some(cx.spawn_in(w, async move |view, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                let _ = view.update_in(cx, |this, w, cx| {
                    this.tick(w, cx);
                    cx.notify();
                });
            }));
        }
    }
    fn read(
        &mut self,
        front: Option<Target>,
        change: Option<(Target, bool)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.task.is_some() {
            return;
        }
        let tool = self.tool;
        self.task = Some(in_background(
            w,
            cx,
            move || {
                let result = change.map(|(v, on)| (tool.toggle)(&v, on)).transpose();
                (result, (tool.load)(), (tool.pins)(front), (tool.scenes)())
            },
            |this, (r, order, pins, names), _, _| {
                this.task = None;
                this.order = order;
                this.pins = pins;
                this.message = r
                    .err()
                    .or_else(|| names.as_ref().err().map(|e| anyhow::anyhow!("{e:#}")))
                    .map(|e| format!("{e:#}").into());
                this.scenes = names.unwrap_or_default();
            },
        ));
    }
    fn jump(
        id: String,
        page: Page,
        scene: Option<String>,
        label: SharedString,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(SharedString::from(id))
            .small()
            .outline()
            .label(label)
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(Go(page, scene.clone()));
            }))
    }
}
impl Render for Center {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_3().p_4().w_full().child(
            h_flex()
                .justify_between()
                .child(
                    div()
                        .font_semibold()
                        .text_lg()
                        .child(app_text!("control.panel")),
                )
                .child(Self::jump(
                    "control-full".into(),
                    Page::Quick,
                    None,
                    app_text!("control.main"),
                    cx,
                )),
        );
        if let Some(e) = &self.message {
            body = body.child(div().text_sm().child(e.clone()));
        }
        let mut shortcuts = h_flex().flex_wrap().gap_1();
        for (i, key) in self.order.iter().enumerate() {
            if let Some(page) = Page::from_id(key) {
                let title = if page == Page::Home {
                    app_text!("quick.search")
                } else {
                    page.title()
                };
                if self.sorting {
                    shortcuts = shortcuts.child(
                        Button::new(("raise", i))
                            .small()
                            .outline()
                            .disabled(i == 0)
                            .label(format!("↑ {title}"))
                            .tooltip(app_text!("control.raise"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if i > 0 {
                                    let mut next = this.order.clone();
                                    next.swap(i, i - 1);
                                    match (this.tool.save)(&next) {
                                        Ok(()) => this.order = next,
                                        Err(e) => this.message = Some(e.to_string().into()),
                                    }
                                    cx.notify();
                                }
                            })),
                    );
                } else {
                    shortcuts = shortcuts.child(Self::jump(
                        format!("control-{key}"),
                        page,
                        None,
                        title,
                        cx,
                    ));
                }
            }
        }
        body = body.child(
            shortcuts.child(
                Button::new("reorder")
                    .small()
                    .ghost()
                    .label(if self.sorting {
                        app_text!("control.finish")
                    } else {
                        app_text!("control.order")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sorting = !this.sorting;
                        cx.notify();
                    })),
            ),
        );
        if !self.scenes.is_empty() {
            let mut row = h_flex()
                .flex_wrap()
                .gap_1()
                .child(div().text_sm().child(Page::Scenes.title()));
            for (i, name) in self.scenes.iter().enumerate() {
                row = row.child(Self::jump(
                    format!("control-scene-{i}"),
                    Page::Scenes,
                    Some(name.clone()),
                    name.clone().into(),
                    cx,
                ));
            }
            body = body.child(row);
        }
        let left = self.lease.borrow().as_ref().map_or(0, Wake::minutes);
        let mut awake = h_flex()
            .gap_1()
            .flex_wrap()
            .child(div().text_sm().child(app_text!("control.keep")));
        if left > 0 {
            awake = awake.child(
                Button::new("wake-off")
                    .small()
                    .primary()
                    .label(app_text!("control.end", n = left))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.lease.borrow_mut().take();
                        this.timer = None;
                        cx.notify();
                    })),
            );
        } else {
            for n in [15_u32, 60, 120] {
                awake = awake.child(
                    Button::new(("wake", n))
                        .small()
                        .outline()
                        .label(app_text!("control.min", n = n))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            match (this.tool.wake)(n) {
                                Ok(v) => {
                                    *this.lease.borrow_mut() = Some(v);
                                    this.tick(w, cx);
                                }
                                Err(e) => this.message = Some(e.to_string().into()),
                            }
                            cx.notify();
                        })),
                );
            }
        }
        body = body.child(inset(cx).child(awake)).child(
            Button::new("theme")
                .small()
                .ghost()
                .label(app_text!("control.theme"))
                .on_click(|_, _, cx| {
                    let look = neo_look::chosen(cx);
                    let mode = if look.mode().is_dark() {
                        neo_look::Mode::Light
                    } else {
                        neo_look::Mode::Dark
                    };
                    neo_look::choose(look.with_mode(mode), cx);
                    cx.refresh_windows();
                }),
        );
        body = body.child(self.mixer.clone()).child(
            h_flex()
                .justify_between()
                .child(div().font_semibold().child(app_text!("control.list")))
                .child(
                    Button::new("refresh-pin")
                        .small()
                        .outline()
                        .label(app_text!("profiles.refresh"))
                        .on_click(cx.listener(|this, _, w, cx| this.read(None, None, w, cx))),
                ),
        );
        if self.pins.is_empty() {
            body = body.child(div().text_sm().child(app_text!("control.none")));
        }
        for (i, (target, pin)) in self.pins.iter().enumerate() {
            let title = match pin {
                Pin::Available => app_text!("control.pin"),
                Pin::Owned => app_text!("control.unpin"),
                Pin::External => app_text!("control.owned"),
            };
            let on = *pin == Pin::Available;
            let row = target.clone();
            body = body.child(
                h_flex()
                    .justify_between()
                    .gap_1()
                    .child(div().flex_1().min_w_0().text_sm().truncate().child(format!(
                        "{} ({}, {})",
                        target.title, target.frame.x, target.frame.y
                    )))
                    .child(
                        Button::new(("pin", i))
                            .small()
                            .outline()
                            .label(title)
                            .disabled(self.task.is_some() || *pin == Pin::External)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.read(Some(row.clone()), Some((row.clone(), on)), w, cx)
                            })),
                    ),
            );
        }
        div()
            .id("control-scroll")
            .size_full()
            .overflow_y_scroll()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(cx.theme().font_family.clone())
            .child(body)
    }
}
