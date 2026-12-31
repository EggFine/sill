//! Sill on the command line.

#![forbid(unsafe_code)]

mod profiles;

use std::process::ExitCode;

use anyhow::{Result, ensure};
use sill_core::changes::{self, ResultKind, State};
use sill_core::context_menu::{self, Presenter, Style};
use sill_core::folders::Setting;
use sill_core::personalization::{self, Access, Applied, Edit, Setting as Personal};
use sill_core::special::Feature;
use sill_core::{Outcome, explorer, open_warning};

const USAGE: &str = "\
Usage: sill-cli <command>

Commands:
  updates [download --confirm]   Check GitHub or save the verified portable ZIP
  home                           Inspect the pinned profile and Windows build
  home pin NAME | home unpin      Choose or clear the startup comparison
  history                        Last 50 successful changes on this account
  status                         Show the current settings without writing
  folders <name> on|off|restore  Set extensions, hidden, this-pc or recent
  personalize                    List per-user preferences and their choices
  personalize <name> <choice>    Apply one preference (use restore <name> to undo)
  quiet                          List suggestions, tips and search controls
  quiet <name> on|off            Set an available per-user preference
  quiet preset [--confirm]       Preview or apply available suggestions and tips
  quiet web-suggestions off|restore --confirm   Separate administrator step
  explorer                       Show navigation, views and classic menu options
  explorer <name> <choice>       Change a supported Explorer preference
  explorer duplicate-drives|downloads-grouping off|restore --confirm
  automation [list]              Inspect local device matches and rules
  automation on|off --confirm    Enable or disable suggestions in the app
  automation bind NAME displays|audio|both --confirm
  automation remove NAME --confirm
  scenes                         List local scenes
  scenes save|delete NAME --confirm
  scenes use NAME [--layout-only] [--confirm]
  scenes undo [--allow-offscreen] [--confirm]
  scenes forget --confirm        Discard latest scene undo record
  file info PATH                 Inspect file or folder holders and coverage
  file hash PATH                 Compute SHA-256 locally
  file space DIR                 Count files and sum logical sizes by folder
  file duplicates DIR            Find identical content (read only)
  file preview DIR FROM TO [--regex]  Preview renames without writing
  file compare FIRST SECOND      Check size and SHA-256 (1 if different)
  layouts                        List displays, windows and layouts
  layouts save 1..3 --confirm    Save a layout
  layouts recall|gather ID [--confirm]  Preview or move windows
  layouts rescue [DISPLAY] [--confirm]   Recover fully off-screen windows
  layouts move WINDOW DISPLAY [--confirm]  Move a single window
  layouts undo [--allow-offscreen] [--confirm]       Preview or restore positions
  audio                          List active playback endpoints and mixer IDs
  audio output ID --confirm      Set playback output (or restore-output --confirm)
  audio volume ID 0..100|restore --confirm
  startup [list]                 Show sign-in entries without command arguments
  startup enable|disable|restore ID --confirm   Change one current-user entry
  profiles list                  List local profiles
  profiles save NAME [id ...]    Save available settings or the selected ones
  profiles show NAME             Compare with this PC
  profiles apply NAME [id ...] --confirm
  profiles import FILE           Save JSON without applying
  profiles export NAME FILE      Write a new .json file
  profiles delete NAME --confirm Remove a local profile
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
        ["startup"] | ["startup", "list"] => startup(None).map(|_| Outcome::Set),
        [
            "startup",
            action @ ("enable" | "disable" | "restore"),
            id,
            "--confirm",
        ] => startup(Some((action, id))).map(|_| Outcome::Set),
        ["profiles", rest @ ..] => return profiles::run(rest),
        ["file", rest @ ..]
            if matches!(
                rest,
                ["space" | "duplicates", _]
                    | ["preview", _, _, _]
                    | ["preview", _, _, _, "--regex"]
            ) =>
        {
            folder_report(rest).map(|_| Outcome::Set)
        }
        ["file", "info", path] => file_info(path).map(|_| Outcome::Set),
        ["file", "hash", path] => sill_core::files::hash(path.as_ref()).map(|v| {
            println!("{v}");
            Outcome::Set
        }),
        ["file", "compare", a, b] => {
            sill_core::files::compare(a.as_ref(), b.as_ref()).and_then(|same| {
                ensure!(same, "different");
                println!("equal");
                Ok(Outcome::Set)
            })
        }
        ["automation", rest @ ..] => automation(rest).map(|_| Outcome::Set),
        ["scenes", rest @ ..] => scenes(rest).map(|_| Outcome::Set),
        ["layouts", rest @ ..] => layouts(rest).map(|_| Outcome::Set),
        ["audio"] | ["audio", "list"] => audio(&[]).map(|_| Outcome::Set),
        ["audio", items @ .., "--confirm"]
            if matches!(items, ["output", _] | ["restore-output"] | ["volume", _, _]) =>
        {
            audio(items).map(|_| Outcome::Set)
        }
        ["updates"] | ["updates", "download", "--confirm"] => {
            updates(args.len() > 1).map(|_| Outcome::Set)
        }
        ["home"] => dashboard().map(|_| Outcome::Set),
        ["home", "pin", name] => {
            sill_core::home::save(sill_core::home::Command::Pin(Some(name.to_string())))
                .map(|_| Outcome::Set)
        }
        ["home", "unpin"] => {
            sill_core::home::save(sill_core::home::Command::Pin(None)).map(|_| Outcome::Set)
        }
        ["history"] => history().map(|_| Outcome::Set),
        ["status"] => status().map(|_| Outcome::Set),
        ["personalize"] => preferences(&Personal::ALL).map(|_| Outcome::Set),
        ["explorer"] => preferences(&Personal::EXPLORER).and_then(|_| {
            for feature in [Feature::Drives, Feature::Downloads] {
                println!("  {}  {:?}", feature.id(), feature.status()?);
            }
            Ok(Outcome::Set)
        }),
        [
            "explorer",
            name @ ("duplicate-drives" | "downloads-grouping"),
            action @ ("off" | "restore"),
            "--confirm",
        ] => {
            let feature = if *name == "duplicate-drives" {
                Feature::Drives
            } else {
                Feature::Downloads
            };
            feature.set(*action == "restore")
        }
        ["explorer", name, choice] => {
            let Some((s, after)) = find_preference(&Personal::EXPLORER, name, choice) else {
                return usage();
            };
            apply_preference(s, after).map(|()| Outcome::Set)
        }
        ["quiet"] => preferences(&Personal::QUIET).and_then(|_| {
            println!("  web-suggestions  {:?} (admin)", Feature::Web.status()?);
            Ok(Outcome::Set)
        }),
        ["quiet", "preset"] | ["quiet", "preset", "--confirm"] => {
            quiet(args.len() == 3).map(|_| Outcome::Set)
        }
        [
            "quiet",
            "web-suggestions",
            action @ ("off" | "restore"),
            "--confirm",
        ] => Feature::Web.set(*action == "restore"),
        ["quiet", name, choice] => {
            let Some((s, after)) = find_preference(&Personal::QUIET, name, choice) else {
                return usage();
            };
            apply_preference(s, after).map(|()| Outcome::Set)
        }
        ["personalize", name, choice] => {
            let Some((setting, after)) = preference(name, choice) else {
                return usage();
            };
            apply_preference(setting, after).map(|()| Outcome::Set)
        }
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
    let inventory = changes::list();
    if inventory.items.is_empty() && inventory.errors.is_empty() {
        println!("No changes by Sill.");
    }
    for item in inventory.items {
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
    for (id, why) in &inventory.errors {
        eprintln!("{}: {why}", id.name());
    }
    ensure!(
        inventory.errors.is_empty(),
        "some backups could not be read"
    );
    Ok(())
}

fn restore(name: Option<&str>) -> Result<Outcome> {
    let mut inventory = changes::list();
    if let Some(name) = name {
        inventory.items.retain(|item| item.id.name() == name);
        if let Some((_, error)) = inventory.errors.iter().find(|(id, _)| id.name() == name) {
            anyhow::bail!("{name}: {error}");
        }
        ensure!(!inventory.items.is_empty(), "no Sill backup for {name}");
        ensure!(!inventory.items[0].conflict, "{name} changed outside Sill");
    } else {
        for (id, why) in &inventory.errors {
            eprintln!("Skipped {}: {why}", id.name());
        }
    }
    let mut done = 0;
    let mut declined = false;
    let mut failed = name.is_none() && !inventory.errors.is_empty();
    for (id, result) in changes::restore(&inventory.items) {
        let key = id.name();
        match result {
            ResultKind::Restored => {
                done += 1;
                println!("Restored {key}.");
            }
            ResultKind::Skipped => eprintln!("Skipped {key} (changed outside Sill)."),
            ResultKind::NotRun => eprintln!("Not run: {key}."),
            ResultKind::Declined => {
                declined = true;
                eprintln!("Cancelled: {key}.");
            }
            ResultKind::Failed(why) => {
                failed = true;
                eprintln!("Failed {key}: {why}");
            }
        }
    }
    println!("Restored {done} settings.");
    match context_menu::status() {
        Ok(s) if s.restart_pending => println!("Restart File Explorer to finish: restart-explorer"),
        Err(e) => eprintln!("Could not check the Explorer restart status: {e:#}"),
        _ => {}
    }
    if declined {
        return Ok(Outcome::Declined);
    }
    ensure!(!failed, "restore incomplete");
    Ok(Outcome::Set)
}

fn preference(name: &str, choice: &str) -> Option<(Personal, State)> {
    find_preference(&Personal::ALL, name, choice)
}

fn startup(edit: Option<(&str, &str)>) -> Result<()> {
    use sill_core::startup::{self, Action};
    let list = startup::list();
    if let Some((action, id)) = edit {
        let mut items = list.items.iter().filter(|i| i.id == id);
        let item = items
            .next()
            .ok_or_else(|| anyhow::anyhow!("unknown startup ID, list again"))?;
        ensure!(items.next().is_none(), "ambiguous ID");
        let action = match action {
            "enable" => Action::Enable,
            "disable" => Action::Disable,
            "restore" => Action::Restore,
            _ => anyhow::bail!("unknown startup operation"),
        };
        startup::change(item, action)?;
        println!("{}  {} (next sign-in)", item.id, action.id());
        return Ok(());
    }
    for item in list.items {
        let state = match item.enabled {
            Some(true) => "enabled",
            Some(false) => "disabled",
            None => "unknown",
        };
        println!(
            "{}  {}  {}  {:?}{}  {}  {}  {}  {}  {}",
            item.id,
            item.source.id(),
            state,
            item.access,
            if item.missing { " (missing)" } else { "" },
            item.action().map_or("read-only", Action::id),
            item.name.escape_debug(),
            item.path.as_deref().unwrap_or("-"),
            item.company.as_deref().unwrap_or("-"),
            item.description.as_deref().unwrap_or("-")
        );
    }
    for e in &list.errors {
        eprintln!("{e}");
    }
    ensure!(list.errors.is_empty(), "startup list incomplete");
    Ok(())
}
fn quiet(apply: bool) -> Result<()> {
    let mut available = Vec::new();
    for setting in Personal::QUIET {
        match setting.status() {
            Ok(v) if v.access == Access::Ready => available.push((setting, v)),
            Ok(v) => eprintln!("Skipped {} ({:?})", setting.id(), v.access),
            Err(e) => eprintln!("Skipped {} ({e:#})", setting.id()),
        }
    }
    let edits = personalization::quiet_preset(available);
    for e in &edits {
        println!("{}  {} -> off", e.setting.id(), e.before.id());
    }
    println!("{} changes", edits.len());
    if apply {
        let mut ok = true;
        for (s, out) in personalization::apply(&edits) {
            println!("{}  {out:?}", s.id());
            ok &= matches!(out, Applied::Done);
        }
        ensure!(ok, "some preferences were not applied");
    }
    Ok(())
}
fn find_preference(settings: &[Personal], name: &str, choice: &str) -> Option<(Personal, State)> {
    let setting = settings.iter().copied().find(|s| s.id() == name)?;
    let after = setting
        .options()
        .iter()
        .copied()
        .find(|v| v.id() == choice)?;
    Some((setting, after))
}

fn apply_preference(setting: Personal, after: State) -> Result<()> {
    let status = setting.status()?;
    ensure!(
        status.access == Access::Ready,
        "{} is read-only ({:?})",
        setting.id(),
        status.access
    );
    let edit = Edit {
        setting,
        before: status.value,
        after,
    };
    match personalization::apply(&[edit]).pop() {
        Some((_, Applied::Done)) => {
            println!("{}  {} -> {}", setting.id(), edit.before.id(), after.id());
            Ok(())
        }
        Some((_, Applied::Failed(why))) => anyhow::bail!("{why}"),
        _ => anyhow::bail!("preference was not applied"),
    }
}

fn preferences(settings: &[Personal]) -> Result<()> {
    let mut failed = false;
    for &setting in settings {
        let choices = setting
            .options()
            .iter()
            .map(|v| v.id())
            .collect::<Vec<_>>()
            .join("|");
        match setting.status() {
            Ok(status) => {
                let note = match status.access {
                    Access::Ready => "",
                    Access::Unsupported => " (unsupported)",
                    Access::Managed => " (managed by policy)",
                    Access::Conflict => " (conflict)",
                    Access::IconsHidden => " (all desktop icons hidden)",
                };
                println!(
                    "  {:18} {:12} {choices}{note}",
                    setting.id(),
                    status.value.id()
                );
            }
            Err(e) => {
                failed = true;
                eprintln!("  {}: {e:#}", setting.id());
            }
        }
    }
    ensure!(!failed, "some preferences could not be read");
    Ok(())
}

fn updates(download: bool) -> Result<()> {
    use sill_core::updates::{self, Status};
    match updates::check()? {
        Status::Unpublished => println!("No published release found"),
        Status::Current => println!("Up to date"),
        Status::Available(release) => {
            println!("{} sha256={}", release.name(), release.digest());
            if download {
                println!("Verified {}", updates::download(&release)?.display());
            }
        }
    }
    Ok(())
}

fn file_info(path: &str) -> Result<()> {
    use sill_core::files::{self, Locks};
    let info = files::inspect(&files::pasted(path)?)?;
    if let Some(c) = &info.folder {
        println!(
            "folder checked={} skipped={} limited={}",
            c.checked, c.skipped, c.limited
        );
        println!("Files only. Directory handles and some locks may be missing.");
    }
    println!(
        "{}\n{}\nbytes={} utf16={}",
        info.normal, info.extended, info.bytes, info.units
    );
    match info.locks {
        Locks::LongPath => println!("long path, holder lookup unavailable"),
        Locks::Unavailable(reason) => println!("holder lookup unavailable: {reason}"),
        Locks::Report(list) => {
            println!("reported={}", list.len());
            for item in list {
                println!("PID={} {}", item.pid, item.name);
            }
        }
    }
    Ok(())
}

fn automation(args: &[&str]) -> Result<()> {
    use sill_core::automation::{self, Action, Match, Source};
    let action = match args {
        [] | ["list"] => None,
        [value @ ("on" | "off"), "--confirm"] => Some(Action::Enable(*value == "on")),
        ["remove", name, "--confirm"] => Some(Action::Remove(name.to_string())),
        ["bind", name, mode, "--confirm"] => {
            let source = match *mode {
                "displays" => Source::Screens,
                "audio" => Source::Outputs,
                "both" => Source::Both,
                _ => anyhow::bail!("expected displays, audio or both"),
            };
            Some(Action::Bind(name.to_string(), source))
        }
        _ => anyhow::bail!("invalid recommendation command or missing --confirm"),
    };
    let panel = automation::scan()?;
    if let Some(action) = action {
        return automation::save(&panel, action);
    }
    let count = |items: &Option<Vec<(String, String)>>| {
        items
            .as_ref()
            .map_or_else(|| "unavailable".to_owned(), |v| v.len().to_string())
    };
    println!(
        "enabled={} displays={} audio={}",
        panel.enabled(),
        count(&panel.devices.screens),
        count(&panel.devices.outputs)
    );
    for r in panel.rules() {
        let source = match r.source {
            Source::Screens => "displays",
            Source::Outputs => "audio",
            Source::Both => "both",
        };
        println!(
            "rule={:?} source={source} current={}",
            r.name,
            panel.exists(r)
        );
    }
    match panel.recommendation() {
        Match::None => println!("match=none"),
        Match::One(name) => println!("match={name:?}"),
        Match::Conflict => println!("match=conflict"),
        Match::Unavailable => println!("match=unavailable"),
    }
    Ok(())
}

fn scenes(args: &[&str]) -> Result<()> {
    use sill_core::scenes::{self, Action, Parts, Step};
    let confirm = args.last() == Some(&"--confirm");
    let args = if confirm {
        &args[..args.len() - 1]
    } else {
        args
    };
    let action = match args {
        [] | ["list"] if !confirm => {
            for s in scenes::list()? {
                println!(
                    "{} windows={} output={} volume={} themes={}",
                    s.name.escape_debug(),
                    s.windows.len(),
                    s.output.is_some(),
                    s.level.is_some(),
                    s.themes.iter().flatten().count()
                );
            }
            return Ok(());
        }
        ["use", n] => Action::Switch(n.to_string(), false),
        ["use", n, "--layout-only"] => Action::Switch(n.to_string(), true),
        ["save", n] if confirm => Action::Save(n.to_string(), Parts::ALL),
        ["delete", n] if confirm => Action::Delete(n.to_string()),
        ["undo"] | ["undo", "--allow-offscreen"] => Action::Undo,
        ["forget"] if confirm => Action::Forget,
        _ => anyhow::bail!("invalid scene action or missing --confirm"),
    };
    let panel = scenes::scan()?;
    if matches!(action, Action::Switch(..) | Action::Undo) {
        let p = panel.preview(&action)?;
        println!("changes={} skipped={}", p.steps.len(), p.skipped);
        for step in p.steps {
            match step {
                Step::Position(m) => {
                    println!("{} -> {:?}", m.before.title, m.after);
                    ensure!(
                        m.after.visible(&panel.layout.desktop.screens)
                            || !confirm
                            || args.contains(&"--allow-offscreen"),
                        "undo would place windows off screen"
                    );
                }
                Step::Theme(i, a, b) => {
                    println!("theme {} light={a:?} -> {b:?}", ["system", "apps"][i])
                }
                Step::Output(a, b) => println!(
                    "output {:?} -> {:?}",
                    panel.output_name(&a.media),
                    panel.output_name(&b.media)
                ),
                Step::Volume(_, a, b) => println!(
                    "volume {:.0}% -> {:.0}%",
                    100. * f32::from_bits(a),
                    100. * f32::from_bits(b)
                ),
            }
        }
    }
    if confirm {
        scenes::apply(&panel, action)?;
    }
    Ok(())
}

fn layouts(args: &[&str]) -> Result<()> {
    use sill_core::layouts::{self, Action};
    let confirmed = args.last() == Some(&"--confirm");
    let args = if confirmed {
        &args[..args.len() - 1]
    } else {
        args
    };
    let index = |value: &str| -> Result<usize> {
        value
            .parse::<usize>()?
            .checked_sub(1)
            .ok_or_else(|| anyhow::anyhow!("IDs start at 1"))
    };
    let action = match args {
        [] | ["list"] if !confirmed => None,
        ["save", n] if confirmed => Some(Action::Save(index(n)?)),
        ["recall", n] => Some(Action::Recall(index(n)?)),
        ["gather", n] => Some(Action::Gather(index(n)?)),
        ["rescue"] => Some(Action::Rescue(0)),
        ["rescue", n] => Some(Action::Rescue(index(n)?)),
        ["move", a, b] => Some(Action::Move(index(a)?, index(b)?)),
        ["undo"] | ["undo", "--allow-offscreen"] => Some(Action::Undo),
        _ => anyhow::bail!(
            "expected list, save ID --confirm, recall ID, gather ID, rescue, move or undo"
        ),
    };
    let p = layouts::scan()?;
    if let Some(action) = action {
        match action {
            Action::Save(i) | Action::Recall(i) => ensure!(i < p.slots.len(), "layout not found"),
            Action::Move(w, i) => ensure!(
                w < p.desktop.windows.len() && i < p.desktop.screens.len(),
                "window or display missing"
            ),
            Action::Gather(i) | Action::Rescue(i) => {
                ensure!(i < p.desktop.screens.len(), "display not found")
            }
            Action::Undo => {}
        }
        if !matches!(action, Action::Save(_)) {
            let plan = p.preview(action);
            println!("moves={} skipped={}", plan.moves.len(), plan.skipped);
            if plan
                .moves
                .iter()
                .any(|m| !m.after.visible(&p.desktop.screens))
            {
                println!("Warning: undo would place a window off screen");
                ensure!(
                    !confirmed || args.contains(&"--allow-offscreen"),
                    "pass --allow-offscreen before --confirm to proceed"
                );
            }
            if plan.moves.is_empty() && matches!(action, Action::Rescue(_)) {
                return Ok(());
            }
            for m in plan.moves {
                println!("{} -> {:?}", m.before.title, m.after);
            }
        }
        if confirmed {
            layouts::apply(&p, action)?;
        }
    } else {
        for (i, s) in p.desktop.screens.iter().enumerate() {
            println!("display {} {} {:?}", i + 1, s.id, s.work);
        }
        for (i, w) in p.desktop.windows.iter().enumerate() {
            println!("window {} {} {} {:?}", i + 1, w.title, w.screen.id, w.frame);
        }
        for (i, slot) in p.slots.iter().enumerate() {
            println!("layout {} windows={}", i + 1, slot.len());
        }
    }
    Ok(())
}

fn audio(args: &[&str]) -> Result<()> {
    use sill_core::audio::{self, Action};
    let p = audio::scan()?;
    let id = |d: &audio::Output| audio::key(&d.id, None);
    let action = match args {
        ["output", wanted] => Action::Output(
            p.state
                .outputs
                .iter()
                .position(|d| id(d) == *wanted)
                .ok_or_else(|| anyhow::anyhow!("unknown output ID"))?,
        ),
        ["restore-output"] => Action::RestoreOutput,
        ["volume", wanted, value] => {
            let i = p
                .state
                .channels
                .iter()
                .position(|c| c.key == *wanted)
                .ok_or_else(|| anyhow::anyhow!("unknown volume ID"))?;
            if *value == "restore" {
                Action::RestoreLevel(i)
            } else {
                Action::Level(i, value.parse()?)
            }
        }
        _ => {
            for d in &p.state.outputs {
                let active = p.state.defaults.as_ref().is_some_and(|v| v.media == d.id);
                println!(
                    "output  {}  {}{}",
                    id(d),
                    d.name.escape_debug(),
                    if active { " (media)" } else { "" }
                );
            }
            for c in &p.state.channels {
                let label = if c.name.is_empty() {
                    "Master"
                } else {
                    c.name.as_str()
                };
                println!(
                    "volume  {}  {}%  {}",
                    c.key,
                    c.percent(),
                    label.escape_debug()
                );
            }
            if p.state.outputs.is_empty() {
                println!("No active audio output.");
            }
            return Ok(());
        }
    };
    audio::apply(&p, action)
}

fn dashboard() -> Result<()> {
    let d = sill_core::home::scan();
    println!("{}", d.build);
    if let (Some(name), Some(s)) = (d.settings.profile, d.summary) {
        println!(
            "{name}  matching={} available={} managed={} conflicts={} unavailable={} errors={}",
            s.matching, s.changed, s.managed, s.conflicts, s.unavailable, s.errors
        );
    } else {
        println!("No active profile.");
    }
    for e in &d.errors {
        eprintln!("{e}");
    }
    ensure!(d.errors.is_empty(), "home scan incomplete");
    Ok(())
}
fn history() -> Result<()> {
    let d = sill_core::home::scan();
    for event in d.events {
        println!("{}  {}  {}", event.time, event.key, event.action);
    }
    Ok(())
}

fn folder_report(args: &[&str]) -> Result<()> {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let root = std::path::Path::new(args[1]);
    if args[0] == "preview" {
        let plan = sill_core::batch::preview(root, args[2], args[3], args.len() == 5, &stop)?;
        println!("changes={} preview", plan.rows.len());
        for r in plan.rows {
            println!("{} -> {}", r.old, r.new);
        }
    } else {
        let r = sill_core::batch::analyze(root, args[0] == "duplicates", &stop)?;
        println!(
            "files={} bytes={} skipped={} truncated={} groups={}",
            r.files,
            r.bytes,
            r.skipped,
            r.truncated,
            r.duplicates.len()
        );
        if args[0] == "space" {
            for (name, n) in r.sizes {
                println!("{n} {}", if name.is_empty() { "." } else { &name });
            }
        }
        for (i, (n, names)) in r.duplicates.iter().enumerate() {
            for path in names {
                println!("#{} {n} {}", i + 1, path.display());
            }
        }
    }
    Ok(())
}
fn status() -> Result<()> {
    println!("File Explorer");
    for s in Setting::ALL {
        println!("  {:18} {}", s.id(), State::switch(s.status()?).id());
    }
    println!("Personalization");
    let personal = preferences(&Personal::ALL);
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
    personal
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
    fn only_the_named_preference_accepts_its_choices() {
        for setting in Personal::ALL {
            for &option in setting.options() {
                assert_eq!(
                    preference(setting.id(), option.id()),
                    Some((setting, option))
                );
            }
        }
        assert_eq!(preference("alignment", "on"), None);
        assert_eq!(preference("desktop-pc", "label"), None);
    }

    #[test]
    fn unsafe_or_unknown_requests_stop_before_accessing_windows() {
        for args in [
            &["restore", "all"][..],
            &["personalize", "widgets", "center"],
            &["personalize", "unrecognized", "on"],
            &["open-warning", "quiet"],
            &["quiet", "web-suggestions", "off"],
            &["quiet", "alignment", "left"],
            &["audio", "volume", "id", "80"],
            &["audio", "output", "a"],
            &["explorer", "duplicate-drives", "off"],
            &["explorer", "downloads-grouping", "off"],
            &["explorer", "default-view", "on"],
            &["startup", "disable", "id"],
            &["startup", "remove", "id", "--confirm"],
            &["folders", "bad", "on"],
            &["folders", "hidden", "bad"],
        ] {
            assert_eq!(run(args), ExitCode::from(2));
        }
    }
}
