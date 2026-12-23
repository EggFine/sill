# AGENTS.md

Sill is a toolbox for Windows: Rust, GPUI Kit 1.1 (gpui-fast) and neo-ui. See
README.md for the crates and the commands. Talk to the user in Chinese.

## Rules

- **`sill-core` has no UI.** Each tool is one module that detects, applies and
  restores. The app and `sill-cli` only show and call it.
- **Every change to the system can be undone.** Back up the original value
  before writing, and restore exactly that. Detection never writes.
- **Backups an elevated step reads live where only administrators write**
  (`HKLM\SOFTWARE\Sill`), never in a file or in `HKCU`: whoever could change
  one would choose what is written with administrator rights.
- **Elevation is one fixed step.** The program starts itself again with
  `--elevated-step <name>`; names come from a closed list and carry no paths
  or values. Each program calls `sill_core::run_elevated_step` first in `main`.
- **Decide with pure functions.** Read the facts from Windows first, then
  decide in functions that tests can call (`context_menu::resolve`, `plan`).
- **Tests never change the real system.** Pages get their system calls as a
  `Tool` of function pointers; registry tests use `HKCU\Software\SillTest`.
- **`unsafe` lives only in `sill-core`'s `sys` module**, each use with a
  `SAFETY` comment. The app and the CLI forbid it.
- **neo-ui's controls, not the kit's.** Sizes and colours come from `neo_look`
  and `cx.theme()`. neo-ui's guides are in its repository, `skills/neo-ui/`.
- **neo-ui is pinned.** All five `rev`s in `Cargo.toml` move together, and
  `gpui-kit` keeps the version and features neo-ui uses.
- **Words on screen** go in `crates/app/locales/app.yml`, in `en` and `zh-CN`.
  The name is Sill in both; it has no Chinese name.
- Before finishing: `cargo fmt --all`, clippy with `-D warnings`, the tests,
  and a look at the real window in light, dark, `en` and `zh-CN`.

## The Windows 11 context menu

Found by reading shell32 and explorerframe of build 26340 with their symbols:

- Explorer creates a "context menu presenter" with COM and opens the classic
  menu when that fails. A blank default value in the component's
  `InProcServer32` makes it fail.
- With the Windows feature 60813048 off it is
  `{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}`; with it on,
  `{51668040-5e31-4023-bbe3-149163bd80f1}`.
- An elevated Explorer (the built-in Administrator account) ignores `HKCU`
  COM registrations, so the value must be blanked in `HKLM`.
- The `HKLM` key belongs to SYSTEM and administrators may only read it.
  Opening it with `REG_OPTION_BACKUP_RESTORE` and `SeBackupPrivilege` and
  `SeRestorePrivilege` enabled writes it without changing its owner or
  permissions. Tested on build 26340.
- Explorer has to restart to pick the change up. That closes its folder
  windows and stops file copies: ask first, and open the windows again.
- Ending Explorer with an exit code other than 0 has Windows start it again
  by itself, with the user's normal rights.
- Not tested yet: under an ordinary account, blanking the newer component in
  `HKCU` and the UAC prompt. (`TokenElevation` says yes for a restricted token
  too, so `sys::process::elevated` asks for membership of Administrators.)

## The Open File warning

Tested on build 26340 by having the running Explorer open marked files:

- The user policy `Policies\Associations\LowRiskFileTypes` turns the warning
  off for the kinds it lists and leaves the mark of the web on the files.
- Explorer keeps the policies it has read. Broadcasting `WM_SETTINGCHANGE`
  with `Policy` makes it read them again, so no restart is needed.
- The machine's list counts instead of the user's where there is one, and
  `HighRiskFileTypes` counts over both.
- `HKCU\…\Policies` is read-only for the user. The elevated step writes to
  the account that owns the desktop (`HKEY_USERS\<SID>`), because UAC may
  have run it as another administrator.
- A test that has Explorer open a marked file blocks until the warning is
  answered: start it from another process and close the warning.
