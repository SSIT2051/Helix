//! Discord Rich Presence: the IPC payloads, validation and framing.
//!
//! The launcher owns the Discord socket; this module has no network code. It
//! never reads a Discord password or token, only the public application id.

use std::fmt;

use serde::{Deserialize, Serialize};

pub const MAX_TEXT: usize = 128;
pub const MAX_BUTTON_LABEL: usize = 32;
pub const MAX_BUTTONS: usize = 2;
pub const OP_FRAME: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceConfig {
    pub enabled: bool,
    pub application_id: String,
    pub show_game: bool,
    pub show_elapsed: bool,
    pub show_buttons: bool,
    pub idle_details: String,
}

impl Default for PresenceConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            application_id: String::new(),
            show_game: true,
            show_elapsed: true,
            show_buttons: true,
            idle_details: "Browsing the library".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceButton {
    pub label: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceActivity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamps: Option<PresenceTimestamps>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<PresenceAssets>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub buttons: Vec<PresenceButton>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instance: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceTimestamps {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceAssets {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub large_image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub large_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub small_image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub small_text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresenceError {
    pub code: &'static str,
}

impl PresenceError {
    fn new(code: &'static str) -> Self {
        Self { code }
    }
}

impl fmt::Display for PresenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code)
    }
}

impl std::error::Error for PresenceError {}

pub type Result<T> = std::result::Result<T, PresenceError>;

pub fn valid_application_id(value: &str) -> bool {
    let value = value.trim();
    (17..=20).contains(&value.len()) && value.chars().all(|ch| ch.is_ascii_digit())
}

fn text(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > MAX_TEXT {
        return Err(PresenceError::new("discord_text_invalid"));
    }
    Ok(value.to_string())
}

fn button(button: PresenceButton) -> Result<PresenceButton> {
    let label = button.label.trim();
    if label.is_empty() || label.chars().count() > MAX_BUTTON_LABEL {
        return Err(PresenceError::new("discord_button_label_invalid"));
    }
    let url = button.url.trim();
    if !url.starts_with("https://") || url.len() > 512 {
        return Err(PresenceError::new("discord_button_url_invalid"));
    }
    Ok(PresenceButton {
        label: label.to_string(),
        url: url.to_string(),
    })
}

pub fn activity(
    config: &PresenceConfig,
    game: &str,
    started_at: i64,
    join_url: Option<&str>,
) -> Result<Option<PresenceActivity>> {
    if !config.enabled {
        return Ok(None);
    }
    if !valid_application_id(&config.application_id) {
        return Err(PresenceError::new("discord_application_id_invalid"));
    }
    let details = if config.show_game {
        text(game)?
    } else {
        text(&config.idle_details)?
    };
    let mut buttons = Vec::new();
    if config.show_buttons {
        if let Some(url) = join_url.filter(|url| url.starts_with("https://")) {
            buttons.push(button(PresenceButton {
                label: "Join".into(),
                url: url.to_string(),
            })?);
        }
    }
    Ok(Some(PresenceActivity {
        details: Some(details),
        state: None,
        timestamps: config.show_elapsed.then_some(PresenceTimestamps {
            start: Some(started_at),
            end: None,
        }),
        assets: Some(PresenceAssets {
            large_image: None,
            large_text: Some(game.to_string()),
            small_image: None,
            small_text: None,
        }),
        buttons,
        instance: Some(false),
    }))
}

pub fn set_activity_payload(
    pid: u32,
    activity: &PresenceActivity,
    nonce: &str,
) -> serde_json::Value {
    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": pid, "activity": activity },
        "nonce": nonce,
    })
}

pub fn clear_activity_payload(pid: u32, nonce: &str) -> serde_json::Value {
    serde_json::json!({
        "cmd": "SET_ACTIVITY",
        "args": { "pid": pid, "activity": null },
        "nonce": nonce,
    })
}

/// Discord's IPC frame: opcode (little-endian u32) plus payload length.
pub fn frame(payload: &serde_json::Value) -> Vec<u8> {
    let body = serde_json::to_vec(payload).unwrap_or_default();
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend_from_slice(&OP_FRAME.to_le_bytes());
    frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
    frame.extend_from_slice(&body);
    frame
}

pub fn parse_frame(bytes: &[u8]) -> Result<(u32, serde_json::Value)> {
    if bytes.len() < 8 {
        return Err(PresenceError::new("discord_frame_short"));
    }
    let opcode = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let length = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if bytes.len() != 8 + length {
        return Err(PresenceError::new("discord_frame_length"));
    }
    let payload = serde_json::from_slice(&bytes[8..])
        .map_err(|_| PresenceError::new("discord_frame_json"))?;
    Ok((opcode, payload))
}

/// The local Discord IPC socket. Discord exposes `discord-ipc-N` in the
/// runtime directory; Helix reads no token, only the public application id.
#[cfg(unix)]
pub mod ipc {
    use std::io::{self, Read, Write};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::{OP_FRAME, clear_activity_payload, parse_frame, set_activity_payload};

    pub const OP_HANDSHAKE: u32 = 0;
    pub const OP_PONG: u32 = 4;

    pub fn socket_paths() -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
            for index in 0..10 {
                paths.push(Path::new(&runtime).join(format!("discord-ipc-{index}")));
            }
        }
        if let Some(uid) = std::env::var_os("UID") {
            let uid = uid.to_string_lossy();
            for index in 0..10 {
                paths.push(PathBuf::from(format!(
                    "/run/user/{uid}/discord-ipc-{index}"
                )));
            }
        }
        for index in 0..10 {
            paths.push(PathBuf::from(format!("/tmp/discord-ipc-{index}")));
        }
        paths
    }

    pub struct Connection {
        stream: std::os::unix::net::UnixStream,
        nonce: u64,
    }

    impl Connection {
        pub fn open(application_id: &str) -> io::Result<Self> {
            for path in socket_paths() {
                if path.exists() {
                    if let Ok(connection) = Self::open_path(&path, application_id) {
                        return Ok(connection);
                    }
                }
            }
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Discord IPC socket not found",
            ))
        }

        pub fn open_path(path: &Path, application_id: &str) -> io::Result<Self> {
            let mut stream = std::os::unix::net::UnixStream::connect(path)?;
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            stream.set_write_timeout(Some(Duration::from_secs(2)))?;
            let handshake = serde_json::json!({ "v": 1, "client_id": application_id });
            write_frame(&mut stream, OP_HANDSHAKE, &handshake)?;
            read_until_ready(&mut stream)?;
            Ok(Self { stream, nonce: 0 })
        }

        pub fn set_activity(&mut self, activity: &super::PresenceActivity) -> io::Result<()> {
            self.nonce += 1;
            let payload =
                set_activity_payload(std::process::id(), activity, &self.nonce.to_string());
            write_frame(&mut self.stream, OP_FRAME, &payload)?;
            read_response(&mut self.stream)
        }

        pub fn clear_activity(&mut self) -> io::Result<()> {
            self.nonce += 1;
            let payload = clear_activity_payload(std::process::id(), &self.nonce.to_string());
            write_frame(&mut self.stream, OP_FRAME, &payload)?;
            read_response(&mut self.stream)
        }
    }

    pub(super) fn write_frame(
        stream: &mut std::os::unix::net::UnixStream,
        opcode: u32,
        payload: &serde_json::Value,
    ) -> io::Result<()> {
        let body = serde_json::to_vec(payload).map_err(io::Error::other)?;
        let mut bytes = Vec::with_capacity(8 + body.len());
        bytes.extend_from_slice(&opcode.to_le_bytes());
        bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&body);
        stream.write_all(&bytes)
    }

    pub(super) fn read_frame(
        stream: &mut std::os::unix::net::UnixStream,
    ) -> io::Result<(u32, serde_json::Value)> {
        let mut header = [0u8; 8];
        stream.read_exact(&mut header)?;
        let length = u32::from_le_bytes(header[4..8].try_into().unwrap()) as usize;
        if length > 1024 * 1024 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Discord frame too large",
            ));
        }
        let mut body = vec![0u8; length];
        stream.read_exact(&mut body)?;
        let mut bytes = header.to_vec();
        bytes.extend_from_slice(&body);
        parse_frame(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
    }

    fn read_until_ready(stream: &mut std::os::unix::net::UnixStream) -> io::Result<()> {
        loop {
            let (opcode, payload) = read_frame(stream)?;
            match opcode {
                OP_FRAME => return Ok(()),
                OP_PONG => continue,
                3 => {
                    // Discord's PING: answer with a PONG so the handshake
                    // can finish.
                    write_frame(stream, OP_PONG, &payload)?;
                }
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Discord handshake failed",
                    ));
                }
            }
        }
    }

    fn read_response(stream: &mut std::os::unix::net::UnixStream) -> io::Result<()> {
        loop {
            let (opcode, payload) = read_frame(stream)?;
            if opcode == 3 {
                write_frame(stream, OP_PONG, &payload)?;
                continue;
            }
            if opcode == OP_FRAME {
                if payload.get("evt").and_then(serde_json::Value::as_str) == Some("ERROR") {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        payload
                            .get("data")
                            .and_then(|data| data.get("message"))
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("Discord rejected the activity"),
                    ));
                }
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enabled() -> PresenceConfig {
        PresenceConfig {
            enabled: true,
            application_id: "123456789012345678".into(),
            ..PresenceConfig::default()
        }
    }

    #[test]
    fn disabled_presence_returns_nothing() {
        assert_eq!(
            activity(&PresenceConfig::default(), "Hades", 10, None).unwrap(),
            None
        );
    }

    #[test]
    fn activity_has_details_elapsed_and_a_join_button() {
        let activity = activity(
            &enabled(),
            "Hades",
            1_700_000_000,
            Some("https://helix.example/join/abc"),
        )
        .unwrap()
        .unwrap();
        assert_eq!(activity.details.as_deref(), Some("Hades"));
        assert_eq!(activity.timestamps.unwrap().start, Some(1_700_000_000));
        assert_eq!(activity.buttons.len(), 1);
        assert_eq!(activity.buttons[0].label, "Join");
    }

    #[test]
    fn elapsed_and_buttons_can_be_hidden() {
        let config = PresenceConfig {
            show_elapsed: false,
            show_buttons: false,
            ..enabled()
        };
        let activity = activity(&config, "Hades", 1_700_000_000, Some("https://x.test"))
            .unwrap()
            .unwrap();
        assert!(activity.timestamps.is_none());
        assert!(activity.buttons.is_empty());
    }

    #[test]
    fn rejects_bad_application_ids_and_long_text() {
        let config = PresenceConfig {
            application_id: "abc".into(),
            ..enabled()
        };
        assert_eq!(
            activity(&config, "Hades", 0, None).unwrap_err().code,
            "discord_application_id_invalid"
        );

        let long = "x".repeat(MAX_TEXT + 1);
        assert_eq!(
            activity(&enabled(), &long, 0, None).unwrap_err().code,
            "discord_text_invalid"
        );
    }

    #[test]
    fn rejects_insecure_join_urls() {
        let activity = activity(&enabled(), "Hades", 0, Some("http://x.test")).unwrap();
        assert!(activity.unwrap().buttons.is_empty());
    }

    #[test]
    fn payload_has_the_ipc_shape() {
        let activity = activity(&enabled(), "Hades", 10, None).unwrap().unwrap();
        let payload = set_activity_payload(42, &activity, "nonce-1");
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        assert_eq!(payload["args"]["pid"], 42);
        assert_eq!(payload["args"]["activity"]["details"], "Hades");
        assert_eq!(payload["nonce"], "nonce-1");
    }

    #[test]
    fn frames_roundtrip() {
        let payload = clear_activity_payload(7, "n");
        let bytes = frame(&payload);
        let (opcode, parsed) = parse_frame(&bytes).unwrap();
        assert_eq!(opcode, OP_FRAME);
        assert_eq!(parsed, payload);
        assert_eq!(
            parse_frame(&bytes[..7]).unwrap_err().code,
            "discord_frame_short"
        );
        assert_eq!(
            parse_frame(&bytes[..bytes.len() - 1]).unwrap_err().code,
            "discord_frame_length"
        );
    }

    #[cfg(unix)]
    #[test]
    fn ipc_handshake_and_activity_roundtrip() {
        use std::os::unix::net::UnixListener;

        let path = std::env::temp_dir().join(format!(
            "helix-discord-{}-{}.sock",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (opcode, payload) = ipc::read_frame(&mut stream).unwrap();
            assert_eq!(opcode, ipc::OP_HANDSHAKE);
            assert_eq!(payload["client_id"], "123456789012345678");
            ipc::write_frame(
                &mut stream,
                OP_FRAME,
                &serde_json::json!({ "cmd": "DISPATCH", "evt": "READY", "data": {} }),
            )
            .unwrap();
            let (opcode, payload) = ipc::read_frame(&mut stream).unwrap();
            assert_eq!(opcode, OP_FRAME);
            assert_eq!(payload["cmd"], "SET_ACTIVITY");
            assert_eq!(payload["args"]["activity"]["details"], "Hades");
            ipc::write_frame(
                &mut stream,
                OP_FRAME,
                &serde_json::json!({ "cmd": "SET_ACTIVITY", "data": {} }),
            )
            .unwrap();
        });

        let mut connection = ipc::Connection::open_path(&path, "123456789012345678").unwrap();
        let activity = activity(&enabled(), "Hades", 10, None).unwrap().unwrap();
        connection.set_activity(&activity).unwrap();
        server.join().unwrap();
        let _ = std::fs::remove_file(path);
    }
}
