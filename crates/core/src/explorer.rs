//! Restarting File Explorer, for the changes it reads only as it starts.
//!
//! Ending it closes its folder windows and stops the file copies it runs, so
//! a program shows [`look`]'s findings and asks before it calls [`restart`].

use std::process::Command;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};

use crate::sys::{process, shell};

/// What restarting Explorer would interrupt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Running {
    /// The folders open in its windows, one for each tab.
    pub folders: Vec<String>,
    /// Whether it is copying, moving or deleting files.
    pub busy: bool,
}

/// What came of a restart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restarted {
    /// The folders that were open and could not be opened again.
    pub lost: Vec<String>,
}

/// The process that shows the desktop now, `None` when there is none. A
/// different one than before means that Explorer has restarted.
pub fn desktop_process() -> Option<u32> {
    shell::desktop_process()
}

/// Looks at what Explorer is doing. Changes nothing.
pub fn look() -> Result<Running> {
    Ok(Running {
        folders: process::on_com_thread(shell::open_folders)?,
        busy: shell::file_operation_running(),
    })
}

/// Ends Explorer, waits for its desktop to come back, and opens the folders
/// it had open again, each in a window of its own.
pub fn restart() -> Result<Restarted> {
    // Without the list there is no opening them again: better not to start.
    let folders = process::on_com_thread(shell::open_folders)?;
    let old = shell::explorer_processes()?;
    let desktop = shell::desktop_process();
    // The desktop's last: Windows starts a new one as soon as it is gone.
    for pid in old.iter().filter(|pid| Some(**pid) != desktop) {
        // Another account's, or gone already: not in the way.
        let _ = shell::end_process(*pid);
    }
    if let Some(pid) = desktop {
        shell::end_process(pid)?;
    }
    if !shell::wait_for_desktop(&old, Duration::from_secs(8)) {
        // Windows did not start it by itself, as when that is turned off.
        Command::new(explorer())
            .spawn()
            .context("start File Explorer")?;
        if !shell::wait_for_desktop(&old, Duration::from_secs(15)) {
            bail!("File Explorer did not come back; press Ctrl+Shift+Esc and run explorer.exe");
        }
    }
    Ok(Restarted {
        lost: reopen(folders),
    })
}

/// Opens `folders` that are not open, and gives back those that would not.
fn reopen(folders: Vec<String>) -> Vec<String> {
    // The desktop is there a moment before Explorer opens folders.
    std::thread::sleep(Duration::from_millis(1_500));
    // Windows may have opened some itself, as it can after a sign-in.
    let mut missing = still_missing(&folders);
    for folder in &missing {
        // What does not open is found missing below.
        let _ = Command::new(explorer()).arg(open_name(folder)).spawn();
        std::thread::sleep(Duration::from_millis(400));
    }
    for _ in 0..20 {
        if missing.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
        missing = still_missing(&folders);
    }
    missing
}

fn still_missing(wanted: &[String]) -> Vec<String> {
    let open = process::on_com_thread(shell::open_folders).unwrap_or_default();
    missing(wanted, open)
}

/// What is in `wanted` and not in `open`, each as often as it is short.
fn missing(wanted: &[String], mut open: Vec<String>) -> Vec<String> {
    wanted
        .iter()
        .filter(
            |folder| match open.iter().position(|each| each == *folder) {
                Some(ix) => {
                    open.swap_remove(ix);
                    false
                }
                None => true,
            },
        )
        .cloned()
        .collect()
}

/// How Explorer's command line names `folder`: `shell:` before a place that
/// is not a path, such as This PC.
fn open_name(folder: &str) -> String {
    if folder.starts_with("::") {
        format!("shell:{folder}")
    } else {
        folder.to_string()
    }
}

fn explorer() -> std::path::PathBuf {
    shell::windows_directory().join("explorer.exe")
}

#[cfg(test)]
mod tests {
    use super::{missing, open_name};

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_folder_open_twice_is_missing_until_it_is_open_twice() {
        let wanted = names(&[r"C:\a", r"C:\b", r"C:\a"]);
        assert_eq!(
            missing(&wanted, names(&[r"C:\a"])),
            names(&[r"C:\b", r"C:\a"])
        );
        assert_eq!(missing(&wanted, wanted.clone()), names(&[]));
        assert_eq!(missing(&wanted, names(&[r"C:\c"])), wanted);
    }

    #[test]
    fn places_that_are_not_paths_open_by_the_shell() {
        assert_eq!(open_name(r"D:\My files"), r"D:\My files");
        let this_pc = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
        assert_eq!(open_name(this_pc), format!("shell:{this_pc}"));
    }
}
