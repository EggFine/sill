//! Optional, per-user classic Explorer verbs. Never overwrite an existing verb.
use crate::{
    local,
    sys::registry::{self as reg, Hive::User, Value},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
const KEY: &str = "FileVerbs-v1";
const VERBS: [(&str, &str); 3] = [
    (r"Software\Classes\*\shell\Sill.Check", "--inspect-path"),
    (r"Software\Classes\*\shell\Sill.Hash", "--hash-path"),
    (
        r"Software\Classes\Directory\shell\Sill.Check",
        "--inspect-path",
    ),
];
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Installed {
    program: String,
    chinese: bool,
}
impl Installed {
    fn pairs(&self) -> Vec<(String, String)> {
        let mut entries = Vec::new();
        for (key, flag) in VERBS {
            let name = match (self.chinese, flag == "--hash-path") {
                (true, true) => "Sill · 计算 SHA-256",
                (true, false) => "Sill · 查询文件占用",
                (false, true) => "Sill · SHA-256",
                (false, false) => "Sill · Check usage",
            };
            entries.push((key.to_string(), name.to_string()));
            entries.push((
                format!(r"{key}\command"),
                format!(r#""{}" {flag} "%1""#, self.program),
            ));
        }
        entries
    }
}
fn installed() -> Result<Option<Installed>> {
    Ok(local::get::<Option<Installed>>(KEY)?.flatten())
}
pub fn enabled() -> Result<bool> {
    Ok(installed()?.is_some())
}
pub fn change(on: bool, chinese: bool) -> Result<()> {
    let _guard = crate::sys::batch::lock()?;
    let old = installed()?;
    ensure!(on != old.is_some(), "menu changed");
    if let Some(old) = old {
        let items = old.pairs();
        for (k, v) in &items {
            ensure!(
                reg::read(User, k, "")?.is_none_or(|val| val == Value::text(v)),
                "menu changed outside Sill"
            );
        }
        for (k, v) in items.into_iter().rev() {
            if let Some(raw) = reg::read(User, &k, "")? {
                ensure!(raw == Value::text(&v), "menu changed");
                reg::delete_value(User, &k, "")?;
            }
            reg::delete_key_if_empty(User, &k)?;
        }
        return local::put(KEY, &Option::<Installed>::None);
    }
    let program = std::env::current_exe()?
        .into_os_string()
        .into_string()
        .map_err(|_| anyhow::anyhow!("unsupported app path"))?;
    ensure!(
        !program.contains(['%', '"']) && program.get(1..3) == Some(":\\"),
        "run Sill from a local folder"
    );
    let entry = Installed { program, chinese };
    for (k, _) in VERBS {
        ensure!(!reg::key_exists(User, k)?, "menu key exists");
    }
    local::put(KEY, &Some(&entry))?;
    for (k, v) in entry.pairs() {
        ensure!(reg::read(User, &k, "")?.is_none(), "menu key changed");
        reg::write(User, &k, "", &Value::text(&v))
            .context("remove the unfinished menu before retrying")?;
    }
    Ok(())
}
#[test]
fn quotes_the_program_and_single_path_without_a_shell() {
    let v = Installed {
        program: r"C:\My Apps\sill.exe".into(),
        chinese: false,
    }
    .pairs();
    assert_eq!(v.len(), 6);
    assert_eq!(v[3].1, r#""C:\My Apps\sill.exe" --hash-path "%1""#);
}
