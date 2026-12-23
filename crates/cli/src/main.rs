//! Sill on the command line.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use anyhow::Result;
use sill_core::context_menu::{self, Presenter, Style};
use sill_core::{Outcome, explorer, open_warning};

const USAGE: &str = "\
Usage: sill-cli <command>

Commands:
  status                         Show how Windows is set now (changes nothing)
  context-menu classic|modern    Set which context menu opens
  open-warning ask|quiet         Set whether Windows asks before it opens
                                 downloaded programs that are not signed
  restart-explorer               Restart File Explorer and open its folders again
";

fn main() -> ExitCode {
    if let Some(code) = sill_core::run_elevated_step() {
        return code;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["status"] => status(),
        ["context-menu", "classic"] => set_context_menu(Style::Classic),
        ["context-menu", "modern"] => set_context_menu(Style::Modern),
        ["open-warning", "ask"] => set_open_warning(true),
        ["open-warning", "quiet"] => set_open_warning(false),
        ["restart-explorer"] => restart_explorer(),
        ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            Ok(())
        }
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("sill-cli: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn status() -> Result<()> {
    let menu = context_menu::status()?;
    let style = match menu.style {
        Style::Modern => "modern (Windows 11)",
        Style::Classic => "classic",
    };
    let component = match menu.presenter {
        Some(presenter @ Presenter::V1) => format!("original {}", presenter.clsid()),
        Some(presenter @ Presenter::V2) => format!("newer {}", presenter.clsid()),
        None => "none".to_string(),
    };
    println!("Context menu");
    println!("  style              {style}");
    println!("  component          {component}");
    println!(
        "  Explorer elevated  {}",
        if menu.explorer_elevated { "yes" } else { "no" }
    );
    let warning = open_warning::status()?;
    println!("Open File warning");
    println!(
        "  downloaded programs  {}",
        if warning.asks {
            "asks first"
        } else {
            "opens without asking"
        }
    );
    Ok(())
}

fn set_context_menu(style: Style) -> Result<()> {
    if context_menu::status()?.style == style {
        println!("It is set that way already.");
        return Ok(());
    }
    match context_menu::set(style)? {
        Outcome::Set => println!("Set. It shows once File Explorer restarts: restart-explorer"),
        Outcome::Declined => println!("Not changed: it needs administrator rights."),
    }
    Ok(())
}

fn set_open_warning(asks: bool) -> Result<()> {
    match open_warning::set(asks)? {
        Outcome::Set => println!("Set."),
        Outcome::Declined => println!("Not changed: it needs administrator rights."),
    }
    Ok(())
}

fn restart_explorer() -> Result<()> {
    let running = explorer::look()?;
    anyhow::ensure!(
        !running.busy,
        "File Explorer is copying, moving or deleting files; wait until it is done"
    );
    let restarted = explorer::restart()?;
    println!("File Explorer restarted.");
    for folder in restarted.lost {
        println!("Could not open again: {folder}");
    }
    Ok(())
}
