//! Sill on the command line.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use anyhow::{Result, ensure};
use sill_core::changes::{self, State};
use sill_core::context_menu::{self, Presenter, Style};
use sill_core::folders::Setting;
use sill_core::{Outcome, explorer, open_warning};

const USAGE: &str = "\
Usage: sill-cli <command>

Commands:
  status                         Show the current settings without writing
  folders <name> on|off|restore  Set extensions, hidden, this-pc or recent
  changes                        List Sill backups with their IDs
  restore <id>                   Restore a single unchanged entry
  restore all --confirm          Restore all unchanged entries, skipping conflicts
  context-menu classic|modern    Set which context menu opens
  open-warning ask               Restore the warning for downloaded programs
  open-warning quiet --confirm   Skip it even for unknown publishers (unsafe)
  restart-explorer               Restart File Explorer and open its folders again

Exit codes: 0 success, 1 error, 2 usage, 3 administrator prompt cancelled.
";

fn main() -> ExitCode {
    if let Some(code) = sill_core::run_elevated_step() {
        return code;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    run(&args.iter().map(String::as_str).collect::<Vec<_>>())
}

fn run(args: &[&str]) -> ExitCode {
    let done = match args {
        ["status"] => status().map(|_| Outcome::Set),
        ["changes"] => list().map(|_| Outcome::Set),
        ["restore", "all", "--confirm"] => restore(None),
        ["restore", name] if *name != "all" => restore(Some(name)),
        ["folders", name, action @ ("on" | "off" | "restore")] => {
            let Some(setting) = Setting::ALL.into_iter().find(|s| s.id() == *name) else {
                return usage();
            };
            let result = match *action {
                "restore" => setting.restore(),
                other => setting.set(other == "on"),
            };
            result.map(|()| Outcome::Set)
        }
        ["context-menu", "classic"] => set_context_menu(Style::Classic),
        ["context-menu", "modern"] => set_context_menu(Style::Modern),
        ["open-warning", "ask"] => open_warning::set(true),
        ["open-warning", "quiet", "--confirm"] => open_warning::set(false),
        ["restart-explorer"] => restart_explorer().map(|_| Outcome::Set),
        ["help" | "--help" | "-h"] => {
            print!("{USAGE}");
            Ok(Outcome::Set)
        }
        _ => return usage(),
    };
    exit_code(done)
}

fn usage() -> ExitCode {
    eprint!("{USAGE}");
    ExitCode::from(2)
}

fn exit_code(done: Result<Outcome>) -> ExitCode {
    match done {
        Ok(Outcome::Set) => ExitCode::SUCCESS,
        Ok(Outcome::Declined) => {
            eprintln!("Administrator permission declined. Stopped at this step.");
            ExitCode::from(3)
        }
        Err(err) => {
            eprintln!("sill-cli: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn list() -> Result<()> {
    let items = changes::list()?;
    if items.is_empty() {
        println!("No changes by Sill.");
    }
    for item in items {
        println!(
            "{}  {} -> {}{}{}",
            item.id.name(),
            item.before.id(),
            item.current.id(),
            if item.id.needs_admin() {
                " (admin)"
            } else {
                ""
            },
            if item.conflict {
                " (changed outside Sill)"
            } else {
                ""
            }
        );
    }
    Ok(())
}

fn restore(name: Option<&str>) -> Result<Outcome> {
    let mut items = changes::list()?;
    if let Some(name) = name {
        items.retain(|item| item.id.name() == name);
        ensure!(!items.is_empty(), "no Sill backup for {name}");
    } else {
        items.retain(|item| {
            if item.conflict {
                eprintln!("Skipped {} (changed outside Sill).", item.id.name());
            }
            !item.conflict
        });
    }
    let outcome = changes::restore(&items)?;
    if outcome == Outcome::Set {
        println!("Restored {} settings.", items.len());
        if context_menu::status()?.restart_pending {
            println!("Restart File Explorer to finish: restart-explorer");
        }
    }
    Ok(outcome)
}

fn status() -> Result<()> {
    println!("File Explorer");
    for s in Setting::ALL {
        println!("  {:18} {}", s.id(), State::switch(s.status()?).id());
    }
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
    println!("  restart pending    {}", menu.restart_pending);
    let warning = open_warning::status()?;
    println!("Open File warning");
    println!(
        "  downloaded programs  {}{}",
        warning.state().id(),
        if warning.managed {
            " (managed by policy)"
        } else {
            ""
        }
    );
    Ok(())
}

fn set_context_menu(style: Style) -> Result<Outcome> {
    let result = context_menu::set(style)?;
    if result == Outcome::Set && context_menu::status()?.restart_pending {
        println!("Restart File Explorer to finish: restart-explorer");
    }
    Ok(result)
}

fn restart_explorer() -> Result<()> {
    let running = explorer::look()?;
    ensure!(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_is_distinct_from_failure_and_success() {
        assert_eq!(exit_code(Ok(Outcome::Declined)), ExitCode::from(3));
        assert_eq!(exit_code(Ok(Outcome::Set)), ExitCode::SUCCESS);
        assert_eq!(exit_code(Err(anyhow::anyhow!("failed"))), ExitCode::FAILURE);
    }

    #[test]
    fn unsafe_or_unknown_requests_stop_before_accessing_windows() {
        for args in [
            &["restore", "all"][..],
            &["open-warning", "quiet"],
            &["folders", "bad", "on"],
            &["folders", "hidden", "bad"],
        ] {
            assert_eq!(run(args), ExitCode::from(2));
        }
    }
}
