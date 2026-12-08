use niri_ipc::{Event, Request, Window, socket::Socket};

use super::{Error, WindowInfo, WindowState, WindowWatch};

impl From<Window> for WindowInfo {
    fn from(window: Window) -> Self {
        Self::from(&window)
    }
}

impl From<&Window> for WindowInfo {
    fn from(window: &Window) -> Self {
        WindowInfo {
            id: window.id,
            app_id: window.app_id.clone(),
            title: window.title.clone(),
        }
    }
}

#[derive(Default)]
pub struct Niri {
    window_state: WindowState,
}

impl Niri {
    fn apply_event(&mut self, event: Event) {
        match event {
            Event::WindowsChanged { windows } => {
                let opened_windows: Vec<_> = windows.iter().map(WindowInfo::from).collect();
                self.window_state.windows = opened_windows
                    .iter()
                    .map(|window| (window.id, window.clone()))
                    .collect();

                let focused = windows
                    .iter()
                    .find(|window| window.is_focused)
                    .map(|window| window.id);
                self.window_state.focus_moved(focused);
            }
            Event::WindowOpenedOrChanged { window } => {
                let new_window: WindowInfo = window.clone().into();
                self.window_state
                    .windows
                    .insert(window.id, new_window.clone());

                if window.is_focused {
                    self.window_state.focus_moved(Some(window.id));
                }
            }
            Event::WindowFocusChanged { id } => {
                self.window_state.focus_moved(id);
            }
            Event::WindowClosed { id } => {
                self.window_state.windows.remove(&id);
                if self.window_state.focused == Some(id) {
                    self.window_state.focus_moved(None);
                }
            }
            _ => {}
        }
    }
}

impl WindowWatch for Niri {
    fn watch_windows(mut self, emit: &mut dyn FnMut(&WindowState) -> bool) -> Result<(), Error> {
        let mut socket = Socket::connect()?;
        socket
            .send(Request::EventStream)?
            .map_err(Error::Protocol)?;

        let mut next_event = socket.read_events();

        loop {
            let event = next_event()?;
            self.apply_event(event);
            emit(&self.window_state);
        }
    }
}

#[cfg(test)]
mod tests {
    use futures::StreamExt;
    use niri_ipc::{Event, Window, WindowLayout};

    use crate::winwatch::{
        Error, WatcherAction, WindowState, WindowWatch,
        config::{MOCK_FOCUSED_APP_ID, MOCK_OPENED_APP_ID, RuleSet, WindowWatcherSettings},
        spawn,
    };

    use super::Niri;

    fn bare_window(id: u64, is_focused: bool) -> Window {
        Window {
            id,
            title: None,
            app_id: None,
            pid: None,
            workspace_id: None,
            is_focused,
            is_floating: false,
            is_urgent: false,
            layout: WindowLayout {
                pos_in_scrolling_layout: None,
                tile_size: (0.0, 0.0),
                window_size: (0, 0),
                tile_pos_in_workspace_view: None,
                window_offset_in_tile: (0.0, 0.0),
            },
            focus_timestamp: None,
        }
    }

    fn window(id: u64, app_id: &str, is_focused: bool) -> Window {
        Window {
            app_id: Some(app_id.to_string()),
            ..bare_window(id, is_focused)
        }
    }

    fn titled_window(id: u64, title: &str, is_focused: bool) -> Window {
        Window {
            title: Some(title.to_string()),
            ..bare_window(id, is_focused)
        }
    }

    #[test]
    fn test_windows_changed_replaces_the_whole_state() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowOpenedOrChanged {
            window: window(1, "gone.App", false),
        });
        niri.apply_event(Event::WindowsChanged {
            windows: vec![window(2, "kept.App", true)],
        });

        assert_eq!(niri.window_state.windows.len(), 1);
        assert!(niri.window_state.windows.contains_key(&2));
        assert_eq!(niri.window_state.focused, Some(2))
    }

    #[test]
    fn test_windows_changed_keeps_the_window_identity() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowsChanged {
            windows: vec![titled_window(7, "Talo Docs", false)],
        });

        let tracked = &niri.window_state.windows[&7];
        assert_eq!(tracked.id, 7);
        assert_eq!(tracked.title.as_deref(), Some("Talo Docs"));
        assert!(tracked.app_id.is_none())
    }

    #[test]
    fn test_opened_window_is_tracked_without_stealing_the_focus() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowOpenedOrChanged {
            window: window(1, "one.App", true),
        });
        niri.apply_event(Event::WindowOpenedOrChanged {
            window: window(2, "two.App", false),
        });

        assert_eq!(niri.window_state.windows.len(), 2);
        assert_eq!(niri.window_state.focused, Some(1))
    }

    #[test]
    fn test_opening_a_focused_window_moves_the_focus() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowOpenedOrChanged {
            window: window(1, "one.App", true),
        });
        niri.apply_event(Event::WindowOpenedOrChanged {
            window: window(2, "two.App", true),
        });

        assert_eq!(niri.window_state.focused, Some(2))
    }

    #[test]
    fn test_a_changed_window_replaces_its_stored_entry() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowOpenedOrChanged {
            window: titled_window(1, "before", false),
        });
        niri.apply_event(Event::WindowOpenedOrChanged {
            window: titled_window(1, "after", false),
        });

        assert_eq!(niri.window_state.windows.len(), 1);
        assert_eq!(
            niri.window_state.windows[&1].title.as_deref(),
            Some("after")
        )
    }

    #[test]
    fn test_focus_changed_sets_and_clears_the_focus() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowsChanged {
            windows: vec![window(1, "one.App", false), window(2, "two.App", false)],
        });
        assert_eq!(niri.window_state.focused, None);

        niri.apply_event(Event::WindowFocusChanged { id: Some(2) });
        assert_eq!(niri.window_state.focused, Some(2));

        niri.apply_event(Event::WindowFocusChanged { id: None });
        assert_eq!(niri.window_state.focused, None);

        assert_eq!(niri.window_state.windows.len(), 2)
    }

    #[test]
    fn test_closing_a_window_forgets_it_and_clears_its_focus() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowsChanged {
            windows: vec![window(1, "one.App", true), window(2, "two.App", false)],
        });

        niri.apply_event(Event::WindowClosed { id: 1 });

        assert!(!niri.window_state.windows.contains_key(&1));
        assert_eq!(niri.window_state.focused, None)
    }

    #[test]
    fn test_closing_a_background_window_keeps_the_focus() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowsChanged {
            windows: vec![window(1, "one.App", true), window(2, "two.App", false)],
        });

        niri.apply_event(Event::WindowClosed { id: 2 });

        assert!(!niri.window_state.windows.contains_key(&2));
        assert_eq!(niri.window_state.focused, Some(1))
    }

    #[test]
    fn test_unrelated_events_leave_the_state_alone() {
        let mut niri = Niri::default();
        niri.apply_event(Event::WindowsChanged {
            windows: vec![window(1, "one.App", true)],
        });

        niri.apply_event(Event::WindowUrgencyChanged {
            id: 1,
            urgent: true,
        });
        niri.apply_event(Event::WorkspacesChanged {
            workspaces: Vec::new(),
        });

        assert_eq!(niri.window_state.windows.len(), 1);
        assert_eq!(niri.window_state.focused, Some(1))
    }

    struct ScriptedNiri {
        events: Vec<Event>,
    }

    impl WindowWatch for ScriptedNiri {
        fn watch_windows(
            mut self,
            emit: &mut dyn FnMut(&WindowState) -> bool,
        ) -> Result<(), Error> {
            let mut niri = Niri::default();
            for event in self.events.drain(..) {
                niri.apply_event(event);
                if !emit(&niri.window_state) {
                    break;
                }
            }
            Ok(())
        }
    }

    /// Scripted session of Niri IPC events.
    ///
    /// The extact events are:
    /// 1.  Focused window opens with app id [`MOCK_FOCUSED_APP_ID`].
    ///     This should trigger the focus rule and emit [`Pause`].
    /// 2.  Focus leaves to "other.App", not found in the [`mock_settings`].
    ///     Since focus leaves from [`MOCK_FOCUSED_APP_ID`], this should emit Resume.
    /// 3.  Window with app id [`MOCK_OPENED_APP_ID`] opens in background.
    ///     Since the rule checks whether this app id is opened, this should emit Pause.
    /// 4.  The focus moves to "other.App" again.
    ///     No action emitted, since the opened rule still matches.
    /// 5.  The [`MOCK_OPENED_APP_ID`] window closes, emitting Resume.
    ///
    /// [`Pause`]: WatcherAction::Pause
    /// [`mock_settings`]: WindowWatcherSettings::mock_settings
    fn scripted_events() -> Vec<Event> {
        vec![
            Event::WindowsChanged {
                windows: vec![window(1, MOCK_FOCUSED_APP_ID, true)],
            },
            // the focus leaves the editor for an app no rule covers
            Event::WindowOpenedOrChanged {
                window: window(2, "other.App", true),
            },
            // a terminal opens in the background: its rule keeps the pause
            Event::WindowOpenedOrChanged {
                window: window(3, MOCK_OPENED_APP_ID, false),
            },
            // the focus moves again while the terminal is still open
            Event::WindowOpenedOrChanged {
                window: window(4, "other.App", true),
            },
            Event::WindowClosed { id: 3 },
        ]
    }

    async fn actions_for(rule_set: RuleSet, events: Vec<Event>) -> Vec<WatcherAction> {
        spawn(ScriptedNiri { events }, rule_set)
            .expect("the watcher thread should spawn")
            .collect::<Vec<_>>()
            .await
            .into_iter()
            .map(|result| result.expect("the scripted backend never fails"))
            .collect()
    }

    #[tokio::test]
    async fn test_stream_reports_the_actions_for_a_scripted_session() {
        let settings = WindowWatcherSettings::mock_settings();

        // Six states, four actions: the two events that leave the level alone
        // must not be reported.
        assert_eq!(
            actions_for(settings.rule_set, scripted_events()).await,
            vec![
                WatcherAction::Pause,
                WatcherAction::Resume,
                WatcherAction::Pause,
                WatcherAction::Resume,
            ]
        )
    }

    #[tokio::test]
    async fn test_stream_stays_silent_while_the_verdict_never_changes() {
        // no rules, so the verdict is `Resume` from the first state to the last,
        // which is where the app already is
        assert!(
            actions_for(RuleSet::default(), scripted_events())
                .await
                .is_empty()
        )
    }
}
