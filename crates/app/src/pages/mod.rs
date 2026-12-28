//! What each page shows under its title.

pub mod audio;
pub mod automation;
pub mod batch;
pub mod changes;
pub mod clipboard;
pub mod context_menu;
pub mod control;
pub mod files;
pub mod folders;
pub mod home;
pub mod layouts;
pub mod open_warning;
pub mod personalization;
pub mod profiles;
pub mod quick;
pub mod recovery;
pub mod scenes;
pub mod startup;
pub mod studio;
pub mod updates;

use gpui_kit::{AppContext as _, Context, Task, Window};

/// Runs `work` in the background and hands what came of it to `then`, on the
/// view. The view keeps the task: dropping it drops `then`.
fn in_background<V: 'static, T: Send + 'static>(
    window: &mut Window,
    cx: &mut Context<V>,
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(&mut V, T, &mut Window, &mut Context<V>) + 'static,
) -> Task<()> {
    let working = cx.background_spawn(async move { work() });
    let task = cx.spawn_in(window, async move |view, cx| {
        let done = working.await;
        // The window may be gone by now.
        let _ = view.update_in(cx, |view, window, cx| {
            then(view, done, window, cx);
            cx.notify();
        });
    });
    cx.notify();
    task
}
