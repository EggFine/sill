//! Inspect Run values and Startup folders. Never change a command, remove
//! a shortcut, launch an application or edit another user's startup list.
use crate::sys::{
    program,
    registry::{
        self,
        Hive::{self, Machine, User},
        Value,
    },
};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const BACKUP: &str = r"Software\Sill\Backup\Startup";
const POLICY: &str = r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Run,
    Folder,
    MachineRun,
    MachineRun32,
    Common,
}
impl Source {
    pub fn id(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::Folder => "folder",
            Self::MachineRun => "machine",
            Self::MachineRun32 => "machine32",
            Self::Common => "common",
        }
    }
    fn hive(self) -> Hive {
        if matches!(self, Self::Run | Self::Folder) {
            User
        } else {
            Machine
        }
    }
    fn run(self) -> Option<&'static str> {
        match self {
            Self::Run | Self::MachineRun => Some(RUN),
            Self::MachineRun32 => Some(RUN32),
            _ => None,
        }
    }
    fn approved(self) -> String {
        let suffix = match self {
            Self::Run | Self::MachineRun => "Run",
            Self::MachineRun32 => "Run32",
            _ => "StartupFolder",
        };
        format!(r"{APPROVED}\{suffix}")
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Enable,
    Disable,
    Restore,
}
impl Action {
    pub fn id(self) -> &'static str {
        match self {
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Restore => "restore",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Ready,
    Machine,
    Managed,
    Unknown,
    Conflict,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub revision: String,
    pub name: String,
    pub source: Source,
    pub path: Option<String>,
    pub company: Option<String>,
    pub description: Option<String>,
    pub enabled: Option<bool>,
    pub missing: bool,
    pub saved: bool,
    pub access: Access,
}

impl Item {
    pub fn action(&self) -> Option<Action> {
        if self.access != Access::Ready || self.source.hive() != User {
            return None;
        }
        if self.saved {
            return Some(Action::Restore);
        }
        match self.enabled {
            Some(true) => Some(Action::Disable),
            Some(false) if !self.missing && self.path.is_some() => Some(Action::Enable),
            _ => None,
        }
    }
}

#[derive(Default)]
pub struct Inventory {
    pub items: Vec<Item>,
    pub errors: Vec<String>,
}

type Approval = [u8; 12];
fn enabled(bytes: Option<Approval>) -> Option<bool> {
    let Some(b) = bytes else { return Some(true) };
    // Leave unfamiliar Windows and third-party approval layouts alone.
    match u32::from_le_bytes([b[0], b[1], b[2], b[3]]) {
        2 => Some(true),
        3 => Some(false),
        _ => None,
    }
}
fn approval(on: bool) -> Approval {
    let mut b = [0; 12];
    b[0] = if on { 2 } else { 3 };
    if !on {
        // Windows FILETIME, 100-nanosecond intervals since 1601.
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            / 100
            + 116_444_736_000_000_000;
        b[4..].copy_from_slice(&(n as u64).to_le_bytes());
    }
    b
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Backup {
    version: u8,
    fingerprint: String,
    before: Option<Approval>,
    written: Approval,
}

impl Backup {
    fn valid(&self) -> bool {
        self.version == 1
            && self.fingerprint.len() == 64
            && self.fingerprint.bytes().all(|x| x.is_ascii_hexdigit())
            && matches!(
                (enabled(self.before), enabled(Some(self.written))),
                (Some(true), Some(false)) | (Some(false), Some(true))
            )
    }
}

fn digest(bytes: impl AsRef<[u8]>) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(bytes) {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn executable(command: &str) -> Option<String> {
    let s = command.trim();
    if s.contains(char::is_control) {
        return None;
    }
    let path = if let Some(quoted) = s.strip_prefix('"') {
        let (target, rest) = quoted.split_once('"')?;
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            return None;
        }
        target
    } else {
        // Do not split a legitimate unquoted path at e.g. "Program Files".
        let lower = s.to_ascii_lowercase();
        let (index, _) = lower.match_indices(".exe").find(|(i, _)| {
            let rest = &lower[i + 4..];
            rest.is_empty() || rest.starts_with(char::is_whitespace)
        })?;
        &s[..index + 4]
    };
    let drive = path.get(..3)?;
    (drive.as_bytes()[0].is_ascii_alphabetic()
        && drive.ends_with(":\\")
        && !path[3..].contains(['"', ':', '%']))
    .then(|| path.to_owned())
}

struct Target {
    fingerprint: String,
    path: Option<String>,
}
fn target(source: Source, name: &str) -> Result<Target> {
    if let Some(key) = source.run() {
        let raw = registry::read(source.hive(), key, name)?.context("startup entry disappeared")?;
        let (command, expand) = raw.command().context("unexpected startup command type")?;
        let text = if expand {
            program::expand(&command)?
        } else {
            command.clone()
        };
        return Ok(Target {
            fingerprint: digest(format!("{expand}\0{command}\0{text}")),
            path: executable(&text),
        });
    }
    ensure!(
        Path::new(name).file_name().and_then(|v| v.to_str()) == Some(name),
        "invalid startup filename"
    );
    let dir = program::startup_dir(source == Source::Common)?;
    ensure!(
        program::fixed(&dir.to_string_lossy()),
        "non-local Startup folder"
    );
    let file = dir.join(name);
    let meta = fs::symlink_metadata(&file)?;
    ensure!(meta.is_file(), "not a regular local file");
    let path = file.to_str().context("unreadable Startup filename")?;
    if name.to_ascii_lowercase().ends_with(".lnk") {
        let mut data = Vec::new();
        fs::File::open(&file)?
            .take(1_048_577)
            .read_to_end(&mut data)?;
        ensure!(data.len() <= 1_048_576, "shortcut too large");
        let dest = program::shortcut(&file).ok();
        let fingerprint = digest(format!("{path}\0{}\0{dest:?}", digest(data)));
        return Ok(Target {
            fingerprint,
            path: dest,
        });
    }
    Ok(Target {
        fingerprint: digest(format!("{path}\0{}\0{:?}", meta.len(), meta.modified()?)),
        path: Some(path.into()),
    })
}

fn names(source: Source) -> Result<Vec<String>> {
    if let Some(key) = source.run() {
        return registry::names(source.hive(), key);
    }
    let dir = program::startup_dir(source == Source::Common)?;
    ensure!(
        program::fixed(&dir.to_string_lossy()),
        "non-local Startup folder"
    );
    let files = match fs::read_dir(dir) {
        Ok(v) => v,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut result = Vec::new();
    for file in files {
        let file = file?;
        if file.file_type()?.is_file()
            && let Some(name) = file.file_name().to_str()
            && !name.eq_ignore_ascii_case("desktop.ini")
        {
            result.push(name.to_owned());
        }
    }
    Ok(result)
}

struct Store {
    hive: Hive,
    key: String,
    backups: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Snapshot {
    raw: Option<Approval>,
    saved: Option<Backup>,
}

impl Store {
    fn read(&self, name: &str, token: &str) -> Result<Snapshot> {
        let raw = registry::read(self.hive, &self.key, name)?
            .map(|v| -> Result<Approval> {
                let b = v
                    .as_binary()
                    .context("unexpected approval type")?
                    .try_into()?;
                ensure!(enabled(Some(b)).is_some(), "unknown approval status");
                Ok(b)
            })
            .transpose()?;
        let saved = if self.hive == User {
            registry::read(self.hive, &self.backups, token)?
                .map(|v| -> Result<Backup> {
                    let text = v.to_text();
                    let b: Backup = serde_json::from_str(&text)?;
                    ensure!(
                        v == Value::text(&text) && b.valid(),
                        "damaged startup backup"
                    );
                    Ok(b)
                })
                .transpose()?
        } else {
            None
        };
        Ok(Snapshot { raw, saved })
    }

    fn write(&self, name: &str, bytes: Option<Approval>) -> Result<()> {
        match bytes {
            Some(b) => registry::write(self.hive, &self.key, name, &Value::binary(&b)),
            None => registry::delete_value(self.hive, &self.key, name),
        }
    }
    fn clear(&self, token: &str) -> Result<()> {
        registry::delete_value(self.hive, &self.backups, token)?;
        registry::delete_key_if_empty(self.hive, &self.backups)
    }
    fn update(
        &self,
        item: &Item,
        action: Action,
        mut verify: impl FnMut() -> Result<String>,
    ) -> Result<()> {
        ensure!(
            self.hive == User && item.action() == Some(action),
            "not an editable startup entry"
        );
        let token = token(item.source, &item.name);
        let read = || self.read(&item.name, &token);
        let state = read()?;
        let fingerprint = verify()?;
        ensure!(
            revision(&state, &fingerprint) == item.revision && !state.conflict(&fingerprint),
            "startup entry changed"
        );
        if action == Action::Restore {
            let saved = state.saved.as_ref().context("no startup backup")?;
            ensure!(
                verify()? == fingerprint && read()? == state,
                "startup entry changed"
            );
            if state.raw != saved.before {
                self.write(&item.name, saved.before)?;
            }
            ensure!(
                read()?
                    == Snapshot {
                        raw: saved.before,
                        saved: state.saved
                    },
                "could not verify original approval"
            );
            return self.clear(&token);
        }
        let on = action == Action::Enable;
        ensure!(
            state.saved.is_none() && enabled(state.raw) == Some(!on),
            "already changed"
        );
        let b = Backup {
            version: 1,
            fingerprint: fingerprint.clone(),
            before: state.raw,
            written: approval(on),
        };
        registry::write(
            self.hive,
            &self.backups,
            &token,
            &Value::text(&serde_json::to_string(&b)?),
        )?;
        let staged = Snapshot {
            raw: state.raw,
            saved: Some(b.clone()),
        };
        let result = (|| {
            ensure!(
                verify()? == fingerprint && read()? == staged,
                "startup entry changed while backing up"
            );
            self.write(&item.name, Some(b.written))?;
            ensure!(
                read()?
                    == Snapshot {
                        raw: Some(b.written),
                        saved: Some(b)
                    },
                "could not verify startup approval"
            );
            Ok(())
        })();
        if result.is_err() && read()? == staged {
            self.clear(&token)?;
        }
        result
    }
}

impl Snapshot {
    fn conflict(&self, fingerprint: &str) -> bool {
        self.saved.as_ref().is_some_and(|b| {
            b.fingerprint != fingerprint || (self.raw != Some(b.written) && self.raw != b.before)
        })
    }
}

fn token(s: Source, name: &str) -> String {
    digest(format!("{}\0{}", s.id(), name.to_lowercase()))
}
fn revision(state: &Snapshot, fingerprint: &str) -> String {
    digest(format!("{state:?}\0{fingerprint}"))
}
fn store(source: Source) -> Store {
    Store {
        hive: source.hive(),
        key: source.approved(),
        backups: BACKUP.into(),
    }
}

fn managed(source: Source) -> Result<bool> {
    if source != Source::Run {
        return Ok(false);
    }
    for hive in [User, Machine] {
        if registry::read(hive, POLICY, "DisableCurrentUserRun")?
            .is_some_and(|v| v.as_dword() != Some(0))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn inspect(source: Source, name: &str) -> Result<Item> {
    let target = target(source, name)?;
    let token = token(source, name);
    let path = target
        .path
        .filter(|v| !v.contains(char::is_control) && program::fixed(v));
    let mut missing = false;
    let mut company = None;
    let mut description = None;
    let mut valid = false;
    if let Some(local) = &path {
        match fs::metadata(local) {
            Ok(meta) if meta.is_file() => {
                valid = true;
                if local.to_ascii_lowercase().ends_with(".exe") {
                    (company, description) = program::info(local);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => missing = true,
            _ => {}
        }
    }
    let (state, recognized) = match store(source).read(name, &token) {
        Ok(s) => (s, true),
        Err(_) => (
            Snapshot {
                raw: None,
                saved: None,
            },
            false,
        ),
    };
    let revision = revision(&state, &target.fingerprint);
    let access = if !recognized {
        Access::Unknown
    } else if source.hive() == Machine {
        Access::Machine
    } else if managed(source)? {
        Access::Managed
    } else if state.conflict(&target.fingerprint) {
        Access::Conflict
    } else if (!valid && !missing || name.is_empty()) && state.saved.is_none() {
        Access::Unknown
    } else {
        Access::Ready
    };
    let id = format!(
        "{}-{}",
        source.id(),
        &digest(format!("{token}{}", target.fingerprint))[..16]
    );
    Ok(Item {
        id,
        name: name.into(),
        revision,
        source,
        path,
        company,
        description,
        missing,
        enabled: if recognized { enabled(state.raw) } else { None },
        saved: state.saved.is_some(),
        access,
    })
}

pub fn list() -> Inventory {
    let mut out = Inventory::default();
    for s in [
        Source::Run,
        Source::Folder,
        Source::MachineRun,
        Source::MachineRun32,
        Source::Common,
    ] {
        match names(s) {
            Ok(entries) => {
                for name in entries {
                    match inspect(s, &name) {
                        Ok(v) => out.items.push(v),
                        Err(e) => out.errors.push(format!(
                            "{} · {} · {e:#}",
                            s.id(),
                            name.escape_default()
                        )),
                    }
                }
            }
            Err(e) => out.errors.push(format!("{} · {e:#}", s.id())),
        }
    }
    out.items
        .sort_by_cached_key(|v| (!v.saved, v.source.hive() == Machine, v.name.to_lowercase()));
    out
}

pub fn change(item: &Item, action: Action) -> Result<()> {
    ensure!(item.action() == Some(action), "invalid startup action");
    // Only a fresh enumeration can authorize the name and source.
    let entries = names(item.source)?;
    if !entries.contains(&item.name) {
        bail!("startup entry disappeared");
    }
    ensure!(
        inspect(item.source, &item.name)? == *item,
        "startup entry changed since preview"
    );
    store(item.source).update(item, action, || {
        ensure!(!managed(item.source)?, "managed startup entry");
        Ok(target(item.source, &item.name)?.fingerprint)
    })?;
    crate::home::record("startup", action.id());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paths_exclude_arguments_and_ambiguous_targets() {
        assert_eq!(
            executable(r#""C:\Program Files\OneDrive.exe" /background"#).as_deref(),
            Some(r"C:\Program Files\OneDrive.exe")
        );
        assert_eq!(
            executable(r"C:\Program Files\Edge\msedge.exe --no-startup-window").as_deref(),
            Some(r"C:\Program Files\Edge\msedge.exe")
        );
        for s in [
            r"\\host\test.exe",
            r"notepad.exe",
            r"C:\folder\file.exe.bak",
            r#""C:\foo.exe"#,
            r"C:\x.exe:ads.exe",
        ] {
            assert!(executable(s).is_none());
        }
    }
    fn scratch() -> Result<Store> {
        let key = format!(
            r"Software\SillTest\startup-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        );
        ensure!(!registry::key_exists(User, &key)?, "test key in use");
        Ok(Store {
            hive: User,
            backups: format!(r"{key}\backup"),
            key,
        })
    }
    fn item(s: &Store) -> Result<Item> {
        let name = "测试 app";
        let state = s.read(name, &token(Source::Run, name))?;
        Ok(Item {
            id: String::new(),
            source: Source::Run,
            name: name.into(),
            company: None,
            description: None,
            enabled: enabled(state.raw),
            missing: false,
            path: Some("test".into()),
            revision: revision(&state, &digest("a")),
            access: Access::Ready,
            saved: state.saved.is_some(),
        })
    }
    #[test]
    fn exact_approval_including_missing_and_timestamp_round_trips() -> Result<()> {
        let store = scratch()?;
        let verify = || Ok(digest("a"));
        for before in [None, Some(approval(true)), Some(approval(false))] {
            store.write("测试 app", before)?;
            let a = item(&store)?;
            let action = a.action().unwrap();
            store.update(&a, action, verify)?;
            let b = item(&store)?;
            assert_eq!(b.enabled, a.enabled.map(|v| !v));
            assert_eq!(b.action(), Some(Action::Restore));
            assert_eq!(registry::names(User, &store.key)?, vec![b.name.clone()]);
            assert!(
                store
                    .update(&b, Action::Restore, || Ok(digest("other")))
                    .is_err()
            );
            assert_eq!(b, item(&store)?);
            store.update(&b, Action::Restore, verify)?;
            assert_eq!(item(&store)?, a);
            assert_eq!(
                registry::read(User, &store.key, &a.name)?,
                before.map(|b| Value::binary(&b))
            );
        }
        store.write("测试 app", None)?;
        registry::delete_key_if_empty(User, &store.key)?;
        registry::delete_key_if_empty(User, r"Software\SillTest")
    }
    #[test]
    fn replacement_during_backup_and_unknown_layouts_are_never_written() -> Result<()> {
        let store = scratch()?;
        let mut v = item(&store)?;
        let mut i = 0;
        assert!(
            store
                .update(&v, Action::Disable, || {
                    i += 1;
                    Ok(digest(if i == 1 { "a" } else { "b" }))
                })
                .is_err()
        );
        assert_eq!(v, item(&store)?);
        v.source = Source::MachineRun;
        assert!(v.action().is_none());
        store.write(&v.name, Some([6; 12]))?;
        assert!(item(&store).is_err());
        assert_eq!(
            registry::read(User, &store.key, &v.name)?,
            Some(Value::binary(&[6; 12]))
        );
        store.write(&v.name, None)?;
        registry::delete_key_if_empty(User, &store.key)?;
        registry::delete_key_if_empty(User, r"Software\SillTest")
    }
}
