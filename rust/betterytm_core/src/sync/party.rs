use anyhow::{anyhow, Result};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyTrackWire {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub duration_ms: Option<i64>,
    #[serde(default)]
    pub from_autoplay: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyMemberWire {
    pub member_id: String,
    pub user_id: String,
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    pub is_host: bool,
    pub connected: bool,
    pub joined_at_ms: i64,
    pub last_seen_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyPlaybackWire {
    pub seq: i64,
    #[serde(default)]
    pub track: Option<PartyTrackWire>,
    pub queue_seq: i64,
    pub queue_index: usize,
    pub queue_length: usize,
    pub is_playing: bool,
    pub position_ms: i64,
    pub anchor_ms: i64,
    pub effective_position_ms: i64,
    #[serde(default)]
    pub updated_by: Option<String>,
    #[serde(default)]
    pub started_by: Option<String>,
    #[serde(default)]
    pub started_by_name: Option<String>,
    pub autoplay_enabled: bool,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartyQueueWire {
    pub seq: i64,
    pub index: usize,
    pub items: Vec<PartyTrackWire>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartySnapshot {
    pub code: String,
    pub created_at_ms: i64,
    pub max_members: usize,
    pub host_only_control: bool,
    pub members: Vec<PartyMemberWire>,
    pub playback: PartyPlaybackWire,
    pub queue: PartyQueueWire,
    pub server_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartySessionInfo {
    pub server_url: String,
    pub code: String,
    pub token: String,
    pub member_id: String,
    pub clock_offset_ms: i64,
    pub party: PartySnapshot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum PartyEvent {
    Connected(Box<PartySessionInfo>),
    PlaybackUpdated {
        playback: PartyPlaybackWire,
        target_playhead_ms: u64,
    },
    QueueUpdated(PartyQueueWire),
    MembersUpdated {
        members: Vec<PartyMemberWire>,
        max_members: usize,
        host_only_control: bool,
    },
    Activity {
        action: String,
        by: String,
        detail: String,
    },
    Closed(String),
}

pub fn normalize_party_code(code: &str) -> String {
    code.trim()
        .to_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c {
            'I' | 'L' => '1',
            'O' => '0',
            other => other,
        })
        .collect()
}

pub fn compute_clock_offset_ms(t0_ms: i64, server_ms: i64, t1_ms: i64) -> i64 {
    let rtt = (t1_ms - t0_ms).max(0);
    let est_local_at_server = t0_ms + rtt / 2;
    server_ms - est_local_at_server
}

pub fn compute_target_playhead_ms(
    playback: &PartyPlaybackWire,
    device_now_ms: i64,
    clock_offset_ms: i64,
) -> u64 {
    if !playback.is_playing {
        return playback.position_ms.max(0) as u64;
    }
    let server_now = device_now_ms + clock_offset_ms;
    let delta = (server_now - playback.anchor_ms).max(0);
    (playback.position_ms + delta).max(0) as u64
}

pub struct PartyClient {
    http: reqwest::Client,
    session: Arc<Mutex<Option<PartySessionInfo>>>,
    outgoing: Arc<Mutex<Option<mpsc::UnboundedSender<Value>>>>,
    ws_cancel: Arc<Mutex<Option<CancellationToken>>>,
}

impl PartyClient {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            session: Arc::new(Mutex::new(None)),
            outgoing: Arc::new(Mutex::new(None)),
            ws_cancel: Arc::new(Mutex::new(None)),
        }
    }

    pub fn current_session(&self) -> Option<PartySessionInfo> {
        self.session.lock().expect("party session mutex").clone()
    }

    pub async fn create_party(
        &self,
        server_url: &str,
        user_id: &str,
        device_id: &str,
        display_name: &str,
        max_members: usize,
        event_tx: mpsc::UnboundedSender<PartyEvent>,
    ) -> Result<PartySessionInfo> {
        let base = server_url.trim().trim_end_matches('/');
        let body = serde_json::json!({
            "userId": user_id,
            "deviceId": device_id,
            "displayName": display_name,
            "maxMembers": max_members.clamp(2, 10),
            "autoplayEnabled": true
        });
        let resp: Value = self
            .http
            .post(format!("{base}/api/parties"))
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        self.establish_ws(base, resp, event_tx).await
    }

    pub async fn join_party(
        &self,
        server_url: &str,
        code: &str,
        user_id: &str,
        device_id: &str,
        display_name: &str,
        event_tx: mpsc::UnboundedSender<PartyEvent>,
    ) -> Result<PartySessionInfo> {
        let base = server_url.trim().trim_end_matches('/');
        let norm_code = normalize_party_code(code);
        let body = serde_json::json!({
            "userId": user_id,
            "deviceId": device_id,
            "displayName": display_name
        });
        let resp: Value = self
            .http
            .post(format!("{base}/api/parties/{norm_code}/join"))
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        self.establish_ws(base, resp, event_tx).await
    }

    pub fn send_control(&self, payload: Value) -> Result<()> {
        let guard = self.outgoing.lock().expect("party outgoing mutex");
        let tx = guard
            .as_ref()
            .ok_or_else(|| anyhow!("not connected to a party"))?;
        tx.send(payload)
            .map_err(|_| anyhow!("party socket closed"))?;
        Ok(())
    }

    pub async fn leave_party(&self) -> Result<()> {
        if let Some(cancel) = self.ws_cancel.lock().expect("ws cancel").take() {
            cancel.cancel();
        }
        let info = self.session.lock().expect("party session").take();
        *self.outgoing.lock().expect("party outgoing") = None;
        if let Some(s) = info {
            let _ = self
                .http
                .post(format!("{}/api/parties/{}/leave", s.server_url, s.code))
                .bearer_auth(&s.token)
                .send()
                .await;
        }
        Ok(())
    }

    async fn establish_ws(
        &self,
        base_http: &str,
        join_resp: Value,
        event_tx: mpsc::UnboundedSender<PartyEvent>,
    ) -> Result<PartySessionInfo> {
        if let Some(prev) = self.ws_cancel.lock().expect("ws cancel").take() {
            prev.cancel();
        }
        let code = join_resp
            .get("code")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("missing party code"))?
            .to_string();
        let token = join_resp
            .get("token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("missing party token"))?
            .to_string();
        let you: PartyMemberWire = serde_json::from_value(
            join_resp
                .get("you")
                .cloned()
                .ok_or_else(|| anyhow!("missing you field"))?,
        )?;
        let party: PartySnapshot = serde_json::from_value(
            join_resp
                .get("party")
                .cloned()
                .ok_or_else(|| anyhow!("missing party field"))?,
        )?;

        let ws_base = if let Some(rest) = base_http.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = base_http.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            format!("wss://{base_http}")
        };
        let ws_url = format!("{ws_base}/ws/parties/{code}");
        let mut req = ws_url.into_client_request()?;
        req.headers_mut().insert(
            "Authorization",
            HeaderValue::from_str(&format!("Bearer {token}"))?,
        );
        req.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_str(&format!("bitchord.v1, bitchord.token.{token}"))?,
        );

        let (ws_stream, _) = tokio_tungstenite::connect_async(req).await?;
        let (mut write, mut read) = ws_stream.split();

        let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
        *self.outgoing.lock().expect("party outgoing") = Some(tx.clone());

        let initial_offset = party.server_ms - chrono::Utc::now().timestamp_millis();
        let info = PartySessionInfo {
            server_url: base_http.to_string(),
            code,
            token,
            member_id: you.member_id,
            clock_offset_ms: initial_offset,
            party,
        };
        *self.session.lock().expect("party session") = Some(info.clone());
        let _ = event_tx.send(PartyEvent::Connected(Box::new(info.clone())));

        let session_ref = Arc::clone(&self.session);
        let outgoing_ref = Arc::clone(&self.outgoing);
        let ping_tx = tx.clone();
        let ws_cancel = CancellationToken::new();
        *self.ws_cancel.lock().expect("ws cancel") = Some(ws_cancel.clone());

        tokio::spawn(async move {
            let mut ping_interval = tokio::time::interval(std::time::Duration::from_secs(5));
            let closed_reason: Option<String>;
            loop {
                tokio::select! {
                    _ = ws_cancel.cancelled() => {
                        closed_reason = Some("left party".into());
                        break;
                    }
                    _ = ping_interval.tick() => {
                        let now = chrono::Utc::now().timestamp_millis();
                        let _ = ping_tx.send(serde_json::json!({ "type": "ping", "clientMs": now }));
                    }
                    Some(msg) = rx.recv() => {
                        if write.send(Message::Text(msg.to_string().into())).await.is_err() {
                            closed_reason = Some("send error".into());
                            break;
                        }
                    }
                    incoming = read.next() => {
                        match incoming {
                            Some(Ok(Message::Text(txt))) => {
                                handle_server_frame(&txt, &session_ref, &event_tx);
                            }
                            Some(Ok(Message::Close(_))) | None | Some(Err(_)) => {
                                closed_reason = Some("disconnected".into());
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }
            *session_ref.lock().expect("party session") = None;
            *outgoing_ref.lock().expect("party outgoing") = None;
            if let Some(reason) = closed_reason {
                let _ = event_tx.send(PartyEvent::Closed(reason));
            }
        });

        Ok(info)
    }
}

fn handle_server_frame(
    txt: &str,
    session_ref: &Arc<Mutex<Option<PartySessionInfo>>>,
    event_tx: &mpsc::UnboundedSender<PartyEvent>,
) {
    let Ok(val) = serde_json::from_str::<Value>(txt) else {
        return;
    };
    let kind = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match kind {
        "pong" => {
            if let (Some(c), Some(s)) = (
                val.get("clientMs").and_then(|v| v.as_i64()),
                val.get("serverMs").and_then(|v| v.as_i64()),
            ) {
                let now = chrono::Utc::now().timestamp_millis();
                let offset = compute_clock_offset_ms(c, s, now);
                if let Some(sess) = session_ref.lock().expect("party session").as_mut() {
                    sess.clock_offset_ms = offset;
                }
            }
        }
        "state" => {
            if let Some(pb) = val
                .get("playback")
                .and_then(|v| serde_json::from_value::<PartyPlaybackWire>(v.clone()).ok())
            {
                let offset = session_ref
                    .lock()
                    .expect("party session")
                    .as_ref()
                    .map(|s| s.clock_offset_ms)
                    .unwrap_or(0);
                let now = chrono::Utc::now().timestamp_millis();
                let target_playhead_ms = compute_target_playhead_ms(&pb, now, offset);
                if let Some(sess) = session_ref.lock().expect("party session").as_mut() {
                    sess.party.playback = pb.clone();
                }
                let _ = event_tx.send(PartyEvent::PlaybackUpdated {
                    playback: pb,
                    target_playhead_ms,
                });
            }
        }
        "queue" => {
            if let Some(q) = val
                .get("queue")
                .and_then(|v| serde_json::from_value::<PartyQueueWire>(v.clone()).ok())
            {
                if let Some(sess) = session_ref.lock().expect("party session").as_mut() {
                    sess.party.queue = q.clone();
                }
                let _ = event_tx.send(PartyEvent::QueueUpdated(q));
            }
        }
        "members" => {
            let members = val
                .get("members")
                .and_then(|v| serde_json::from_value::<Vec<PartyMemberWire>>(v.clone()).ok())
                .unwrap_or_default();
            let max_members = val.get("maxMembers").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
            let host_only_control = val
                .get("hostOnlyControl")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if let Some(sess) = session_ref.lock().expect("party session").as_mut() {
                sess.party.members = members.clone();
                sess.party.max_members = max_members;
                sess.party.host_only_control = host_only_control;
            }
            let _ = event_tx.send(PartyEvent::MembersUpdated {
                members,
                max_members,
                host_only_control,
            });
        }
        "activity" => {
            let action = val
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let by = val
                .get("by")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let detail = val
                .get("detail")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let _ = event_tx.send(PartyEvent::Activity { action, by, detail });
        }
        "bye" => {
            let reason = val
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("closed")
                .to_string();
            let _ = event_tx.send(PartyEvent::Closed(reason));
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_offset_and_code_normalization_follow_bitchord_v1() {
        assert_eq!(normalize_party_code("ab i l o 2"), "AB1102");

        // Local clock 1000ms behind server, 40ms RTT -> offset +1000ms
        let offset = compute_clock_offset_ms(10_000, 11_020, 10_040);
        assert_eq!(offset, 1000);

        let pb = PartyPlaybackWire {
            seq: 1,
            track: None,
            queue_seq: 1,
            queue_index: 0,
            queue_length: 1,
            is_playing: true,
            position_ms: 50_000,
            anchor_ms: 11_000,
            effective_position_ms: 50_000,
            updated_by: None,
            started_by: None,
            started_by_name: None,
            autoplay_enabled: true,
            updated_at_ms: 11_000,
        };
        // Device time 12_500 + offset 1_000 = server 13_500 -> elapsed 2_500ms -> 52_500ms
        assert_eq!(compute_target_playhead_ms(&pb, 12_500, offset), 52_500);
    }
}
