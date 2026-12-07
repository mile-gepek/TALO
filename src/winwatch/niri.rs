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
