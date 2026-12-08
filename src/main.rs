use clap::{Parser, Subcommand};

use gpui_kit::{
    App, AppContext, BorrowAppContext, Context, Entity, Global, application, assets::Assets, hsla,
    px,
};
use serde::{Deserialize, Serialize};
use tracing_subscriber::EnvFilter;

use crate::{
    breaks::{BreakService, BreakType},
    config::{ConfigService, load_config_or_default},
    ipc::{IpcRole, IpcService, claim_or_forward, default_socket_path},
    settings::SettingsGlobal,
    tray::TrayService,
    winwatch::service::WinwatchService,
};

mod breaks;
mod components;
mod config;
mod ipc;
mod settings;
mod tray;
mod winwatch;

#[derive(Copy, Clone, Parser, Debug)]
#[command(version, about)]
struct Args {
    /// Maximum level of log messages
    #[arg(long)]
    level: Option<tracing::Level>,

    #[command(subcommand)]
    command: Option<CliCommand>,
}

impl Args {
    fn run_on_startup(&self) -> bool {
        Self::command_none_or_resume(self.command)
    }

    fn command_none_or_resume(command: Option<CliCommand>) -> bool {
        command.is_none_or(|command| {
            matches!(
                command,
                CliCommand::BreakServiceCommand(BreakServiceCommand::Resume)
            )
        })
    }
}

#[derive(Copy, Clone, Subcommand, Debug, Serialize, Deserialize)]
pub enum CliCommand {
    /// Quit the primary instance
    Quit,
    /// Open the settings screen, or focus if already opened
    Settings,
    /// Reload the config
    ReloadConfig,
    #[command(flatten)]
    BreakServiceCommand(BreakServiceCommand),
}

#[derive(Copy, Clone, Subcommand, Debug, Serialize, Deserialize)]
pub enum BreakServiceCommand {
    /// Pause the break system
    Pause,
    /// Resume the break system
    Resume,
    /// Run a break manually
    RunBreak {
        /// Which break type to run
        #[arg(value_enum, default_value_t = BreakType::Short)]
        break_type: BreakType,
    },
}

struct TaloInner {
    break_service: Entity<BreakService>,
    _ipc_service: Entity<IpcService>,
    _tray_service: Entity<TrayService>,
    config_service: Entity<ConfigService>,
    _winwatch_service: Entity<WinwatchService>,
}

impl TaloInner {
    fn handle_command(&mut self, command: CliCommand, cx: &mut Context<Self>) {
        match command {
            CliCommand::Quit => cx.quit(),
            CliCommand::BreakServiceCommand(break_service_command) => self
                .break_service
                .read(cx)
                .handle_command(break_service_command),
            CliCommand::Settings => {
                cx.update_global::<SettingsGlobal, _>(|settings_global, cx| {
                    settings_global.open_or_focus(cx, self.config_service.downgrade())
                });
            }
            CliCommand::ReloadConfig => {
                _ = self
                    .config_service
                    .update(cx, |config_service, cx| config_service.reload(cx));
            }
        }
    }
}

struct Talo {
    _inner: Entity<TaloInner>,
}

impl Global for Talo {}

fn main() {
    let args = Args::parse();

    let level: tracing::Level = args.level.unwrap_or(tracing::Level::DEBUG);
    let env_filter = format!("error,{}={}", env!("CARGO_CRATE_NAME"), level);
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::new(env_filter))
        .init();

    let run_on_startup = args.run_on_startup();

    let Ok(IpcRole::Primary(listener)) =
        claim_or_forward(default_socket_path().unwrap(), args.command)
    else {
        return;
    };

    let config = load_config_or_default();

    application()
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            gpui_component::Theme::change(gpui_component::ThemeMode::Dark, None, cx);
            gpui_component::Theme::update(cx, |theme| {
                theme.radius = px(6.);
                theme.radius_lg = px(10.);
                theme.border = hsla(0., 0., 0.25, 1.);
                theme.background = hsla(0.5, 0.05, 0.1, 1.);
                theme.focus_ring = false;
            });

            let settings_global = SettingsGlobal::new();
            cx.set_global(settings_global);

            let break_service = BreakService::start(run_on_startup, config.breaks, cx);
            let ipc_service = IpcService::start_with_listener(listener, cx);
            let tray_service = TrayService::start(run_on_startup, cx);
            let config_service = cx.new(|_| ConfigService);
            let winwatch_service = WinwatchService::start(config.winwatch.clone(), cx)
                .inspect_err(|err| tracing::error!("Error setting up winwatch service: {err}"))
                .unwrap_or(WinwatchService::start_disabled(config.winwatch, cx));

            break_service.update(cx, |_, cx| {
                cx.subscribe(
                    &config_service,
                    |break_service, _, config_event, _| match config_event {
                        config::ConfigEvent::Changed(new_config) => {
                            let break_config = new_config.breaks;
                            break_service.change_config(break_config);
                        }
                    },
                )
                .detach();
            });

            break_service.update(cx, |_, cx| {
                cx.subscribe(&winwatch_service, |break_service, _, winwatch_action, _| {
                    // tracing::debug!("Got winwatch action: {winwatch_action:?}")
                    break_service.winwatch_action(*winwatch_action);
                })
                .detach();
            });

            tray_service.update(cx, |_, cx| {
                cx.subscribe(&break_service, |tray_service, _, tray_messages, _| {
                    tray_service.handle_messages(tray_messages.clone());
                })
                .detach();
            });

            let break_service_weak = break_service.downgrade();
            cx.on_window_closed(move |cx, window_id| {
                _ = break_service_weak.update(cx, |break_service, _| {
                    break_service.on_window_closed(window_id);
                });
            })
            .detach();

            winwatch_service.update(cx, |_, cx| {
                cx.subscribe(&config_service, |winwatch_service, _, config_event, cx| {
                    match config_event {
                        config::ConfigEvent::Changed(new_config) => {
                            if let Err(err) =
                                winwatch_service.restart(new_config.as_ref().winwatch.clone(), cx)
                            {
                                tracing::debug!("Error restarting winwatch service: {err}");
                            }
                        }
                    };
                })
                .detach();
            });

            let talo = cx.new(|cx| {
                cx.subscribe(&ipc_service, |talo: &mut TaloInner, _, command, cx| {
                    talo.handle_command(*command, cx)
                })
                .detach();

                cx.subscribe(&tray_service, |talo: &mut TaloInner, _, command, cx| {
                    talo.handle_command(*command, cx)
                })
                .detach();

                let mut inner = TaloInner {
                    break_service,
                    _ipc_service: ipc_service,
                    _tray_service: tray_service,
                    config_service,
                    _winwatch_service: winwatch_service,
                };

                if let Some(initial_command) = args.command {
                    inner.handle_command(initial_command, cx);
                }

                inner
            });

            cx.set_global(Talo { _inner: talo });
        });
}
