use anyhow::{anyhow, Result};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

const DEFAULT_DISCORD_APP_ID: &str = "1312456789012345678";

pub fn candidate_discord_ipc_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let mut dirs = Vec::new();
    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
        let base = PathBuf::from(xdg);
        dirs.push(base.clone());
        dirs.push(base.join("app/com.discordapp.Discord"));
        dirs.push(base.join("app/dev.vencord.Vesktop"));
        dirs.push(base.join("snap.discord"));
    }
    if let Ok(tmp) = std::env::var("TMPDIR") {
        dirs.push(PathBuf::from(tmp));
    }
    dirs.push(PathBuf::from("/tmp"));

    for d in dirs {
        for idx in 0..10 {
            paths.push(d.join(format!("discord-ipc-{idx}")));
        }
    }
    paths
}

enum DiscordCmd {
    SetEnabled(bool),
    UpdateListening {
        title: String,
        artist: String,
        artwork_url: Option<String>,
        duration_ms: u64,
        position_ms: u64,
        is_playing: bool,
    },
    Clear,
}

pub struct DiscordRpcClient {
    tx: std::sync::mpsc::Sender<DiscordCmd>,
}

impl Default for DiscordRpcClient {
    fn default() -> Self {
        Self::new(DEFAULT_DISCORD_APP_ID)
    }
}

impl DiscordRpcClient {
    pub fn new(app_id: &str) -> Self {
        let app_id = if app_id.trim().is_empty() {
            DEFAULT_DISCORD_APP_ID.to_string()
        } else {
            app_id.trim().to_string()
        };
        let (tx, rx) = std::sync::mpsc::channel::<DiscordCmd>();
        std::thread::Builder::new()
            .name("betterytm-discord-rpc".into())
            .spawn(move || {
                let mut inner = DiscordIpcWorker::new(app_id);
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        DiscordCmd::SetEnabled(on) => inner.set_enabled(on),
                        DiscordCmd::UpdateListening {
                            title,
                            artist,
                            artwork_url,
                            duration_ms,
                            position_ms,
                            is_playing,
                        } => inner.update_listening(
                            &title,
                            &artist,
                            artwork_url.as_deref(),
                            duration_ms,
                            position_ms,
                            is_playing,
                        ),
                        DiscordCmd::Clear => inner.clear_activity(),
                    }
                }
            })
            .ok();
        Self { tx }
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        let _ = self.tx.send(DiscordCmd::SetEnabled(enabled));
    }

    pub fn update_listening(
        &mut self,
        title: &str,
        artist: &str,
        artwork_url: Option<&str>,
        duration_ms: u64,
        position_ms: u64,
        is_playing: bool,
    ) {
        let _ = self.tx.send(DiscordCmd::UpdateListening {
            title: title.to_string(),
            artist: artist.to_string(),
            artwork_url: artwork_url.map(|s| s.to_string()),
            duration_ms,
            position_ms,
            is_playing,
        });
    }

    pub fn clear_activity(&mut self) {
        let _ = self.tx.send(DiscordCmd::Clear);
    }
}

struct DiscordIpcWorker {
    stream: Option<UnixStream>,
    app_id: String,
    enabled: bool,
}

impl DiscordIpcWorker {
    fn new(app_id: String) -> Self {
        Self {
            stream: None,
            app_id,
            enabled: true,
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.clear_activity();
            self.stream = None;
        }
    }

    fn update_listening(
        &mut self,
        title: &str,
        artist: &str,
        artwork_url: Option<&str>,
        duration_ms: u64,
        position_ms: u64,
        is_playing: bool,
    ) {
        if !self.enabled {
            return;
        }
        if !is_playing {
            self.clear_activity();
            return;
        }
        if self.stream.is_none() && self.connect().is_err() {
            return;
        }
        let now_ms = chrono::Utc::now().timestamp_millis();
        let mut activity = serde_json::json!({
            "type": 2,
            "details": title,
            "state": artist,
            "assets": {
                "large_image": artwork_url.unwrap_or("betterytm_logo"),
                "large_text": "BetterYTM"
            }
        });
        if duration_ms > 0 {
            let start = now_ms - position_ms as i64;
            let end = start + duration_ms as i64;
            activity["timestamps"] = serde_json::json!({
                "start": start,
                "end": end
            });
        }
        let frame = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": std::process::id(),
                "activity": activity
            },
            "nonce": uuid::Uuid::new_v4().to_string()
        });
        if self.send_frame(1, &frame).is_err() {
            self.stream = None;
        }
    }

    fn clear_activity(&mut self) {
        if self.stream.is_none() {
            return;
        }
        let frame = serde_json::json!({
            "cmd": "SET_ACTIVITY",
            "args": { "pid": std::process::id() },
            "nonce": uuid::Uuid::new_v4().to_string()
        });
        if self.send_frame(1, &frame).is_err() {
            self.stream = None;
        }
    }

    fn connect(&mut self) -> Result<()> {
        for p in candidate_discord_ipc_paths() {
            if p.exists() {
                if let Ok(s) = UnixStream::connect(&p) {
                    let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(400)));
                    let _ = s.set_write_timeout(Some(std::time::Duration::from_millis(400)));
                    self.stream = Some(s);
                    let handshake = serde_json::json!({
                        "v": 1,
                        "client_id": self.app_id
                    });
                    if self.send_frame(0, &handshake).is_ok() {
                        return Ok(());
                    }
                    self.stream = None;
                }
            }
        }
        Err(anyhow!("no Discord IPC socket found"))
    }

    fn send_frame(&mut self, opcode: u32, payload: &serde_json::Value) -> Result<()> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| anyhow!("disconnected"))?;
        let data = serde_json::to_vec(payload)?;
        let mut header = [0u8; 8];
        header[..4].copy_from_slice(&opcode.to_le_bytes());
        header[4..].copy_from_slice(&(data.len() as u32).to_le_bytes());
        stream.write_all(&header)?;
        stream.write_all(&data)?;
        let mut ack_hdr = [0u8; 8];
        if stream.read_exact(&mut ack_hdr).is_ok() {
            let len = u32::from_le_bytes([ack_hdr[4], ack_hdr[5], ack_hdr[6], ack_hdr[7]]) as usize;
            if len > 0 && len < 65_536 {
                let mut sink = vec![0u8; len];
                let _ = stream.read_exact(&mut sink);
            } else if len >= 65_536 {
                return Err(anyhow!("oversized Discord IPC ACK"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_native_and_flatpak_ipc_candidates() {
        let paths = candidate_discord_ipc_paths();
        assert!(paths.iter().any(|p| p.ends_with("discord-ipc-0")));
    }
}
