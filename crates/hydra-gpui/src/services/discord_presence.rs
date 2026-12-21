//! Discord Rich Presence: one long-lived IPC connection that follows the
//! running game. Disabled by default; the user supplies their own public
//! Discord application id.

use std::sync::{Mutex, OnceLock, mpsc};

use gpui::App;
use hydra_core::discord_presence::{self as model, PresenceActivity, PresenceConfig};
use serde_json::Map;

use crate::app;
use crate::services::prefs;

const KEY: &str = "helixDiscordPresence";

#[derive(Default)]
struct State {
    game: Option<String>,
    title: Option<String>,
    started_at: i64,
}

static STATE: Mutex<State> = Mutex::new(State {
    game: None,
    title: None,
    started_at: 0,
});

enum Command {
    Set {
        application_id: String,
        activity: PresenceActivity,
    },
    Clear,
}

static TX: OnceLock<Mutex<Option<mpsc::Sender<Command>>>> = OnceLock::new();

pub fn load() -> PresenceConfig {
    app::preferences()
        .get(KEY)
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

pub fn save(config: &PresenceConfig, cx: &mut App) {
    let mut patch = Map::new();
    if let Ok(value) = serde_json::to_value(config) {
        patch.insert(KEY.to_string(), value);
        prefs::update(patch, cx);
    }
    refresh(cx);
}

/// Starts the IPC thread once. It owns the connection so Discord keeps the
/// activity while Helix runs.
fn sender() -> mpsc::Sender<Command> {
    let slot = TX.get_or_init(|| Mutex::new(None));
    let mut guard = slot.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(sender) = guard.as_ref() {
        return sender.clone();
    }
    let (sender, receiver) = mpsc::channel::<Command>();
    let clone = sender.clone();
    *guard = Some(sender);
    std::thread::Builder::new()
        .name("helix-discord-presence".into())
        .spawn(move || {
            #[cfg(unix)]
            let mut connection: Option<hydra_core::discord_presence::ipc::Connection> = None;
            while let Ok(command) = receiver.recv() {
                match command {
                    Command::Set {
                        application_id,
                        activity,
                    } => {
                        #[cfg(unix)]
                        {
                            if connection.is_none() {
                                connection = hydra_core::discord_presence::ipc::Connection::open(
                                    &application_id,
                                )
                                .map_err(|error| {
                                    log::debug!("Discord IPC unavailable: {error}");
                                    error
                                })
                                .ok();
                            }
                            let Some(active) = connection.as_mut() else {
                                continue;
                            };
                            if let Err(error) = active.set_activity(&activity) {
                                log::debug!("Discord presence update failed: {error}");
                                connection = None;
                            }
                        }
                        #[cfg(not(unix))]
                        let _ = (application_id, activity);
                    }
                    Command::Clear =>
                    {
                        #[cfg(unix)]
                        if let Some(active) = connection.as_mut() {
                            if let Err(error) = active.clear_activity() {
                                log::debug!("Discord presence clear failed: {error}");
                                connection = None;
                            }
                        }
                    }
                }
            }
        })
        .map(|_| clone)
        .unwrap_or_else(|error| {
            log::warn!("could not start Discord presence: {error}");
            let (sender, _) = mpsc::channel();
            sender
        })
}

/// Called when the process watcher's running set changes.
pub fn on_running_games(games: &[(String, String)], cx: &App) {
    let config = load();
    let current = games.last().map(|(id, title)| (id.clone(), title.clone()));
    let (game, started_at) = {
        let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        match &current {
            Some((id, title)) if state.game.as_deref() == Some(id) => {
                state.title = Some(title.clone());
                (Some(id.clone()), state.started_at.max(now()))
            }
            Some((id, title)) => {
                state.game = Some(id.clone());
                state.title = Some(title.clone());
                state.started_at = now();
                (Some(id.clone()), state.started_at)
            }
            None => {
                state.game = None;
                state.title = None;
                state.started_at = 0;
                (None, 0)
            }
        }
    };
    if !config.enabled {
        if game.is_some() {
            let _ = sender().send(Command::Clear);
        }
        return;
    }
    let Some((_, title)) = current else {
        let _ = sender().send(Command::Clear);
        return;
    };
    match model::activity(&config, &title, started_at, None) {
        Ok(Some(activity)) => {
            let _ = sender().send(Command::Set {
                application_id: config.application_id,
                activity,
            });
        }
        Ok(None) => {}
        Err(error) => log::warn!("Discord presence payload: {error}"),
    }
    let _ = cx;
}

/// Re-applies the saved configuration to the current game.
pub fn refresh(cx: &App) {
    let current = {
        let state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        state.game.clone().zip(state.title.clone())
    };
    on_running_games(&current.into_iter().collect::<Vec<_>>(), cx);
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_config_key_is_namespaced() {
        assert_eq!(KEY, "helixDiscordPresence");
    }

    #[test]
    fn disabled_is_the_default() {
        assert!(!PresenceConfig::default().enabled);
    }
}
