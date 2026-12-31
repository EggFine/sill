//! What Sill does to Windows, with no UI: the app and the command line are
//! both thin layers over this crate.
//!
//! Each tool is a module of its own that says how the system is set now,
//! changes it, and puts it back.
//!
//! A change that needs administrator rights runs in a second, elevated copy
//! of the program, which does one step and ends. So every program built on
//! this crate calls [`run_elevated_step`] first thing in `main`.

pub mod audio;
pub mod automation;
pub mod batch;
pub mod changes;
pub mod clipboard;
pub mod context_menu;
pub mod controls;
mod enhancements;
pub mod explorer;
pub mod file_menu;
pub mod files;
pub mod folders;
pub mod home;
pub mod layouts;
mod local;
pub mod open_warning;
pub mod personalization;
pub mod profiles;
pub mod quick;
pub mod recovery;
pub mod scenes;
pub mod special;
pub mod startup;
pub mod studio;
mod sys;
pub mod updates;

use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};

/// What came of setting something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It is set as asked, now or already before.
    Set,
    /// It needed administrator rights and the user declined; nothing changed.
    Declined,
}

/// The argument that makes a program an elevated copy; the name of its step
/// follows it.
const STEP_FLAG: &str = "--elevated-step";

/// When this process is an elevated copy, does its step and gives the exit
/// code to end with; `None` in a program the user started.
pub fn run_elevated_step() -> Option<ExitCode> {
    let mut args = std::env::args().skip(1);
    if args.next()? != STEP_FLAG {
        return None;
    }
    // The one who started this copy reads what went wrong from the code.
    if let Err(err) = run_step(&args.next().unwrap_or_default()) {
        std::process::exit(sys::process::error_code(&err));
    }
    Some(ExitCode::SUCCESS)
}

/// Does the step called `name`, one of those the tools know.
fn run_step(name: &str) -> Result<()> {
    if let Some(step) = context_menu::Step::from_name(name) {
        step.run()
    } else if let Some(step) = open_warning::Step::from_name(name) {
        step.run()
    } else {
        if let Some(out) = special::run_step(name) {
            return out;
        }
        bail!("unknown step")
    }
}

/// Does the step called `name` with administrator rights: here if this
/// program has them, and otherwise in an elevated copy it waits for.
fn run_step_elevated(name: &str) -> Result<Outcome> {
    if sys::process::elevated()? {
        return run_step(name).map(|()| Outcome::Set);
    }
    match sys::process::run_elevated(&format!("{STEP_FLAG} {name}"))? {
        None => Ok(Outcome::Declined),
        Some(0) => Ok(Outcome::Set),
        Some(code) => {
            Err(sys::process::error_from_code(code)).context("change the setting as administrator")
        }
    }
}
