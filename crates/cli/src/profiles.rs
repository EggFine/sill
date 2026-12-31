//! File operations never apply anything. Application is an explicit, reviewed step.
use anyhow::{Result, ensure};
use sill_core::Outcome;
use sill_core::personalization::Applied;
use sill_core::profiles::{self, Profile, Row};
use std::path::Path;
use std::process::ExitCode;

pub fn run(args: &[&str]) -> ExitCode {
    let result = match args {
        [] | ["list"] => profiles::list().map(|names| {
            for n in names {
                println!("{n}");
            }
        }),
        ["save", name, ids @ ..] => save(name, ids),
        ["show", name] => compare(name, &[], false),
        ["apply", name, ids @ .., "--confirm"] => compare(name, ids, true),
        ["import", path] => Profile::load(Path::new(path)).and_then(|p| p.save()),
        ["export", name, path] => Profile::local(name).and_then(|p| p.export(Path::new(path))),
        ["delete", name, "--confirm"] => Profile::local(name).and_then(|p| p.remove()),
        _ => return super::usage(),
    };
    super::exit_code(result.map(|_| Outcome::Set))
}

fn select(rows: Vec<Row>, ids: &[&str]) -> Result<Vec<Row>> {
    for (i, name) in ids.iter().enumerate() {
        ensure!(!ids[..i].contains(name), "duplicate setting {name}");
        ensure!(
            rows.iter().any(|r| r.id.name() == *name),
            "unknown setting {name}"
        );
    }
    Ok(rows
        .into_iter()
        .filter(|r| ids.is_empty() || ids.contains(&r.id.name()))
        .collect())
}

fn save(name: &str, ids: &[&str]) -> Result<()> {
    let mut rows = select(profiles::scan(None), ids)?;
    for row in rows.iter().filter(|r| !r.selectable()) {
        ensure!(ids.is_empty(), "cannot save {}", row.id.name());
        eprintln!("Skipped {} (no available value)", row.id.name());
    }
    rows.retain(|r| r.selectable());
    profiles::capture(name.into(), &rows)?.save()?;
    println!("Saved {} settings in {name}", rows.len());
    Ok(())
}

fn compare(name: &str, ids: &[&str], apply: bool) -> Result<()> {
    let p = Profile::local(name)?;
    let mut rows = select(profiles::scan(Some(&p)), ids)?;
    for r in &rows {
        let current = match &r.status {
            Ok(s) => format!("{} ({:?})", s.value.id(), s.access),
            Err(e) => format!("error: {e}"),
        };
        println!("{}  {} -> {}", r.id.name(), current, r.target.unwrap().id());
    }
    if !apply {
        return Ok(());
    }
    rows.retain(Row::difference);
    ensure!(
        rows.iter().all(Row::selectable),
        "unavailable settings in selection, specify individual IDs"
    );
    ensure!(Profile::local(name)? == p, "profile changed");
    let mut ok = true;
    for (id, result) in profiles::apply(&rows) {
        ok &= matches!(result, Applied::Done);
        println!("{}  {result:?}", id.name());
    }
    ensure!(ok, "some settings were not applied");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_implicit_profile_application_or_deletion() {
        for args in [["apply", "sample"], ["delete", "sample"]] {
            assert_eq!(run(&args), ExitCode::from(2));
        }
        assert!(select(vec![], &["unknown"]).is_err());
    }
}
