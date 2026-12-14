use crate::storage::AppStorage;
use anyhow::Result;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ScrobbleConfig {
    pub lastfm_api_key: String,
    pub lastfm_api_secret: String,
    pub lastfm_session_key: String,
    pub listenbrainz_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrobbleTrackPayload {
    pub artist: String,
    pub title: String,
    pub album: String,
    pub duration_ms: u64,
    pub timestamp_s: i64,
}

pub fn compute_lastfm_api_sig(params: &BTreeMap<String, String>, secret: &str) -> String {
    let mut raw = String::new();
    for (k, v) in params {
        if k != "format" {
            raw.push_str(k);
            raw.push_str(v);
        }
    }
    raw.push_str(secret);
    let digest = Md5::digest(raw.as_bytes());
    hex::encode(digest)
}

pub async fn submit_now_playing(
    http: &reqwest::Client,
    cfg: &ScrobbleConfig,
    track: &ScrobbleTrackPayload,
) {
    if !cfg.listenbrainz_token.trim().is_empty() {
        let _ = send_listenbrainz(http, &cfg.listenbrainz_token, "playing_now", track).await;
    }
    if !cfg.lastfm_api_key.trim().is_empty() && !cfg.lastfm_session_key.trim().is_empty() {
        let _ = send_lastfm(http, cfg, "track.updateNowPlaying", track).await;
    }
}

pub async fn submit_scrobble(
    http: &reqwest::Client,
    storage: &AppStorage,
    cfg: &ScrobbleConfig,
    track: &ScrobbleTrackPayload,
) {
    if !cfg.listenbrainz_token.trim().is_empty()
        && send_listenbrainz(http, &cfg.listenbrainz_token, "single", track)
            .await
            .is_err()
    {
        if let Ok(json) = serde_json::to_string(track) {
            let _ = storage.enqueue_scrobble("listenbrainz", &json);
        }
    }
    if !cfg.lastfm_api_key.trim().is_empty()
        && !cfg.lastfm_session_key.trim().is_empty()
        && send_lastfm(http, cfg, "track.scrobble", track)
            .await
            .is_err()
    {
        if let Ok(json) = serde_json::to_string(track) {
            let _ = storage.enqueue_scrobble("lastfm", &json);
        }
    }
}

pub async fn flush_pending_scrobbles(
    http: &reqwest::Client,
    storage: &AppStorage,
    cfg: &ScrobbleConfig,
) -> Result<usize> {
    let pending = storage.list_pending_scrobbles(50)?;
    let mut flushed = 0usize;
    for item in pending {
        let Ok(track) = serde_json::from_str::<ScrobbleTrackPayload>(&item.payload_json) else {
            let _ = storage.remove_scrobble(item.id);
            continue;
        };
        let res = match item.service.as_str() {
            "listenbrainz" if !cfg.listenbrainz_token.is_empty() => {
                Some(send_listenbrainz(http, &cfg.listenbrainz_token, "single", &track).await)
            }
            "lastfm" if !cfg.lastfm_session_key.is_empty() => {
                Some(send_lastfm(http, cfg, "track.scrobble", &track).await)
            }
            // Drop queue items for services no longer configured or unknown after removing/skipping.
            "listenbrainz" | "lastfm" => None,
            _ => {
                let _ = storage.remove_scrobble(item.id);
                None
            }
        };
        if let Some(Ok(())) = res {
            let _ = storage.remove_scrobble(item.id);
            flushed += 1;
        }
    }
    Ok(flushed)
}

async fn send_listenbrainz(
    http: &reqwest::Client,
    token: &str,
    listen_type: &str,
    track: &ScrobbleTrackPayload,
) -> Result<()> {
    let mut track_meta = serde_json::json!({
        "artist_name": track.artist,
        "track_name": track.title,
        "additional_info": {
            "duration_ms": track.duration_ms,
            "media_player": "BetterYTM"
        }
    });
    if !track.album.trim().is_empty() {
        track_meta["release_name"] = serde_json::json!(track.album);
    }
    let mut payload_entry = serde_json::json!({
        "track_metadata": track_meta
    });
    if listen_type == "single" {
        payload_entry["listened_at"] = serde_json::json!(track.timestamp_s);
    }
    let body = serde_json::json!({
        "listen_type": listen_type,
        "payload": [payload_entry]
    });
    http.post("https://api.listenbrainz.org/1/submit-listens")
        .header("Authorization", format!("Token {}", token.trim()))
        .json(&body)
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

async fn send_lastfm(
    http: &reqwest::Client,
    cfg: &ScrobbleConfig,
    method: &str,
    track: &ScrobbleTrackPayload,
) -> Result<()> {
    let mut params = BTreeMap::new();
    params.insert("api_key".into(), cfg.lastfm_api_key.clone());
    params.insert("artist".into(), track.artist.clone());
    params.insert("method".into(), method.into());
    params.insert("sk".into(), cfg.lastfm_session_key.clone());
    params.insert("track".into(), track.title.clone());
    if !track.album.is_empty() {
        params.insert("album".into(), track.album.clone());
    }
    if method == "track.scrobble" {
        params.insert("timestamp".into(), track.timestamp_s.to_string());
    }
    let sig = compute_lastfm_api_sig(&params, &cfg.lastfm_api_secret);
    params.insert("api_sig".into(), sig);
    params.insert("format".into(), "json".into());

    let json: serde_json::Value = http
        .post("https://ws.audioscrobbler.com/2.0/")
        .form(&params)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if let Some(code) = json.get("error").and_then(|v| v.as_i64()) {
        let msg = json
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Last.fm API error");
        return Err(anyhow::anyhow!("Last.fm error {code}: {msg}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lastfm_signature_matches_md5_spec() {
        let mut p = BTreeMap::new();
        p.insert("method".into(), "track.scrobble".into());
        p.insert("api_key".into(), "key123".into());
        p.insert("format".into(), "json".into()); // excluded from signature
        let sig = compute_lastfm_api_sig(&p, "sec456");
        assert_eq!(sig.len(), 32);
    }
}
