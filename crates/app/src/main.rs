//! Sill: a toolbox for Windows.
//!
//!   sill [--lang=zh-CN|en] [--dark|--light] [--page=<id>] [--group=<id>]

// A desktop app: no console window beside it.
#![windows_subsystem = "windows"]
#![forbid(unsafe_code)]

rust_i18n::i18n!("locales", fallback = "en");
neo_i18n::define_crate_text_macro!(app_text);

mod nav;
mod pages;
mod shell;

use std::process::ExitCode;
use std::sync::{Arc, OnceLock};

use gpui_kit::*;
use neo_look::{Look, Mode};
use neo_ui::chrome::{titlebar_options, window_options};

use crate::nav::Page;
use crate::shell::{Shell, Tools};
use sill_core::personalization::Group;

/// The product's name, the same in every language.
pub(crate) const APP_NAME: &str = "Sill";

pub(crate) fn app_icon() -> Arc<Image> {
    static ICON: OnceLock<Arc<Image>> = OnceLock::new();
    ICON.get_or_init(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../assets/icon.png").to_vec(),
        ))
    })
    .clone()
}

/// What the command line asks for; the rest is as the system has it.
#[derive(Default)]
struct Args {
    locale: Option<String>,
    mode: Option<Mode>,
    page: Option<Page>,
    group: Option<Group>,
    file: Option<(std::path::PathBuf, bool)>,
}

impl Args {
    fn from_env() -> Self {
        let mut args = Args::default();
        let params = std::env::args_os().skip(1).collect::<Vec<_>>();
        if let [flag, path] = params.as_slice()
            && (flag == "--inspect-path" || flag == "--hash-path")
        {
            let path = std::path::PathBuf::from(path);
            if path.is_absolute() {
                args.file = Some((path, flag == "--hash-path"));
                args.page = Some(Page::Files);
            }
            return args;
        }
        for arg in params.iter().filter_map(|v| v.to_str()) {
            if let Some(lang) = arg.strip_prefix("--lang=") {
                args.locale = Some(lang.to_string());
            } else if let Some(id) = arg.strip_prefix("--page=") {
                args.page = Page::from_id(id);
            } else if let Some(id) = arg.strip_prefix("--group=") {
                args.group = Group::ALL
                    .into_iter()
                    .chain(Group::QUIET)
                    .chain(Group::EXPLORER)
                    .find(|g| g.id() == id);
            } else if arg == "--dark" {
                args.mode = Some(Mode::Dark);
            } else if arg == "--light" {
                args.mode = Some(Mode::Light);
            }
        }
        args
    }
}

fn main() -> ExitCode {
    // Started again as administrator, for one change and no window.
    if let Some(code) = sill_core::run_elevated_step() {
        return code;
    }
    let args = Args::from_env();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            neo_i18n::set_locale(args.locale.as_deref().unwrap_or("zh-CN"));
            let system = match cx.window_appearance() {
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Mode::Dark,
                WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
            };
            neo_look::choose(Look::default().with_mode(args.mode.unwrap_or(system)), cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(960.), px(640.)), cx)),
                window_min_size: Some(size(px(720.), px(480.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(APP_NAME.into()),
                    ..titlebar_options()
                }),
                ..window_options()
            };
            let page = args.page.unwrap_or(Page::Home);
            let group = args.group.unwrap_or(Group::Desktop);
            // The window opens asynchronously; dropping this task would cancel it.
            let opening = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| {
                    let shell = Shell::new(page, group, Tools::WINDOWS, window, cx);
                    if let Some((path, hash)) = args.file {
                        shell.open_file(path, hash, window, cx);
                    }
                    shell
                })
            });
            cx.spawn(async move |cx| {
                if let Err(err) = opening.await {
                    eprintln!("sill: could not open the window: {err:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
    ExitCode::SUCCESS
}
