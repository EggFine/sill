use crate::app_text;
use anyhow::Result;
use futures::{
    StreamExt,
    channel::mpsc::{self, UnboundedSender},
};
use gpui_kit::{base::input::InputState, *};
use neo_ui::{Input, prelude::*, settings::SettingRow};
use sill_core::clipboard::{self, History, Policy, Shortcut};
use std::time::{Duration, Instant};
#[derive(Clone, Copy)]
pub struct Tool {
    policy: fn() -> Result<Policy>,
    save: fn(&Policy) -> Result<()>,
    sequence: fn() -> u32,
    sample: fn(u32, &Policy) -> Option<String>,
    copy: fn(String, &mut App),
    bind: fn(Policy, UnboundedSender<bool>) -> Result<Shortcut>,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        policy: clipboard::policy,
        save: clipboard::save,
        sequence: clipboard::sequence,
        sample: clipboard::read,
        copy: |s, cx| cx.write_to_clipboard(ClipboardItem::new_string(s)),
        bind: |p, tx| {
            clipboard::bind(p, move |ok| {
                let _ = tx.unbounded_send(ok);
            })
        },
    };
    #[cfg(test)]
    pub const TEST: Self = Self {
        policy: || Ok(Policy::default()),
        save: |_| Ok(()),
        sequence: || panic!("clipboard access while disabled"),
        sample: |_, _| panic!("off"),
        copy: |_, _| panic!("unexpected copy"),
        bind: |_, _| anyhow::bail!("mock"),
    };
}
pub struct ClipboardPage {
    tool: Tool,
    history: History,
    policy: Policy,
    query: Option<Entity<InputState>>,
    apps: Option<Entity<InputState>>,
    listener: Option<Shortcut>,
    status: Option<Task<()>>,
    watch: Option<Task<()>>,
    message: Option<SharedString>,
    bad: bool,
}
impl ClipboardPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            history: History::default(),
            policy: Default::default(),
            query: None,
            apps: None,
            listener: None,
            status: None,
            watch: None,
            message: None,
            bad: false,
        }
    }
    pub fn active(&self) -> bool {
        self.watch.is_some()
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.query.is_some() {
            return;
        }
        let Ok(policy) = (self.tool.policy)() else {
            self.bad = true;
            cx.notify();
            return;
        };
        self.bad = false;
        self.policy = policy;
        let field = cx.new(|cx| InputState::new(w, cx));
        cx.observe(&field, |_, _, cx| cx.notify()).detach();
        self.query = Some(field);
        self.apps = Some(
            cx.new(|cx| InputState::new(w, cx).default_value(self.policy.excluded.join(", "))),
        );
        cx.notify();
    }
    fn clear(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.history.clear();
        self.message = None;
        if let Some(f) = &self.query {
            f.update(cx, |s, cx| s.set_value("", w, cx));
        }
        if self.active() {
            self.watch = None;
            self.enable(true, w, cx);
        }
        cx.notify();
    }
    fn enable(&mut self, on: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.watch = None;
        if !on {
            self.clear(w, cx);
            return;
        }
        let tool = self.tool;
        let policy = self.policy.clone();
        // Establish a baseline without reading the text copied before consent.
        let mut last = (tool.sequence)();
        self.watch = Some(cx.spawn_in(w, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                let seq = (tool.sequence)();
                let value = if seq != 0 && seq != last {
                    last = seq;
                    let p = policy.clone();
                    cx.background_executor()
                        .spawn(async move { (tool.sample)(seq, &p) })
                        .await
                } else {
                    None
                };
                if view
                    .update_in(cx, |this, _, cx| {
                        let now = Instant::now();
                        let expired = this.history.expire(&this.policy, now);
                        if let Some(s) = value {
                            this.history.push(s, now);
                            cx.notify();
                        } else if expired {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }
    fn bind(&mut self, on: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.listener = None;
        self.status = None;
        self.message = None;
        if on {
            let (tx, mut rx) = mpsc::unbounded();
            match (self.tool.bind)(self.policy.clone(), tx) {
                Ok(l) => {
                    self.listener = Some(l);
                    self.status = Some(cx.spawn_in(w, async move |view, cx| {
                        while let Some(ok) = rx.next().await {
                            if view
                                .update_in(cx, |this, _, cx| {
                                    this.message = (!ok).then(|| app_text!("clip.error"));
                                    cx.notify();
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    }));
                }
                Err(e) => self.message = Some(e.to_string().into()),
            }
        }
        cx.notify();
    }
    fn update_policy(&mut self, minutes: u32, text: &str, w: &mut Window, cx: &mut Context<Self>) {
        let r = Policy::parse(minutes, text).and_then(|p| {
            (self.tool.save)(&p)?;
            Ok(p)
        });
        match r {
            Ok(p) => {
                // Applying exclusions explicitly also clears history if unchanged.
                let changed =
                    p.excluded != self.policy.excluded || p.minutes == self.policy.minutes;
                self.policy = p;
                if changed {
                    self.clear(w, cx);
                    if self.listener.is_some() {
                        self.bind(true, w, cx);
                    }
                }
                self.history.expire(&self.policy, Instant::now());
                self.message = Some(app_text!("personal.done"));
            }
            Err(e) => self.message = Some(e.to_string().into()),
        }
        cx.notify();
    }
}
impl Render for ClipboardPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = v_flex().gap_3().w_full();
        if self.bad {
            return body.child(app_text!("clip.blocked"));
        }
        let (Some(query), Some(apps)) = (&self.query, &self.apps) else {
            return body;
        };
        for (i, (label, note, on)) in [
            (
                app_text!("clip.enable"),
                app_text!("clip.privacy"),
                self.active(),
            ),
            (
                app_text!("clip.plain"),
                app_text!("clip.plain_hint"),
                self.listener.is_some(),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            body = body.child(
                inset(cx).child(
                    SettingRow::new(label.clone())
                        .wide(true)
                        .note(note)
                        .control(
                            Switch::new(if i == 0 { "clip-enable" } else { "clip-bind" })
                                .accessibility_label(label)
                                .checked(on)
                                .on_click(cx.listener(move |this, on: &bool, w, cx| {
                                    if i == 0 {
                                        this.enable(*on, w, cx)
                                    } else {
                                        this.bind(*on, w, cx)
                                    }
                                })),
                        ),
                ),
            );
        }
        let mut times = h_flex()
            .gap_2()
            .flex_wrap()
            .child(div().text_sm().child(app_text!("clip.ttl")));
        for n in [5u32, 30, 60] {
            times = times.child(
                Button::new(("expiry", n))
                    .small()
                    .outline()
                    .disabled(self.policy.minutes == n)
                    .label(app_text!("control.min", n = n))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.update_policy(n, &this.policy.excluded.join(","), w, cx)
                    })),
            );
        }
        body = body
            .child(times)
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .child(app_text!("clip.ignored")),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("clip.source")),
            )
            .child(
                Input::new(apps)
                    .w_full()
                    .accessibility_label(app_text!("clip.ignored")),
            )
            .child(
                Button::new("clip-policy")
                    .small()
                    .outline()
                    .label(app_text!("clip.apply"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        if let Some(f) = &this.apps {
                            let text = f.read(cx).value().to_string();
                            this.update_policy(this.policy.minutes, &text, w, cx);
                        }
                    })),
            );
        if let Some(m) = &self.message {
            body = body.child(div().text_sm().child(m.clone()));
        }
        if !self.active() {
            return body.child(div().text_sm().child(app_text!("clip.off")));
        }
        body = body.child(
            h_flex()
                .gap_2()
                .child(
                    div().flex_1().child(
                        Input::new(query)
                            .w_full()
                            .accessibility_label(app_text!("clip.find")),
                    ),
                )
                .child(
                    Button::new("clip-clear")
                        .small()
                        .outline()
                        .label(app_text!("clip.clear"))
                        .on_click(cx.listener(|_, _, w, cx| {
                            let view = cx.weak_entity();
                            Confirm::new(
                                app_text!("clip.clear_note"),
                                app_text!("clip.clear"),
                                app_text!("common.actions.cancel"),
                            )
                            .ask(w, cx, move |w, cx| {
                                let _ = view.update(cx, |this, cx| this.clear(w, cx));
                            });
                        })),
                ),
        );
        let q = query.read(cx).value();
        let mut found = false;
        for item in self.history.search(&q) {
            found = true;
            let id = item.id;
            let snippet = item
                .text
                .chars()
                .take(150)
                .collect::<String>()
                .replace(['\n', '\r'], " ");
            let bar = h_flex()
                .gap_1()
                .flex_wrap()
                .child(
                    Button::new(("copy", id))
                        .small()
                        .outline()
                        .label(app_text!("clip.copy"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.history.expire(&this.policy, Instant::now());
                            if let Some(entry) = this.history.search("").find(|v| v.id == id) {
                                (this.tool.copy)(entry.text.clone(), cx);
                                this.message = Some(app_text!("clip.copied"));
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new(("pin", id))
                        .small()
                        .ghost()
                        .label(if item.pinned {
                            app_text!("clip.unpin")
                        } else {
                            app_text!("clip.pin")
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.history.pin(id, Instant::now());
                            cx.notify();
                        })),
                )
                .child(
                    Button::new(("remove", id))
                        .small()
                        .ghost()
                        .label(app_text!("clip.remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.history.remove(id);
                            cx.notify();
                        })),
                );
            body = body.child(
                inset(cx).child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .child(div().text_sm().truncate().child(snippet))
                        .child(bar),
                ),
            );
        }
        if !found {
            body = body.child(app_text!("clip.empty"))
        }
        body
    }
}
