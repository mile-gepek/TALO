use std::io;

use futures::StreamExt;
use gpui_kit::{App, AppContext, Context, Entity, EventEmitter, Task};

use crate::winwatch::{
    WatcherAction, WindowWatcherStream, config::WindowWatcherSettings, start_from_system,
};

pub struct WinwatchService {
    config: WindowWatcherSettings,
    _task: Option<Task<()>>,
}

impl EventEmitter<WatcherAction> for WinwatchService {}

impl WinwatchService {
    pub fn start(config: WindowWatcherSettings, cx: &mut App) -> io::Result<Entity<Self>> {
        let enabled = config.enabled;
        let rule_set = config.rule_set.clone();

        let service = cx.new(move |_| Self {
            config: config,
            _task: None,
        });

        if enabled {
            let stream = start_from_system(rule_set)?;
            service.update(cx, |service, cx| {
                let task = Self::start_task(stream, cx);
                service._task = Some(task);
            });
        }
        Ok(service)
    }

    pub fn restart(
        &mut self,
        config: WindowWatcherSettings,
        cx: &mut Context<Self>,
    ) -> io::Result<()> {
        if config.enabled {
            let stream = start_from_system(config.rule_set.clone())?;
            self._task = Some(Self::start_task(stream, cx));
        }

        self.config = config;
        Ok(())
    }

    fn start_task(mut stream: WindowWatcherStream, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |winwatch_weak, cx| {
            while let Some(action) = stream.next().await {
                match action {
                    Ok(action) => _ = winwatch_weak.update(cx, |_, cx| cx.emit(action)),
                    Err(err) => {
                        tracing::error!("Window watcher error: {err}");
                        break;
                    }
                };
            }
        })
    }

    pub fn start_disabled(config: WindowWatcherSettings, cx: &mut App) -> Entity<WinwatchService> {
        cx.new(|_| Self {
            config,
            _task: None,
        })
    }
}
