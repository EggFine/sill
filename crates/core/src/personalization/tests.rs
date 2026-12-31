//! A private backend. No test calls Windows or edits a real preference.
use super::*;
use Access::*;
use Applied::*;
use Setting::*;
use State::*;

#[derive(Default)]
struct Memory {
    current: Vec<(Setting, u32)>,
    backups: Vec<(Setting, Value)>,
    managed: Option<Setting>,
    denied: Option<Setting>,
    writes: Vec<Setting>,
}

impl Memory {
    fn put(&mut self, setting: Setting, value: Option<u32>) {
        self.current.retain(|(s, _)| *s != setting);
        self.current.extend(value.map(|v| (setting, v)));
    }

    fn edit(&self, setting: Setting, after: State) -> Edit {
        Edit {
            setting,
            before: inspect(self, setting).unwrap().status.value,
            after,
        }
    }
}

impl Store for Memory {
    fn backup(&self, setting: Setting) -> Result<Option<Backup>> {
        self.backups
            .iter()
            .find(|(s, _)| *s == setting)
            .map(|(_, v)| Backup::parse(setting, v))
            .transpose()
    }

    fn save(&mut self, setting: Setting, value: Option<Backup>) -> Result<()> {
        self.backups.retain(|(s, _)| *s != setting);
        self.backups.extend(value.map(|v| (setting, v.value())));
        Ok(())
    }

    fn read(&self, setting: Setting) -> Result<(Access, Option<u32>)> {
        let raw = self
            .current
            .iter()
            .find(|(s, _)| *s == setting)
            .map(|(_, n)| *n);
        Ok((
            if self.managed == Some(setting) {
                Managed
            } else {
                Ready
            },
            raw,
        ))
    }

    fn write(&mut self, setting: Setting, value: Option<u32>) -> Result<()> {
        ensure!(self.denied != Some(setting), "access denied");
        self.writes.push(setting);
        self.put(setting, value);
        Ok(())
    }
}

#[test]
fn every_supported_value_and_absent_key_round_trip_exactly() -> Result<()> {
    let catalog: Vec<_> = Setting::catalog().collect();
    for (index, setting) in catalog.iter().copied().enumerate() {
        assert!(!catalog[..index].iter().any(|s| s.id() == setting.id()));
        for raw in [None, Some(0), Some(1), Some(2), Some(3)] {
            if setting.decode(raw) == Other {
                continue;
            }
            for &target in setting.options() {
                let mut system = Memory::default();
                system.put(setting, raw);
                let edit = system.edit(setting, target);
                assert!(system.writes.is_empty() && system.backups.is_empty());
                assert_eq!(run(&mut system, &[edit]), [(setting, Done)]);
                assert_eq!(inspect(&system, setting)?.status.value, target);
                if edit.before == target {
                    assert!(system.writes.is_empty() && system.backups.is_empty());
                } else {
                    let entry = change(&system, setting)?.unwrap();
                    assert_eq!(
                        (entry.before, entry.current, entry.conflict),
                        (edit.before, target, false)
                    );
                    restore(&mut system, setting)?;
                }
                assert_eq!(system.read(setting)?.1, raw);
                assert!(system.backups.is_empty());
            }
        }
    }
    Ok(())
}

#[test]
fn search_can_change_repeatedly_and_detect_an_external_edit() -> Result<()> {
    let mut system = Memory::default();
    for target in [Icon, Box, Label] {
        let edit = system.edit(Search, target);
        assert_eq!(run(&mut system, &[edit]), [(Search, Done)]);
        assert_eq!(system.backup(Search)?.unwrap().original, None);
    }
    system.put(Search, Some(0));
    assert!(change(&system, Search)?.unwrap().conflict);
    assert!(restore(&mut system, Search).is_err());
    assert_eq!(system.read(Search)?.1, Some(0));
    assert!(system.backup(Search)?.is_some());
    Ok(())
}

#[test]
fn choosing_the_original_removes_the_backup_and_preserves_mouse_level_two() -> Result<()> {
    let mut system = Memory::default();
    system.put(Acceleration, Some(2));
    for target in [Off, On] {
        let edit = system.edit(Acceleration, target);
        assert_eq!(run(&mut system, &[edit]), [(Acceleration, Done)]);
    }
    assert_eq!(system.read(Acceleration)?.1, Some(2));
    assert!(system.backups.is_empty());
    Ok(())
}

#[test]
fn stale_duplicate_and_managed_selections_write_nothing() {
    let mut system = Memory::default();
    let edits = [system.edit(Computer, On), system.edit(TaskView, Off)];
    system.managed = Some(TaskView);
    assert!(matches!(run(&mut system, &edits)[1].1, Failed(_)));
    system.managed = None;
    system.put(TaskView, Some(0));
    assert!(matches!(run(&mut system, &edits)[1].1, Failed(_)));
    assert!(matches!(run(&mut system, &[edits[0]; 2])[1].1, Failed(_)));
    assert!(system.writes.is_empty() && system.backups.is_empty());
}

#[test]
fn failed_second_step_keeps_only_real_changes_and_stops() -> Result<()> {
    let mut system = Memory {
        denied: Some(Widgets),
        ..Default::default()
    };
    let edits = [
        system.edit(Computer, On),
        system.edit(Widgets, Off),
        system.edit(Transparency, Off),
    ];
    assert_eq!(
        run(&mut system, &edits),
        [
            (Computer, Done),
            (Widgets, Failed("access denied".into())),
            (Transparency, NotRun)
        ]
    );
    assert_eq!(system.writes, [Computer]);
    assert_eq!(system.backups.len(), 1);
    system.managed = Some(Computer);
    assert!(restore(&mut system, Computer).is_err());
    assert!(change(&system, Computer)?.unwrap().conflict);
    Ok(())
}

#[test]
fn invalid_backup_or_unsupported_value_is_never_normalized() {
    let mut system = Memory::default();
    system.put(Alignment, Some(7));
    assert_eq!(
        inspect(&system, Alignment).unwrap().status.access,
        Unsupported
    );
    for invalid in ["v1:0:2", "v1:-:99", "v0:0:1", "1", "v1:42:1", "v1:0:1:2"] {
        assert!(Backup::parse(Alignment, &Value::text(invalid)).is_err());
    }
    assert!(Backup::parse(Animation, &Value::text("v1:-:1")).is_err());
    assert_eq!(Computer.decode(Some(0)), On);
    assert_eq!(RecycleBin.decode(None), On);
    assert_eq!(Search.decode(Some(3)), Label);
    assert_eq!(SystemTheme.decode(Some(0)), Dark);
}
