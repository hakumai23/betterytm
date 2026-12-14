use crate::innertube::{InnerTubeClient, YtmTrack};
use crate::storage::AppStorage;
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotifyImportTrack {
    pub title: String,
    pub artist: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotifyImportResult {
    pub playlist_id: String,
    pub playlist_title: String,
    pub total_tracks: usize,
    pub matched_tracks: usize,
}

pub fn extract_spotify_playlist_id(url_or_id: &str) -> Option<String> {
    let re = Regex::new(r"(?:playlist[:/])([A-Za-z0-9]{10,})").unwrap();
    if let Some(cap) = re.captures(url_or_id) {
        return cap.get(1).map(|m| m.as_str().to_string());
    }
    let clean = url_or_id.trim();
    if clean.len() >= 10 && clean.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some(clean.to_string())
    } else {
        None
    }
}

/// Fetches public Spotify playlist embed JSON (no developer API key needed) or uses
/// user-provided Spotify OAuth token for full paginated playlist / Liked Songs import.
pub async fn import_spotify_playlist<F>(
    ytm: &InnerTubeClient,
    storage: &AppStorage,
    url_or_id: &str,
    oauth_token: Option<&str>,
    mut on_progress: F,
) -> Result<SpotifyImportResult>
where
    F: FnMut(usize, usize),
{
    let pid = extract_spotify_playlist_id(url_or_id)
        .ok_or_else(|| anyhow!("invalid Spotify playlist URL or ID"))?;

    let (title, raw_tracks) = if let Some(tok) = oauth_token.filter(|s| !s.trim().is_empty()) {
        fetch_via_spotify_api(ytm.http(), &pid, tok).await?
    } else {
        fetch_via_spotify_embed(ytm.http(), &pid).await?
    };

    let total = raw_tracks.len();
    on_progress(0, total);

    // Match in small concurrent batches (4 at a time) so large 1000+ playlists stay responsive
    let mut matched_rows: Vec<(String, String, String, Option<String>, u64)> = Vec::new();
    let mut processed = 0usize;
    for chunk in raw_tracks.chunks(20) {
        let results: Vec<Option<YtmTrack>> = stream::iter(chunk.iter().cloned())
            .map(|st| async move {
                let q = format!("{} {}", st.title, st.artist);
                ytm.search(&q)
                    .await
                    .ok()
                    .and_then(|res| res.songs.into_iter().next())
            })
            .buffered(4)
            .collect()
            .await;

        processed += chunk.len();
        for m in results.into_iter().flatten() {
            matched_rows.push((m.id, m.title, m.artist, m.artwork_url, m.duration_ms));
        }
        on_progress(processed, total);
    }

    let local_id = format!("spotify:{pid}");
    storage.save_playlist(&local_id, &title, "Imported from Spotify", None, "spotify")?;
    storage.save_playlist_tracks(&local_id, &matched_rows)?;

    Ok(SpotifyImportResult {
        playlist_id: local_id,
        playlist_title: title,
        total_tracks: total,
        matched_tracks: matched_rows.len(),
    })
}

async fn fetch_via_spotify_api(
    http: &reqwest::Client,
    playlist_id: &str,
    token: &str,
) -> Result<(String, Vec<SpotifyImportTrack>)> {
    let meta: Value = http
        .get(format!(
            "https://api.spotify.com/v1/playlists/{playlist_id}?fields=name"
        ))
        .bearer_auth(token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let name = meta
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Spotify Playlist")
        .to_string();

    let mut out = Vec::new();
    let mut next_url = Some(format!(
        "https://api.spotify.com/v1/playlists/{playlist_id}/tracks?limit=100"
    ));
    let mut pages = 0usize;
    while let Some(url) = next_url {
        pages += 1;
        if pages > 50 {
            break;
        }
        let parsed = url::Url::parse(&url)?;
        anyhow::ensure!(
            parsed.scheme() == "https" && parsed.host_str() == Some("api.spotify.com"),
            "unexpected Spotify pagination URL host"
        );
        let page: Value = http
            .get(&url)
            .bearer_auth(token)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        if let Some(items) = page.get("items").and_then(|v| v.as_array()) {
            for it in items {
                let Some(tr) = it.get("track") else { continue };
                let title = tr
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let artist = tr
                    .pointer("/artists/0/name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let dur = tr.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0);
                if !title.is_empty() {
                    out.push(SpotifyImportTrack {
                        title,
                        artist,
                        duration_ms: dur,
                    });
                }
            }
        }
        next_url = page
            .get("next")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
    }
    Ok((name, out))
}

async fn fetch_via_spotify_embed(
    http: &reqwest::Client,
    playlist_id: &str,
) -> Result<(String, Vec<SpotifyImportTrack>)> {
    let html = http
        .get(format!(
            "https://open.spotify.com/embed/playlist/{playlist_id}"
        ))
        .header("User-Agent", "Mozilla/5.0")
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let script_re = Regex::new(r#"(?s)<script id="__NEXT_DATA__"[^>]*>(.*?)</script>"#).unwrap();
    let json_raw = script_re
        .captures(&html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .ok_or_else(|| anyhow!("Spotify embed missing __NEXT_DATA__"))?;
    let val: Value = serde_json::from_str(json_raw)?;
    let entity = val
        .pointer("/props/pageProps/state/data/entity")
        .ok_or_else(|| anyhow!("Spotify embed missing entity"))?;

    let name = entity
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Spotify Playlist")
        .to_string();

    let mut tracks = Vec::new();
    if let Some(list) = entity.get("trackList").and_then(|v| v.as_array()) {
        for item in list {
            let title = item
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let artist = item
                .get("subtitle")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let dur = item.get("duration").and_then(|v| v.as_u64()).unwrap_or(0);
            if !title.is_empty() {
                tracks.push(SpotifyImportTrack {
                    title,
                    artist,
                    duration_ms: dur,
                });
            }
        }
    }
    Ok((name, tracks))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_spotify_playlist_ids() {
        assert_eq!(
            extract_spotify_playlist_id(
                "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=123"
            )
            .as_deref(),
            Some("37i9dQZF1DXcBWIGoYBM5M")
        );
        assert_eq!(
            extract_spotify_playlist_id("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M").as_deref(),
            Some("37i9dQZF1DXcBWIGoYBM5M")
        );
    }
}
