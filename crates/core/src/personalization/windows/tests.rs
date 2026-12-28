use super::super::{Applied, Edit, change, inspect, restore, run};
use crate::changes::State;
use crate::sys::registry as real;
use crate::sys::registry::Hive;

use super::*;

#[test]
fn taskbar_options_are_gated_by_build() {
    assert!(!supports_taskbar(Setting::Alignment, 19045, 9000));
    assert!(supports_taskbar(Setting::Alignment, 22000, 0));
    assert!(!supports_taskbar(Setting::Search, 22621, 1343));
    assert!(supports_taskbar(Setting::Search, 22621, 1344));
    assert!(supports_taskbar(Setting::Search, 26100, 0));
}

// Only this module's test build redirects the registry. The real Win32
// read/write/delete APIs still run, all under one private HKCU leaf per test.
// Using the hive and full path in each value's name keeps policies distinct.
pub(super) mod registry {
    use super::*;

    fn root() -> String {
        format!(
            r"Software\SillTest\prefs-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        )
    }

    fn name(hive: Hive, path: &str, value: &str) -> String {
        format!(r"{hive:?}\{path}\{value}")
    }

    pub fn key_exists(hive: Hive, path: &str) -> Result<bool> {
        Ok(read(hive, path, "")?.is_some())
    }
    pub fn read(hive: Hive, path: &str, value: &str) -> Result<Option<Value>> {
        real::read(User, &root(), &name(hive, path, value))
    }

    pub fn write(hive: Hive, path: &str, value: &str, data: &Value) -> Result<()> {
        real::write(User, &root(), &name(hive, path, value), data)
    }

    pub fn delete_value(hive: Hive, path: &str, value: &str) -> Result<()> {
        real::delete_value(User, &root(), &name(hive, path, value))
    }

    pub fn delete_key_if_empty(_: Hive, _: &str) -> Result<()> {
        real::delete_key_if_empty(User, &root())
    }

    pub struct Scratch;

    impl Scratch {
        pub fn new() -> Result<Self> {
            ensure!(!real::key_exists(User, &root())?, "test key in use");
            Ok(Self)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = real::delete_key(User, &root());
            let _ = real::delete_key_if_empty(User, r"Software\SillTest");
        }
    }
}

fn client() -> Result<registry::Scratch> {
    let scratch = registry::Scratch::new()?;
    registry::write(Machine, VERSION, "InstallationType", &Value::text("Client"))?;
    registry::write(
        Machine,
        VERSION,
        "CurrentBuildNumber",
        &Value::text("26100"),
    )?;
    Ok(scratch)
}

fn edit(setting: Setting, after: State) -> Result<Edit> {
    Ok(Edit {
        setting,
        before: inspect(&Windows, setting)?.status.value,
        after,
    })
}

#[test]
fn client_taskbar_survives_reopen_and_restores_missing_and_explicit_values() -> Result<()> {
    use Setting::*;
    let _scratch = client()?;
    registry::write(User, ADVANCED, "TaskbarAl", &Value::dword(1))?;
    registry::write(User, ADVANCED, "ShowTaskViewButton", &Value::dword(0))?;
    let edits = [
        edit(Alignment, State::Left)?,
        edit(Search, State::Icon)?,
        edit(Widgets, State::Off)?,
        edit(TaskView, State::On)?,
    ];
    for edit in edits {
        assert!(change(&Windows, edit.setting)?.is_none());
    }
    // No shell notifications. Only the four registry-backed settings above.
    let report = run(&mut Windows, &edits);
    assert!(
        report.iter().all(|(_, result)| *result == Applied::Done),
        "{report:?}"
    );
    for (key, name, value) in [
        (ADVANCED, "TaskbarAl", 0),
        (SEARCH, "SearchboxTaskbarMode", 1),
        (ADVANCED, "TaskbarDa", 0),
        (ADVANCED, "ShowTaskViewButton", 1),
    ] {
        assert_eq!(registry::read(User, key, name)?, Some(Value::dword(value)));
    }
    for (mode, raw) in [(State::Box, 2), (State::Label, 3), (State::Hidden, 0)] {
        assert_eq!(
            run(&mut Windows, &[edit(Search, mode)?]),
            [(Search, Applied::Done)]
        );
        assert_eq!(
            registry::read(User, SEARCH, "SearchboxTaskbarMode")?,
            Some(Value::dword(raw))
        );
    }
    for edit in edits {
        let saved = change(&Windows, edit.setting)?.unwrap();
        assert_eq!(saved.before, edit.before);
        assert!(!saved.conflict);
        restore(&mut Windows, edit.setting)?;
        assert_eq!(registry::read(User, BACKUP, edit.setting.id())?, None);
    }
    assert_eq!(
        registry::read(User, ADVANCED, "TaskbarAl")?,
        Some(Value::dword(1))
    );
    assert_eq!(
        registry::read(User, ADVANCED, "ShowTaskViewButton")?,
        Some(Value::dword(0))
    );
    assert_eq!(registry::read(User, SEARCH, "SearchboxTaskbarMode")?, None);
    assert_eq!(registry::read(User, ADVANCED, "TaskbarDa")?, None);
    Ok(())
}

#[test]
fn client_build_with_server_installation_type_must_stay_read_only() -> Result<()> {
    let _scratch = client()?;
    let edit = edit(Setting::Alignment, State::Left)?;
    registry::write(Machine, VERSION, "InstallationType", &Value::text("Server"))?;
    for setting in Setting::ALL
        .into_iter()
        .filter(|s| s.group() == Group::Taskbar)
    {
        assert_eq!(access(setting)?, Access::Unsupported);
    }
    assert!(matches!(
        run(&mut Windows, &[edit])[0].1,
        Applied::Failed(_)
    ));
    assert!(Windows.backup(edit.setting)?.is_none());
    assert!(registry::read(User, ADVANCED, "TaskbarAl")?.is_none());
    Ok(())
}

#[test]
fn changing_policy_prevents_a_batch_and_preserves_a_pending_restore() -> Result<()> {
    use Setting::*;
    let _scratch = client()?;
    let edits = [edit(Alignment, State::Left)?, edit(Search, State::Icon)?];
    for hive in [User, Machine] {
        registry::write(
            hive,
            SEARCH_POLICY,
            "ConfigureSearchOnTaskbarMode",
            &Value::dword(0),
        )?;
        assert_eq!(access(Search)?, Access::Managed);
        let report = run(&mut Windows, &edits);
        assert_eq!(report[0].1, Applied::NotRun);
        assert!(matches!(report[1].1, Applied::Failed(_)));
        assert_eq!(registry::read(User, ADVANCED, "TaskbarAl")?, None);
        assert_eq!(Windows.backup(Alignment)?, None);
        registry::delete_value(hive, SEARCH_POLICY, "ConfigureSearchOnTaskbarMode")?;
    }
    assert_eq!(run(&mut Windows, &edits[..1]), [(Alignment, Applied::Done)]);
    registry::write(Machine, POLICIES, "NoSetTaskbar", &Value::dword(1))?;
    assert!(change(&Windows, Alignment)?.unwrap().conflict);
    assert!(restore(&mut Windows, Alignment).is_err());
    assert_eq!(
        registry::read(User, ADVANCED, "TaskbarAl")?,
        Some(Value::dword(0))
    );
    assert!(Windows.backup(Alignment)?.is_some());
    registry::delete_value(Machine, POLICIES, "NoSetTaskbar")?;
    restore(&mut Windows, Alignment)?;
    assert!(Windows.backup(Alignment)?.is_none());
    Ok(())
}

#[test]
fn unexpected_taskbar_data_and_external_edits_are_left_alone() -> Result<()> {
    use Setting::*;
    let _scratch = client()?;
    let name = "SearchboxTaskbarMode";
    registry::write(User, SEARCH, name, &Value::text("1"))?;
    assert!(inspect(&Windows, Search).is_err());
    assert!(Windows.backup(Search)?.is_none());
    registry::write(User, SEARCH, name, &Value::dword(3))?;
    assert_eq!(
        run(&mut Windows, &[edit(Search, State::Icon)?]),
        [(Search, Applied::Done)]
    );
    registry::write(User, SEARCH, name, &Value::dword(2))?;
    assert_eq!(inspect(&Windows, Search)?.status.access, Access::Conflict);
    assert!(restore(&mut Windows, Search).is_err());
    assert_eq!(registry::read(User, SEARCH, name)?, Some(Value::dword(2)));
    assert_eq!(Windows.backup(Search)?.unwrap().original, Some(3));
    Ok(())
}

#[test]
fn quiet_controls_respect_machine_policy_and_absent_packages() -> Result<()> {
    use Setting::*;
    let _scratch = client()?;
    assert_eq!(
        inspect(&Windows, StoreSuggestions)?.status.access,
        Access::Unsupported
    );
    assert_eq!(
        inspect(&Windows, CopilotButton)?.status.access,
        Access::Unsupported
    );
    registry::write(
        Machine,
        SEARCH_POLICY,
        "EnableDynamicContentInWSB",
        &Value::dword(1),
    )?;
    assert_eq!(
        inspect(&Windows, Highlights)?.status.access,
        Access::Managed
    );
    let current = Setting::QUIET
        .into_iter()
        .map(|s| Ok((s, inspect(&Windows, s)?.status)))
        .collect::<Result<Vec<_>>>()?;
    let edits = super::super::quiet_preset(current);
    assert!(
        !edits
            .iter()
            .any(|e| matches!(e.setting, Highlights | CopilotButton | StoreSuggestions))
    );
    assert!(edits.iter().any(|e| e.setting == StartTips));
    assert!(
        run(&mut Windows, &edits)
            .iter()
            .all(|(_, r)| *r == Applied::Done)
    );
    assert_eq!(
        registry::read(User, CONTENT, "SubscribedContent-310093Enabled")?,
        Some(Value::dword(0))
    );
    for e in edits {
        restore(&mut Windows, e.setting)?;
        assert_eq!(inspect(&Windows, e.setting)?.raw, None);
    }
    Ok(())
}

#[test]
fn view_pairs_restore_exactly_without_resetting_other_folders() -> Result<()> {
    use Setting::*;
    let _scratch = client()?;
    registry::write(User, GENERIC, "IconSize", &Value::dword(96))?;
    for &v in DefaultView.options() {
        let target = edit(DefaultView, v)?;
        assert_eq!(run(&mut Windows, &[target]), [(DefaultView, Applied::Done)]);
        assert_eq!(inspect(&Windows, DefaultView)?.status.value, v);
        restore(&mut Windows, DefaultView)?;
        assert_eq!(read_template()?, None);
    }
    registry::write(User, GENERIC, "Mode", &Value::dword(4))?;
    assert_eq!(
        inspect(&Windows, DefaultView)?.status.access,
        Access::Unsupported
    );
    registry::write(User, GENERIC, "LogicalViewMode", &Value::dword(1))?;
    let target = edit(DefaultView, State::List)?;
    assert_eq!(run(&mut Windows, &[target]), [(DefaultView, Applied::Done)]);
    restore(&mut Windows, DefaultView)?;
    assert_eq!(
        registry::read(User, GENERIC, "Mode")?,
        Some(Value::dword(4))
    );
    assert_eq!(
        registry::read(User, GENERIC, "LogicalViewMode")?,
        Some(Value::dword(1))
    );
    assert_eq!(
        registry::read(User, GENERIC, "IconSize")?,
        Some(Value::dword(96))
    );
    Ok(())
}
#[test]
fn classic_menu_blocks_restore_absence_but_never_unblock_external_entries() -> Result<()> {
    let _scratch = client()?;
    for s in Setting::EXPLORER {
        let Target::Extension(id) = s.target() else {
            continue;
        };
        assert_eq!(inspect(&Windows, s)?.status.access, Access::Unsupported);
        registry::write(
            Machine,
            &format!(r"Software\Classes\CLSID\{id}"),
            "",
            &Value::text("extension"),
        )?;
        let target = edit(s, State::Off)?;
        assert_eq!(run(&mut Windows, &[target]), [(s, Applied::Done)]);
        assert_eq!(registry::read(User, BLOCKED, id)?, Some(Value::text("")));
        restore(&mut Windows, s)?;
        assert_eq!(registry::read(User, BLOCKED, id)?, None);
        registry::write(User, BLOCKED, id, &Value::text(""))?;
        assert_eq!(inspect(&Windows, s)?.status.access, Access::Managed);
        let target = edit(s, State::On)?;
        assert!(matches!(
            run(&mut Windows, &[target])[0].1,
            Applied::Failed(_)
        ));
        assert_eq!(registry::read(User, BLOCKED, id)?, Some(Value::text("")));
    }
    Ok(())
}
