//! The home page and keyboard search share a catalogue of destinations.
use super::{changes::ChangesPage, in_background};
use crate::{app_text, nav::Page};
use anyhow::Result;
use gpui_kit::{
    assets::IconName,
    base::input::{InputEvent, InputState},
    *,
};
use neo_ui::prelude::*;
use neo_ui::{SearchField, Select, SelectOption, settings::SettingRow};
use sill_core::{
    changes::Id,
    home::{self, Command, Dashboard},
    personalization::Group,
    profiles,
    special::Feature,
};

#[derive(Clone, Copy)]
pub struct Tool {
    pub scan: fn() -> Dashboard,
    pub save: fn(Command) -> Result<()>,
}
impl Tool {
    pub const WINDOWS: Self = Self {
        scan: home::scan,
        save: home::save,
    };
}

#[derive(Clone)]
pub struct Route {
    pub page: Page,
    pub group: Option<Group>,
    pub profile: Option<String>,
}
impl Route {
    fn new(page: Page) -> Self {
        Self {
            page,
            group: None,
            profile: None,
        }
    }
}
struct Link {
    key: &'static str,
    title: SharedString,
    route: Route,
}
fn target(group: Group) -> Page {
    if Group::EXPLORER.contains(&group) {
        Page::Advanced
    } else if Group::QUIET.contains(&group) {
        Page::Quiet
    } else {
        Page::Personalization
    }
}
fn links() -> Vec<Link> {
    let mut all = Page::ALL
        .into_iter()
        .filter(|&p| p != Page::Home)
        .map(|p| Link {
            key: p.id(),
            title: p.title(),
            route: Route::new(p),
        })
        .collect::<Vec<_>>();
    for id in profiles::settings() {
        let route = match id {
            Id::Folder(_) => Route::new(Page::Folders),
            Id::Personal(s) => Route {
                group: Some(s.group()),
                ..Route::new(target(s.group()))
            },
            _ => continue,
        };
        all.push(Link {
            key: id.name(),
            title: ChangesPage::label(id),
            route,
        });
    }
    for f in Feature::ALL {
        let group = match f {
            Feature::Web => Group::SearchContent,
            Feature::Drives => Group::Navigation,
            Feature::Downloads => Group::Views,
        };
        all.push(Link {
            key: f.id(),
            title: ChangesPage::label(Id::Special(f)),
            route: Route {
                group: Some(group),
                ..Route::new(target(group))
            },
        });
    }
    all
}
fn matches_query(link: &Link, query: &str) -> bool {
    let extra = match link.key {
        "recovery" => "还原 备份 快照 回退 撤销 迁移 restore undo recovery backup migration",
        "batch" => {
            "重复 文件 整理 文件夹 空间 批量重命名 正则 rename batch regex duplicate size disk folder"
        }
        "clipboard" => "复制 粘贴 纯文本 剪贴板 历史 去重 clipboard plain text paste copy",
        "studio" => "布局库 显示器 多窗口 映射 拖动 还原 layouts monitors arrange",
        "scenes" => "模式 场景 一键 办公 游戏 影音 设备联动 work office game movie profile",
        "quick" => "快捷键 托盘 快捷操作 快速面板 快捷面板 hotkey shortcut tray",
        "automation" => {
            "设备联动 自动化 规则 时间 时段 应用 扩展坞 time schedule app rules 建议 推荐 显示器 耳机 自动切换 automation dock devices suggestions"
        }
        "about" => "版本 软件更新 升级 自动更新 version release update download",
        "files" => {
            "长路径 占用 文件锁 文件夹 拖入 粘贴 比较 校验 哈希 lock hash sha256 path compare folder paste"
        }
        "layouts" => {
            "显示器 屏幕 双屏 窗口 排列 找回窗口 跑到屏幕外 离屏 display screens monitor windows rescue offscreen recover"
        }
        "audio" => "声音 音量 扬声器 耳机 音频 输出 sound speaker headphones volume mixer",
        "quiet" => "广告 骚扰 减少打扰 弹窗 tips ads suggestions",
        "startup" => "自启 开机 启动项 启动慢 onedrive edge login",
        "extensions" => "文件后缀 扩展名 file extension",
        "context_menu" => "右键 经典 旧菜单 classic context menu",
        "changes" => "还原 撤销 撤回 restore undo",
        "profiles" => "导入 导出 备份 方案 json import export",
        "web-suggestions" => "必应 联网 搜索 bing online web",
        "downloads-grouping" => "下载 分组 downloads grouping",
        _ => "",
    };
    let text = format!(
        "{} {} {} {}",
        link.key,
        link.title,
        link.route.page.title(),
        extra
    )
    .to_lowercase();
    query
        .split_whitespace()
        .all(|word| text.contains(&word.to_lowercase()))
}

pub struct HomePage {
    tool: Tool,
    search: Entity<InputState>,
    data: Dashboard,
    busy: bool,
    task: Option<Task<()>>,
    editing: bool,
    expanded: bool,
    chinese: bool,
}
impl EventEmitter<Route> for HomePage {}
impl HomePage {
    pub fn new(tool: Tool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(app_text!("home.find")));
        cx.subscribe(&search, |_, field, event: &InputEvent, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => {
                let text = field.read(cx).value();
                if !text.trim().is_empty()
                    && let Some(link) = links()
                        .into_iter()
                        .find(|link| matches_query(link, text.trim()))
                {
                    cx.emit(link.route);
                }
            }
            _ => {}
        })
        .detach();
        Self {
            tool,
            search,
            data: Dashboard::default(),
            busy: false,
            task: None,
            editing: false,
            expanded: false,
            chinese: neo_i18n::is_zh(),
        }
    }
    pub fn focus_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.focus(window, cx));
    }
    pub fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run(None, window, cx);
    }
    fn run(&mut self, command: Option<Command>, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let tool = self.tool;
        self.busy = true;
        self.task = Some(in_background(
            window,
            cx,
            move || {
                let result = command.map(tool.save).transpose();
                let mut data = (tool.scan)();
                if let Err(e) = result {
                    data.errors.push(format!("{e:#}"));
                }
                data
            },
            |this, data, _, cx| {
                this.data = data;
                this.busy = false;
                cx.notify();
            },
        ));
    }
    fn entry(&self, link: &Link, cx: &mut Context<Self>) -> Div {
        let route = link.route.clone();
        let key = link.key;
        let pinned = self.data.settings.favorites.iter().any(|f| f == key);
        let mut label = link.title.to_string();
        if let Some(group) = link.route.group {
            label.push_str(&format!(
                " · {}",
                app_text!(&format!("personal.group.{}", group.id()))
            ));
        }
        h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                Button::new(SharedString::from(format!("home-go-{key}")))
                    .ghost()
                    .small()
                    .icon(link.route.page.icon())
                    .label(label)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(route.clone()))),
            )
            .child(div().flex_1())
            .when(pinned && self.editing, |row| {
                row.child(
                    Button::new(SharedString::from(format!("home-up-{key}")))
                        .ghost()
                        .small()
                        .label("↑")
                        .tooltip(app_text!("control.raise"))
                        .disabled(
                            self.busy
                                || self
                                    .data
                                    .settings
                                    .favorites
                                    .first()
                                    .is_some_and(|s| s == key),
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.run(Some(Command::Raise(key.into())), w, cx)
                        })),
                )
            })
            .child(
                Button::new(SharedString::from(format!("home-pin-{key}")))
                    .ghost()
                    .small()
                    .icon(if pinned {
                        IconName::BookmarkCheck
                    } else {
                        IconName::Bookmark
                    })
                    .disabled(self.busy)
                    .tooltip(if pinned {
                        app_text!("home.unpin")
                    } else {
                        app_text!("home.pin")
                    })
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.run(Some(Command::Favorite(key.into())), w, cx)
                    })),
            )
    }

    fn check(&self, cx: &mut Context<Self>) -> Div {
        let d = &self.data;
        let mut header = h_flex().w_full().gap_2().flex_wrap().items_center().child(
            div()
                .flex_1()
                .font_semibold()
                .child(app_text!("home.check")),
        );
        if !d.names.is_empty() || d.settings.profile.is_some() {
            let mut options = vec![SelectOption::new(0usize, app_text!("home.no_profile"))];
            options.extend(
                d.names
                    .iter()
                    .enumerate()
                    .map(|(i, n)| SelectOption::new(i + 1, n.clone())),
            );
            let selected = d
                .settings
                .profile
                .as_ref()
                .and_then(|p| d.names.iter().position(|n| n == p))
                .map_or(0, |i| i + 1);
            header = header.child(
                Select::new("home-profile", options.into())
                    .selected(Some(selected))
                    .w(rems(11.))
                    .accessibility_label(app_text!("home.check"))
                    .disabled(self.busy)
                    .on_change(cx.listener(|this, i: &usize, w, cx| {
                        let name = i
                            .checked_sub(1)
                            .and_then(|i| this.data.names.get(i))
                            .cloned();
                        this.run(Some(Command::Pin(name)), w, cx)
                    })),
            );
        }
        let mut card = inset(cx).w_full().flex().flex_col().gap_2().child(header);
        let name = d.settings.profile.clone();
        if let Some(s) = &d.summary {
            let mut counts = h_flex().gap_4().w_full().flex_wrap();
            for (key, count) in [
                ("matched", s.matching),
                ("different", s.changed),
                ("managed", s.managed),
                ("unavailable", s.unavailable),
                ("conflicts", s.conflicts),
                ("errors", s.errors),
            ] {
                if count == 0 && !matches!(key, "matched" | "different") {
                    continue;
                }
                counts = counts.child(
                    v_flex()
                        .child(div().text_xl().font_semibold().child(count.to_string()))
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(app_text!(&format!("home.{key}"))),
                        ),
                );
            }
            card = card.child(counts);
        }
        let has = d.summary.is_some();
        card.child(
            SettingRow::new(if has {
                app_text!("home.compare_note")
            } else {
                app_text!("home.first")
            })
            .wide(true)
            .control(
                Button::new("home-compare")
                    .small()
                    .outline()
                    .label(if has {
                        app_text!("home.review")
                    } else {
                        app_text!("page.profiles.title")
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(Route {
                            profile: if has { name.clone() } else { None },
                            ..Route::new(Page::Profiles)
                        })
                    })),
            ),
        )
    }
}
impl Render for HomePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.chinese != neo_i18n::is_zh() {
            self.chinese = neo_i18n::is_zh();
            self.search.update(cx, |v, cx| {
                v.set_placeholder(app_text!("home.find"), window, cx)
            });
        }
        let mut body = v_flex().w_full().gap_3().child(
            SearchField::new(&self.search)
                .shortcut("Ctrl+K")
                .w_full()
                .accessibility_label(app_text!("home.find")),
        );
        let catalog = links();
        let search = self.search.read(cx).value();
        let query = search.trim();
        if !query.is_empty() {
            let found: Vec<_> = catalog.iter().filter(|l| matches_query(l, query)).collect();
            if found.is_empty() {
                return body.child(div().text_sm().child(app_text!("home.empty")));
            }
            let mut results = inset(cx).w_full().flex().flex_col().gap_1();
            for link in found {
                results = results.child(self.entry(link, cx));
            }
            return body.child(results);
        }
        if self.busy && self.data.build.is_empty() {
            return body.child(Spinner::new("home-loading").label(app_text!("reading")));
        }
        body = body.child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(self.data.build.clone()),
                )
                .child(
                    Button::new("home-refresh")
                        .ghost()
                        .small()
                        .label(app_text!("profiles.refresh"))
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.read(w, cx))),
                ),
        );
        for err in &self.data.errors {
            body = body.child(div().text_sm().child(err.clone()));
        }
        let keys = &self.data.settings.favorites;
        let heading = h_flex()
            .gap_2()
            .justify_between()
            .child(div().font_semibold().child(app_text!("desk.tools")))
            .child(
                Button::new("edit-favorites")
                    .small()
                    .outline()
                    .label(if self.editing {
                        app_text!("desk.finish")
                    } else {
                        app_text!("desk.custom")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.editing = !this.editing;
                        cx.notify();
                    })),
            );
        body = body.child(heading);
        if self.editing {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("desk.tip")),
            );
            let mut card = inset(cx).w_full().flex().flex_col().gap_1();
            for key in keys {
                if let Some(link) = catalog.iter().find(|l| l.key == key) {
                    card = card.child(self.entry(link, cx));
                }
            }
            for link in catalog
                .iter()
                .filter(|l| l.key == l.route.page.id() && !keys.iter().any(|k| k == l.key))
            {
                card = card.child(self.entry(link, cx));
            }
            return body.child(card);
        }
        if keys.is_empty() {
            let mut grid = h_flex().gap_2().w_full().items_stretch().flex_wrap();
            for (key, p) in [
                ("work", Page::Studio),
                ("files", Page::Batch),
                ("return", Page::Recovery),
            ] {
                let card = inset(cx)
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(rems(10.))
                    .items_start()
                    .gap_1()
                    .child(
                        Button::new(SharedString::from(format!("home-card-{key}")))
                            .small()
                            .ghost()
                            .icon(p.icon())
                            .label(app_text!(&format!("desk.{key}")))
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Route::new(p)))),
                    )
                    .child(
                        div()
                            .text_sm()
                            .px_2()
                            .text_color(cx.theme().muted_foreground)
                            .child(app_text!(&format!("desk.{key}_hint"))),
                    );
                grid = grid.child(card);
            }
            body = body.child(grid);
            let mut shortcuts = h_flex().w_full().gap_2().flex_wrap();
            for p in [
                Page::Quiet,
                Page::Startup,
                Page::Audio,
                Page::Scenes,
                Page::Clipboard,
            ] {
                shortcuts = shortcuts.child(
                    Button::new(SharedString::from(format!("quick-{}", p.id())))
                        .outline()
                        .small()
                        .icon(p.icon())
                        .label(p.title())
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Route::new(p)))),
                );
            }
            body = body.child(shortcuts);
        } else {
            let mut grid = h_flex().flex_wrap().gap_2().w_full();
            for key in keys {
                if let Some(link) = catalog.iter().find(|l| l.key == key) {
                    let route = link.route.clone();
                    grid = grid.child(
                        Button::new(SharedString::from(format!("home-go-{key}")))
                            .outline()
                            .icon(route.page.icon())
                            .label(link.title.clone())
                            .on_click(cx.listener(move |_, _, _, cx| cx.emit(route.clone()))),
                    );
                }
            }
            body = body.child(grid);
        }
        body = body.child(self.check(cx));
        let mut history = v_flex().w_full().gap_2();
        let mut heading = h_flex().w_full().gap_2().child(
            div()
                .flex_1()
                .font_semibold()
                .child(app_text!("home.recent")),
        );
        if self.data.events.is_empty() {
            return body.child(heading).child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(app_text!("home.no_history")),
            );
        }
        if self.data.events.len() > 3 {
            heading = heading.child(
                Button::new("home-expand")
                    .small()
                    .ghost()
                    .label(if self.expanded {
                        app_text!("home.less")
                    } else {
                        app_text!("home.more")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expanded = !this.expanded;
                        cx.notify();
                    })),
            );
        }
        heading = heading.child(
            Button::new("home-clear")
                .small()
                .ghost()
                .label(app_text!("home.clear"))
                .on_click(cx.listener(|_, _, w, cx| {
                    let view = cx.weak_entity();
                    Confirm::new(
                        app_text!("home.confirm_clear"),
                        app_text!("home.clear"),
                        app_text!("common.actions.cancel"),
                    )
                    .ask(w, cx, move |w, cx| {
                        let _ = view.update(cx, |v, cx| v.run(Some(Command::ClearHistory), w, cx));
                    });
                })),
        );
        history = history.child(heading);
        for event in self
            .data
            .events
            .iter()
            .take(if self.expanded { 50 } else { 3 })
        {
            let Some(link) = catalog.iter().find(|l| l.key == event.key) else {
                continue;
            };
            let action = match event.action.as_str() {
                "restore" => app_text!("changes.restored"),
                "enable" => app_text!("startup.enabled"),
                "disable" => app_text!("startup.disabled"),
                "apply" => app_text!("personal.done"),
                name => app_text!(&format!("state.{name}")),
            };
            history = history.child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .justify_between()
                    .text_sm()
                    .child(div().child(format!("{} · {action}", link.title)))
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(event.time.clone()),
                    ),
            );
        }
        body.child(history)
    }
}
