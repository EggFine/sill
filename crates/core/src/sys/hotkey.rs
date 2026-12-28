//! A thread message queue owns exactly the explicitly requested shortcuts.
//! No hooks, keyboard polling or access to unrelated input.
use anyhow::{Context as _, Result, ensure};
use std::{sync::mpsc, thread};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
        },
        WindowsAndMessaging::{
            GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
        },
    },
};
pub struct Owner {
    tid: u32,
    worker: Option<thread::JoinHandle<()>>,
}
impl Drop for Owner {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            if worker.is_finished() {
                let _ = worker.join();
                return;
            }
            // SAFETY: the ready handshake guarantees the thread has a message
            // queue. WM_QUIT requires no pointers and unregisters on that thread.
            if unsafe { PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
                let _ = worker.join();
            }
        }
    }
}
struct Registered(Vec<i32>);
impl Drop for Registered {
    fn drop(&mut self) {
        for id in &self.0 {
            // SAFETY: these thread-local IDs were successfully registered
            // by this same thread with no associated HWND.
            let _ = unsafe { UnregisterHotKey(None, *id) };
        }
    }
}
pub fn start(keys: Vec<(usize, u32, u32)>, send: impl Fn(usize) + Send + 'static) -> Result<Owner> {
    ensure!(!keys.is_empty(), "empty shortcut list");
    let (ready, wait) = mpsc::sync_channel::<Result<u32>>(1);
    let worker = thread::Builder::new()
        .name("sill-shortcuts".into())
        .spawn(move || {
            let mut registered = Registered(Vec::new());
            let mut msg = MSG::default();
            // SAFETY: PeekMessage ensures this thread has a queue. MSG is initialized
            // and remains writable, no window or pointers are shared with the caller.
            let tid = unsafe {
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                GetCurrentThreadId()
            };
            for (slot, mods, key) in keys {
                let id = slot as i32 + 1;
                // SAFETY: a small nonzero thread-local ID and validated virtual key.
                let result = unsafe {
                    RegisterHotKey(None, id, HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT, key)
                };
                if let Err(e) = result {
                    drop(registered);
                    let _ =
                        ready.send(Err(anyhow::Error::from(e).context(format!("shortcut {id}"))));
                    return;
                }
                registered.0.push(id);
            }
            if ready.send(Ok(tid)).is_err() {
                return;
            }
            loop {
                // SAFETY: synchronous thread-message retrieval into our local MSG.
                if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 {
                    break;
                }
                if msg.message == WM_HOTKEY && registered.0.contains(&(msg.wParam.0 as i32)) {
                    send(msg.wParam.0 - 1);
                }
            }
        })?;
    let tid = wait.recv().context("shortcut worker did not start")??;
    Ok(Owner {
        tid,
        worker: Some(worker),
    })
}
