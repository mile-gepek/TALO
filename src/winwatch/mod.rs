use std::{
    collections::HashMap,
    io,
    pin::Pin,
    task::{Context, Poll},
};

use async_channel::Receiver;
use thiserror::Error;

use futures_core::Stream;

pub mod niri;

pub mod config;
pub use config::WatcherAction;
pub mod service;

use crate::winwatch::{config::RuleSet, niri::Niri};

#[derive(Clone, Debug)]
pub struct WindowInfo {
    id: u64,
    app_id: Option<String>,
    title: Option<String>,
    // fullscreen: bool,
}

#[derive(Error, Debug)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("{0}")]
    Protocol(String),
}

/// The stream of [`actions`] produced based on the [`rule set`] it was created with.
///
/// [`actions`]: WatcherAction
/// [`rule set`]: RuleSet
#[derive(Clone, Debug)]
pub struct WindowWatcherStream {
    rx: Pin<Box<Receiver<Result<WatcherAction, Error>>>>,
}

impl Stream for WindowWatcherStream {
    type Item = Result<WatcherAction, Error>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.as_mut().poll_next(cx)
    }
}

/// The trait that's used for tracking the state of opened/focused windows.
///
/// This trait should be implemented once per DE/compositor.
pub trait WindowWatch: Send + 'static {
    /// The entry point for the backend.
    ///
    /// This function should loop indefinitely, and call the emit function when the window state changes.
    fn watch_windows(self, emit: &mut dyn FnMut(&WindowState) -> bool) -> Result<(), Error>;
}

/// Spawns a thread which uses a [`watcher`] backend and [`rule set`] to decide [`actions`].
///
/// [`watcher`]: WindowWatch
/// [`rule set`]: RuleSet
/// [`actions`]: WatcherAction
fn spawn<B: WindowWatch>(backend: B, rule_set: RuleSet) -> io::Result<WindowWatcherStream> {
    let (tx, rx) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("window-watcher".into())
        .spawn(move || {
            let mut last_action = WatcherAction::Resume;
            // The rule set is matched everytime the window watcher calls the emit function with an updated window state.
            // As rules and rule sets are stateless, we only send the update if the action changed from the previous call.
            let mut emit = |window_state: &WindowState| {
                let action = rule_set.action(window_state);
                if last_action != action {
                    last_action = action;
                    _ = tx.send_blocking(Ok(action));
                }
                true
            };
            if let Err(err) = backend.watch_windows(&mut emit) {
                let _ = tx.send_blocking(Err(err));
            }
        })?;
    Ok(WindowWatcherStream { rx: Box::pin(rx) })
}

#[derive(Default)]
pub struct WindowState {
    windows: HashMap<u64, WindowInfo>,
    focused: Option<u64>,
}

impl WindowState {
    fn focused_window(&self) -> Option<WindowInfo> {
        self.focused.and_then(|id| self.windows.get(&id).cloned())
    }

    fn focus_moved(&mut self, new_focus: Option<u64>) {
        if self.focused == new_focus {
            return;
        }
        self.focused = new_focus;
    }
}

pub fn start_from_system(blacklist_rules: RuleSet) -> io::Result<WindowWatcherStream> {
    let backend = if std::env::var("NIRI_SOCKET").is_ok() {
        Niri::default()
    } else {
        panic!("Unsupported DE / compositor")
    };
    spawn(backend, blacklist_rules)
}
