//! Tray and hotkeys only request navigation. All mutating controls stay in their pages.
use super::in_background;
use crate::{app_text, nav::Page};
use anyhow::Result;
use futures::{
    StreamExt,
    channel::mpsc::{self, UnboundedReceiver, UnboundedSender},
};
use gpui_kit::{base::input::InputState, *};
use neo_desktop::{
    AppIdentity,
    tray::{TrayEvent, TrayHost, TrayMenuEntry, TrayMenuSpec},
};
use neo_ui::{Input, prelude::*, settings::SettingRow};
use sill_core::quick::{self, Listener, Preferences};

const ID: AppIdentity = AppIdentity::new("EggFine.Sill", "sill", "Sill").with_icons(
    include_bytes!("../../assets/icon.png"),
    include_bytes!("../../assets/icon.ico"),
);
const TARGETS: [Page; quick::SLOTS] = [
    Page::Quick,
    Page::Home,
    Page::Scenes,
    Page::Audio,
    Page::Layouts,
    Page::Files,
];
pub struct Open(pub Page);
type Register = fn(&Preferences, UnboundedSender<usize>) -> Result<Option<Listener>>;
#[derive(Clone, Copy)]
pub struct Tool {
    pub read: fn() -> Result<Preferences>,
    pub save: fn(&Preferences) -> Result<()>,
    pub register: Register,
    pub tray: fn(AppIdentity, TrayMenuSpec) -> (TrayHost, UnboundedReceiver<TrayEvent>),
    pub show: fn(&Window),
    pub hide: fn(&Window) -> bool,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        read: quick::load,
        save: quick::save,
        register: |prefs, tx| {
            prefs.register(move |n| {
                let _ = tx.unbounded_send(n);
            })
        },
        tray: TrayHost::start,
        show: neo_desktop::window::restore_and_focus,
        hide: neo_desktop::window::hide_to_tray,
    };
}
fn title(target: Page) -> SharedString {
    match target {
        Page::Home => app_text!("quick.search"),
        Page::Quick => app_text!("quick.launch"),
        _ => target.title(),
    }
}
fn menu() -> TrayMenuSpec {
    let mut items = vec![
        TrayMenuEntry::default_action("quick", app_text!("quick.open").to_string()),
        TrayMenuEntry::Separator,
    ];
    items.extend(
        TARGETS[1..]
            .iter()
            .map(|&p| TrayMenuEntry::action(p.id(), title(p).to_string())),
    );
    items.extend([
        TrayMenuEntry::Separator,
        TrayMenuEntry::action("exit", app_text!("quick.exit").to_string()),
    ]);
    TrayMenuSpec::new("Sill", items)
}
pub struct QuickPage {
    tool: Tool,
    prefs: Preferences,
    fields: Vec<Entity<InputState>>,
    want_tray: bool,
    ready: bool,
    requested: bool,
    tray: Option<TrayHost>,
    tray_task: Option<Task<()>>,
    listener: Option<Listener>,
    keys_task: Option<Task<()>>,
    loading: Option<Task<()>>,
    error: Option<SharedString>,
    saved: bool,
}
impl EventEmitter<Open> for QuickPage {}
impl QuickPage {
    pub fn new(tool: Tool) -> Self {
        Self {
            tool,
            prefs: Preferences::default(),
            fields: vec![],
            want_tray: false,
            ready: false,
            requested: false,
            tray: None,
            tray_task: None,
            listener: None,
            keys_task: None,
            loading: None,
            error: None,
            saved: false,
        }
    }
    fn fields(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.ready && self.fields.is_empty() {
            self.fields = self
                .prefs
                .keys
                .iter()
                .map(|s| cx.new(|cx| InputState::new(w, cx).default_value(s.clone())))
                .collect();
            for field in &self.fields {
                cx.subscribe(
                    field,
                    |this, _, event: &gpui_kit::base::input::InputEvent, cx| {
                        if matches!(event, gpui_kit::base::input::InputEvent::Change) {
                            this.saved = false;
                            cx.notify();
                        }
                    },
                )
                .detach();
            }
        }
    }
    pub fn read(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.requested = true;
        self.fields(w, cx);
        cx.notify();
    }
    pub fn init(&mut self, visible: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.requested = visible;
        if self.loading.is_some() || !self.fields.is_empty() {
            return;
        }
        let read = self.tool.read;
        self.loading = Some(in_background(w, cx, read, |this, result, w, cx| {
            this.loading = None;
            let prefs = result.unwrap_or_else(|e| {
                this.error = Some(format!("{e:#}").into());
                Preferences::default()
            });
            this.want_tray = prefs.tray;
            if let Err(e) = this.bind(&prefs, w, cx) {
                this.error = Some(format!("{e:#}").into());
            }
            this.prefs = prefs;
            this.ready = true;
            if this.requested {
                this.fields(w, cx);
            }
            this.sync_tray(w, cx);
        }));
    }
    pub fn failed(&mut self, cx: &mut Context<Self>) {
        self.error = Some(app_text!("control.failed"));
        cx.notify();
    }
    fn open(&self, page: Page, w: &Window, cx: &mut Context<Self>) {
        if page != Page::Quick {
            (self.tool.show)(w);
        }
        cx.emit(Open(page));
    }
    fn bind(&mut self, prefs: &Preferences, w: &Window, cx: &mut Context<Self>) -> Result<()> {
        self.keys_task = None;
        self.listener = None;
        let (tx, mut events) = mpsc::unbounded();
        self.listener = (self.tool.register)(prefs, tx)?;
        if self.listener.is_some() {
            self.keys_task = Some(cx.spawn_in(w, async move |view, cx| {
                while let Some(slot) = events.next().await {
                    if let Some(&page) = TARGETS.get(slot)
                        && view
                            .update_in(cx, |this, w, cx| this.open(page, w, cx))
                            .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        Ok(())
    }
    pub fn notify(&self, msg: &str) {
        if let Some(t) = self.tray.as_ref().filter(|t| t.is_ready()) {
            t.notify("Sill", msg);
        }
    }
    pub fn notify_scene(&self, name: &str) {
        if let Some(tray) = self.tray.as_ref().filter(|t| t.is_ready()) {
            tray.notify(
                "Sill",
                &app_text!("automation.suggest", name = name.to_string()),
            );
        }
    }
    fn sync_tray(&mut self, w: &Window, cx: &mut Context<Self>) {
        if !self.prefs.tray {
            self.tray_task = None;
            self.tray = None;
            return;
        }
        if self.tray.is_some() {
            return;
        }
        let (tray, mut rx) = (self.tool.tray)(ID, menu());
        self.tray = Some(tray);
        self.tray_task = Some(cx.spawn_in(w, async move |view, cx| {
            while let Some(event) = rx.next().await {
                if view
                    .update_in(cx, |this, w, cx| match event {
                        TrayEvent::Activated => this.open(Page::Quick, w, cx),
                        TrayEvent::MenuAction(ref id) if id == "exit" => cx.quit(),
                        TrayEvent::MenuAction(ref id) => {
                            if let Some(page) = Page::from_id(id).filter(|p| TARGETS.contains(p)) {
                                this.open(page, w, cx);
                            }
                        }
                        TrayEvent::TaskbarRecreated => cx.notify(),
                        _ => {}
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }
    fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let next = Preferences {
            tray: self.want_tray,
            keys: std::array::from_fn(|i| self.fields[i].read(cx).value().trim().to_owned()),
        };
        self.error = None;
        self.saved = false;
        if let Err(e) = next.validate() {
            self.error = Some(e.to_string().into());
        } else if let Err(e) = self
            .bind(&next, w, cx)
            .and_then(|_| (self.tool.save)(&next))
        {
            let old = self.prefs.clone();
            let rollback = self.bind(&old, w, cx);
            self.error = Some(
                match rollback {
                    Ok(()) => format!("{e:#}"),
                    Err(old) => format!("{e:#} · {old:#}"),
                }
                .into(),
            );
        } else {
            self.prefs = next;
            self.sync_tray(w, cx);
            self.saved = true;
        }
        cx.notify();
    }
}
impl Render for QuickPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(tray) = &self.tray {
            tray.update_menu(menu());
        }
        let mut shortcuts = h_flex().w_full().flex_wrap().gap_2().child(
            Button::new("open-center")
                .primary()
                .small()
                .label(app_text!("control.open"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Open(Page::Quick)))),
        );
        for &page in &TARGETS[1..] {
            shortcuts = shortcuts.child(
                Button::new(SharedString::from(format!("jump-{}", page.id())))
                    .small()
                    .outline()
                    .icon(page.icon())
                    .label(title(page))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(Open(page)))),
            );
        }
        let mut body = v_flex().w_full().gap_3().child(shortcuts);
        if self.fields.is_empty() {
            return body.child(div().text_sm().child(app_text!("reading")));
        }
        let mut bar = h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("quick-save")
                    .small()
                    .primary()
                    .label(app_text!("quick.apply"))
                    .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
            )
            .child(
                Button::new("quick-clear")
                    .small()
                    .outline()
                    .label(app_text!("quick.reset"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        for field in &this.fields {
                            field.update(cx, |s, cx| s.set_value("", w, cx));
                        }
                        this.saved = false;
                        cx.notify();
                    })),
            );
        if self.tray.is_some() {
            bar = bar.child(
                Button::new("quick-hide")
                    .small()
                    .outline()
                    .label(app_text!("quick.hide"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        if !this.tray.as_ref().is_some_and(TrayHost::is_ready)
                            || !(this.tool.hide)(w)
                        {
                            this.error = Some(app_text!("quick.wait"));
                            cx.notify();
                        }
                    })),
            );
        }
        body = body
            .child(
                inset(cx).child(
                    SettingRow::new(app_text!("quick.tray"))
                        .wide(true)
                        .note(app_text!("quick.tray_note"))
                        .control(
                            Switch::new("quick-tray")
                                .accessibility_label(app_text!("quick.tray"))
                                .checked(self.want_tray)
                                .on_click(cx.listener(|this, v: &bool, _, cx| {
                                    this.want_tray = *v;
                                    this.saved = false;
                                    cx.notify();
                                })),
                        ),
                ),
            )
            .child(bar);
        if let Some(error) = &self.error {
            body = body.child(
                inset(cx).child(SettingRow::new(app_text!("quick.error")).note(error.clone())),
            );
        } else if self.saved {
            body = body.child(div().text_sm().child(app_text!("quick.saved")));
        }
        body = body
            .child(div().font_semibold().child(app_text!("quick.hotkeys")))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("quick.hint")),
            );
        let mut list = inset(cx).w_full().flex().flex_col().gap_2();
        for (i, &page) in TARGETS.iter().enumerate() {
            if i > 0 {
                list = list.child(separator(cx));
            }
            list = list.child(
                SettingRow::new(title(page)).wide(true).control(
                    Input::new(&self.fields[i])
                        .w(rems(13.))
                        .accessibility_label(title(page)),
                ),
            );
        }
        body.child(list)
    }
}
