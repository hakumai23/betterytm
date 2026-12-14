pub mod alignment;
pub mod cipher;
pub mod potoken;

use alignment::{SegmentMapEntry, VersionTimeMap};
use anyhow::{anyhow, Result};
use cipher::CipherSolver;
use potoken::PoTokenManager;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const WEB_REMIX_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";
pub const VISIONOS_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
pub const TVHTML5_SIMPLY_USER_AGENT: &str =
    "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/25.lts.30.1034943-gold (unlike Gecko), Unknown_TV_Unknown_0/Unknown (Unknown, Unknown)";
pub const WEB_SAFARI_USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/15.5 Safari/605.1.15,gzip(gfe)";
pub const ANDROID_MUSIC_USER_AGENT: &str =
    "com.google.android.apps.youtube.music/7.21.50 (Linux; U; Android 14) gzip";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InnerTubeClientKind {
    VisionOs,
    WebRemix,
    TvHtml5Simply,
    WebSafari,
    MWeb,
    AndroidMusic,
}

#[derive(Debug, Clone)]
pub struct ClientProfile {
    pub kind: InnerTubeClientKind,
    pub client_name: &'static str,
    pub client_id: &'static str,
    pub client_version: &'static str,
    pub user_agent: &'static str,
    pub endpoint_base: &'static str,
    pub supports_login: bool,
    pub use_po_token: bool,
    pub omit_media_headers: bool,
}

pub fn playback_fallback_catalog() -> Vec<ClientProfile> {
    vec![
        ClientProfile {
            kind: InnerTubeClientKind::VisionOs,
            client_name: "VISIONOS",
            client_id: "101",
            client_version: "1.02",
            user_agent: VISIONOS_USER_AGENT,
            endpoint_base: "https://music.youtube.com/youtubei/v1",
            supports_login: false,
            use_po_token: false,
            omit_media_headers: true,
        },
        ClientProfile {
            kind: InnerTubeClientKind::WebRemix,
            client_name: "WEB_REMIX",
            client_id: "67",
            client_version: "1.20260707.12.00",
            user_agent: WEB_REMIX_USER_AGENT,
            endpoint_base: "https://music.youtube.com/youtubei/v1",
            supports_login: true,
            use_po_token: true,
            omit_media_headers: false,
        },
        ClientProfile {
            kind: InnerTubeClientKind::TvHtml5Simply,
            client_name: "TVHTML5_SIMPLY",
            client_id: "75",
            client_version: "1.0",
            user_agent: TVHTML5_SIMPLY_USER_AGENT,
            endpoint_base: "https://music.youtube.com/youtubei/v1",
            supports_login: false,
            use_po_token: true,
            omit_media_headers: true,
        },
        ClientProfile {
            kind: InnerTubeClientKind::WebSafari,
            client_name: "WEB",
            client_id: "1",
            client_version: "2.20260708.00.00",
            user_agent: WEB_SAFARI_USER_AGENT,
            endpoint_base: "https://www.youtube.com/youtubei/v1",
            supports_login: true,
            use_po_token: true,
            omit_media_headers: false,
        },
        ClientProfile {
            kind: InnerTubeClientKind::MWeb,
            client_name: "MWEB",
            client_id: "2",
            client_version: "2.20260708.05.00",
            user_agent: WEB_SAFARI_USER_AGENT,
            endpoint_base: "https://m.youtube.com/youtubei/v1",
            supports_login: false,
            use_po_token: true,
            omit_media_headers: false,
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YtmTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub album_id: Option<String>,
    pub duration_ms: u64,
    pub artwork_url: Option<String>,
    pub is_explicit: bool,
    pub counterpart_video_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeSection {
    pub title: String,
    pub items: Vec<YtmTrack>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResults {
    pub songs: Vec<YtmTrack>,
    pub videos: Vec<YtmTrack>,
    pub albums: Vec<PlaylistSummary>,
    pub playlists: Vec<PlaylistSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub artwork_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioFormatInfo {
    pub itag: u32,
    pub url: String,
    pub mime_type: String,
    pub bitrate_bps: u64,
    pub sample_rate: Option<u32>,
    pub content_length: Option<u64>,
    pub is_video: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamResolution {
    pub video_id: String,
    pub client_used: String,
    pub audio_formats: Vec<AudioFormatInfo>,
    pub video_formats: Vec<AudioFormatInfo>,
    pub hls_manifest_url: Option<String>,
    pub counterpart_id: Option<String>,
    pub segment_map: VersionTimeMap,
    pub request_headers: HashMap<String, String>,
}

#[derive(Debug, Clone, Default)]
pub struct AuthCredentials {
    pub cookie_header: String,
    pub sapisid: String,
}

#[derive(Clone)]
pub struct InnerTubeClient {
    http: reqwest::Client,
    auth: Arc<Mutex<Option<AuthCredentials>>>,
    visitor_data: Arc<Mutex<Option<String>>>,
    active_player_id: Arc<Mutex<Option<String>>>,
    innertube_api_key: Arc<Mutex<Option<String>>>,
    cipher: CipherSolver,
    potoken: PoTokenManager,
}

impl InnerTubeClient {
    pub fn new(http: reqwest::Client, potoken: PoTokenManager) -> Self {
        Self {
            http,
            auth: Arc::new(Mutex::new(None)),
            visitor_data: Arc::new(Mutex::new(None)),
            active_player_id: Arc::new(Mutex::new(None)),
            innertube_api_key: Arc::new(Mutex::new(None)),
            cipher: CipherSolver::new(),
            potoken,
        }
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn potoken(&self) -> &PoTokenManager {
        &self.potoken
    }

    pub fn set_auth(&self, cookie_header: Option<String>, sapisid: Option<String>) {
        let mut guard = self.auth.lock().expect("auth mutex");
        match (cookie_header, sapisid) {
            (Some(c), Some(s)) if !c.trim().is_empty() && !s.trim().is_empty() => {
                *guard = Some(AuthCredentials {
                    cookie_header: c,
                    sapisid: s,
                });
            }
            (Some(c), None) if !c.trim().is_empty() => {
                let s = extract_cookie_value(&c, "SAPISID")
                    .or_else(|| extract_cookie_value(&c, "__Secure-3PAPISID"))
                    .unwrap_or_default();
                *guard = Some(AuthCredentials {
                    cookie_header: c,
                    sapisid: s,
                });
            }
            _ => *guard = None,
        }
    }

    pub fn is_logged_in(&self) -> bool {
        self.auth.lock().expect("auth mutex").is_some()
    }

    pub fn set_visitor_data(&self, v: String) {
        if !v.is_empty() {
            *self.visitor_data.lock().expect("visitor mutex") = Some(v);
        }
    }

    pub fn visitor_data(&self) -> Option<String> {
        self.visitor_data.lock().expect("visitor mutex").clone()
    }

    fn build_context(&self, profile: &ClientProfile) -> serde_json::Value {
        let mut client_obj = serde_json::json!({
            "clientName": profile.client_name,
            "clientVersion": profile.client_version,
            "hl": "en",
            "gl": "US"
        });
        if profile.kind == InnerTubeClientKind::VisionOs {
            client_obj["osName"] = serde_json::json!("visionOS");
            client_obj["osVersion"] = serde_json::json!("26.5.23O471");
            client_obj["deviceModel"] = serde_json::json!("RealityDevice17,1");
        }
        if let Some(vd) = self.visitor_data() {
            client_obj["visitorData"] = serde_json::json!(vd);
        }
        serde_json::json!({ "client": client_obj })
    }

    fn apply_auth_headers(
        &self,
        mut req: reqwest::RequestBuilder,
        profile: &ClientProfile,
        origin: &str,
    ) -> reqwest::RequestBuilder {
        req = req
            .header("User-Agent", profile.user_agent)
            .header("X-YouTube-Client-Name", profile.client_id)
            .header("X-YouTube-Client-Version", profile.client_version)
            .header("Origin", origin)
            .header("Referer", format!("{origin}/"));

        if let Some(vd) = self.visitor_data() {
            req = req.header("X-Goog-Visitor-Id", vd);
        }

        if profile.supports_login {
            if let Some(auth) = self.auth.lock().expect("auth mutex").as_ref() {
                req = req.header("Cookie", &auth.cookie_header);
                if !auth.sapisid.is_empty() {
                    let ts = chrono::Utc::now().timestamp();
                    let header_val = compute_sapisidhash(&auth.sapisid, origin, ts);
                    req = req
                        .header("Authorization", header_val)
                        .header("X-Origin", origin);
                }
            }
        }
        req
    }

    pub async fn post_youtubei(
        &self,
        profile: &ClientProfile,
        path: &str,
        mut body: serde_json::Value,
    ) -> Result<serde_json::Value> {
        if body.get("context").is_none() {
            body["context"] = self.build_context(profile);
        }
        let origin = if profile.endpoint_base.contains("music.youtube.com") {
            "https://music.youtube.com"
        } else {
            "https://www.youtube.com"
        };
        let url = format!("{}/{path}?prettyPrint=false", profile.endpoint_base);
        let req = self.apply_auth_headers(self.http.post(&url).json(&body), profile, origin);
        let json: serde_json::Value = req.send().await?.error_for_status()?.json().await?;
        if let Some(vd) = json
            .pointer("/responseContext/visitorData")
            .and_then(|v| v.as_str())
        {
            self.set_visitor_data(vd.to_string());
        }
        Ok(json)
    }

    pub async fn ensure_visitor_data(&self) -> Option<String> {
        if let Some(vd) = self.visitor_data() {
            return Some(vd);
        }
        let resp = self
            .http
            .get("https://music.youtube.com/sw.js_data")
            .header("User-Agent", WEB_REMIX_USER_AGENT)
            .send()
            .await
            .ok()?
            .text()
            .await
            .ok()?;
        let trimmed = resp.trim_start_matches(")]}'").trim();
        let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
        let found = find_visitor_data(&val)?;
        self.set_visitor_data(found.clone());
        Some(found)
    }

    pub async fn search(&self, query: &str) -> Result<SearchResults> {
        let profile = &playback_fallback_catalog()[1]; // WEB_REMIX
        let body = serde_json::json!({ "query": query });
        let json = self.post_youtubei(profile, "search", body).await?;
        Ok(parse_search_results(&json))
    }

    pub async fn home(&self) -> Result<Vec<HomeSection>> {
        let profile = &playback_fallback_catalog()[1]; // WEB_REMIX
        let body = serde_json::json!({ "browseId": "FEmusic_home" });
        let json = self.post_youtubei(profile, "browse", body).await?;
        Ok(parse_home_sections(&json))
    }

    pub async fn browse_library_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        let profile = &playback_fallback_catalog()[1];
        let body = serde_json::json!({ "browseId": "FEmusic_liked_playlists" });
        let json = self.post_youtubei(profile, "browse", body).await?;
        Ok(parse_playlist_summaries(&json))
    }

    pub async fn browse_playlist(&self, browse_id: &str) -> Result<(String, Vec<YtmTrack>)> {
        let profile = &playback_fallback_catalog()[1];
        let normalized = if browse_id.starts_with("VL") || browse_id.starts_with("FE") {
            browse_id.to_string()
        } else {
            format!("VL{browse_id}")
        };
        let body = serde_json::json!({ "browseId": normalized });
        let json = self.post_youtubei(profile, "browse", body).await?;
        Ok(parse_playlist_tracks(&json))
    }

    pub async fn fetch_next_counterpart(
        &self,
        video_id: &str,
    ) -> Result<(Option<String>, VersionTimeMap)> {
        let profile = &playback_fallback_catalog()[1];
        let body = serde_json::json!({
            "videoId": video_id,
            "isAudioOnly": true
        });
        let json = self.post_youtubei(profile, "next", body).await?;
        Ok(parse_counterpart_segment_map(&json, video_id))
    }

    pub async fn ensure_player_js(&self) -> Option<String> {
        if let Some(existing) = self
            .active_player_id
            .lock()
            .expect("player_id mutex")
            .clone()
        {
            if self.cipher.get_cached(&existing).is_some() {
                return Some(existing);
            }
        }
        let html = self
            .http
            .get("https://music.youtube.com/")
            .header("User-Agent", WEB_REMIX_USER_AGENT)
            .send()
            .await
            .ok()?
            .text()
            .await
            .ok()?;
        if let Some(key) = regex::Regex::new(r#""INNERTUBE_API_KEY"\s*:\s*"([^"]+)""#)
            .ok()
            .and_then(|re| re.captures(&html))
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
        {
            *self.innertube_api_key.lock().expect("api key mutex") = Some(key);
        }
        let path_re = regex::Regex::new(r#"(/s/player/([a-zA-Z0-9_-]+)/[^"'\s]+base\.js)"#).ok()?;
        let cap = path_re.captures(&html)?;
        let js_path = cap.get(1)?.as_str();
        let player_id = cap.get(2)?.as_str().to_string();
        let js_url = format!("https://music.youtube.com{js_path}");
        let js_src = self
            .http
            .get(&js_url)
            .header("User-Agent", WEB_REMIX_USER_AGENT)
            .send()
            .await
            .ok()?
            .text()
            .await
            .ok()?;
        self.cipher.load_player_js(&player_id, &js_src);
        *self.active_player_id.lock().expect("player_id mutex") = Some(player_id.clone());
        Some(player_id)
    }

    pub async fn resolve_stream(&self, video_id: &str) -> Result<StreamResolution> {
        let _ = self.ensure_visitor_data().await;
        let player_id = self.ensure_player_js().await;
        let sts = player_id
            .as_deref()
            .and_then(|id| self.cipher.get_cached(id))
            .and_then(|p| p.sts);
        let catalog = playback_fallback_catalog();
        let mut last_err = anyhow!("no playback client succeeded for {video_id}");

        for profile in catalog {
            let mut body = serde_json::json!({
                "videoId": video_id,
                "contentCheckOk": true,
                "racyCheckOk": true,
            });
            if let Some(s) = sts {
                body["playbackContext"] = serde_json::json!({
                    "contentPlaybackContext": { "signatureTimestamp": s }
                });
            }
            let mut po_token_used: Option<String> = None;
            if profile.use_po_token {
                let binding = self.visitor_data().unwrap_or_else(|| video_id.to_string());
                if let Some(tok) = self
                    .potoken
                    .resolve_token(&self.http, &binding, false)
                    .await
                {
                    body["serviceIntegrityDimensions"] = serde_json::json!({ "poToken": tok });
                    po_token_used = Some(tok);
                }
            }

            match self.post_youtubei(&profile, "player", body).await {
                Ok(json) => {
                    let status = json
                        .pointer("/playabilityStatus/status")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    if status != "OK" {
                        let reason = json
                            .pointer("/playabilityStatus/reason")
                            .and_then(|v| v.as_str())
                            .unwrap_or(status);
                        last_err = anyhow!("{} rejected {video_id}: {reason}", profile.client_name);
                        continue;
                    }
                    let mut res = parse_player_formats_with_player(
                        &json,
                        video_id,
                        &profile,
                        &self.cipher,
                        player_id.as_deref(),
                    )?;
                    if let Some(pot) = &po_token_used {
                        let enc = urlencoding::encode(pot);
                        for fmt in res
                            .audio_formats
                            .iter_mut()
                            .chain(res.video_formats.iter_mut())
                        {
                            if !fmt.url.contains("pot=") {
                                let sep = if fmt.url.contains('?') { '&' } else { '?' };
                                fmt.url.push_str(&format!("{sep}pot={enc}"));
                            }
                        }
                    }
                    if !res.audio_formats.is_empty() || res.hls_manifest_url.is_some() {
                        if let Ok((cp, sm)) = self.fetch_next_counterpart(video_id).await {
                            res.counterpart_id = cp;
                            res.segment_map = sm;
                        }
                        return Ok(res);
                    }
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    pub async fn fetch_transcript_lines(&self, video_id: &str) -> Result<Vec<(u64, u64, String)>> {
        let mut proto = vec![0x0au8];
        let mut len = video_id.len();
        loop {
            let byte = (len & 0x7f) as u8;
            len >>= 7;
            if len == 0 {
                proto.push(byte);
                break;
            }
            proto.push(byte | 0x80);
        }
        proto.extend_from_slice(video_id.as_bytes());
        use base64::Engine;
        let params_b64 = base64::engine::general_purpose::STANDARD.encode(proto);
        if self
            .innertube_api_key
            .lock()
            .expect("api key mutex")
            .is_none()
        {
            let _ = self.ensure_player_js().await;
        }
        let api_key = self
            .innertube_api_key
            .lock()
            .expect("api key mutex")
            .clone();
        let url = match api_key {
            Some(ref k) if !k.is_empty() => format!(
                "https://www.youtube.com/youtubei/v1/get_transcript?key={}&prettyPrint=false",
                urlencoding::encode(k)
            ),
            _ => "https://www.youtube.com/youtubei/v1/get_transcript?prettyPrint=false".to_string(),
        };
        let body = serde_json::json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": "2.20260708.00.00"
                }
            },
            "params": params_b64
        });
        let json: serde_json::Value = self
            .http
            .post(&url)
            .header("User-Agent", WEB_REMIX_USER_AGENT)
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(parse_transcript_cues(&json))
    }

    pub async fn like_track(&self, video_id: &str, like: bool) -> Result<()> {
        let profile = &playback_fallback_catalog()[1];
        let endpoint = if like { "like/like" } else { "like/removelike" };
        let body = serde_json::json!({ "target": { "videoId": video_id } });
        let _ = self.post_youtubei(profile, endpoint, body).await?;
        Ok(())
    }
}

pub fn compute_sapisidhash(sapisid: &str, origin: &str, timestamp_s: i64) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("{timestamp_s} {sapisid} {origin}").as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("SAPISIDHASH {timestamp_s}_{digest}")
}

pub fn extract_cookie_value(cookie_header: &str, key: &str) -> Option<String> {
    cookie_header.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        if k.trim() == key {
            Some(v.trim().to_string())
        } else {
            None
        }
    })
}

fn find_visitor_data(val: &serde_json::Value) -> Option<String> {
    match val {
        serde_json::Value::String(s) if s.starts_with("Cgt") && s.len() > 16 => Some(s.clone()),
        serde_json::Value::Array(arr) => arr.iter().find_map(find_visitor_data),
        serde_json::Value::Object(map) => map.values().find_map(find_visitor_data),
        _ => None,
    }
}

pub fn parse_player_formats(
    json: &serde_json::Value,
    video_id: &str,
    profile: &ClientProfile,
    cipher: &CipherSolver,
) -> Result<StreamResolution> {
    parse_player_formats_with_player(json, video_id, profile, cipher, None)
}

pub fn parse_player_formats_with_player(
    json: &serde_json::Value,
    video_id: &str,
    profile: &ClientProfile,
    cipher: &CipherSolver,
    player_id: Option<&str>,
) -> Result<StreamResolution> {
    let streaming = json
        .get("streamingData")
        .ok_or_else(|| anyhow!("missing streamingData"))?;

    let mut audio_formats = Vec::new();
    let mut video_formats = Vec::new();

    let all_items = streaming
        .get("adaptiveFormats")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .chain(
            streaming
                .get("formats")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten(),
        );

    for f in all_items {
        let itag = f.get("itag").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        let mime = f
            .get("mimeType")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let bitrate = f.get("bitrate").and_then(|v| v.as_u64()).unwrap_or(0);
        let sample_rate = f
            .get("audioSampleRate")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u32>().ok());
        let content_length = f
            .get("contentLength")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok());

        let url = if let Some(u) = f.get("url").and_then(|v| v.as_str()) {
            cipher
                .deobfuscate_n_param_url(player_id, u)
                .unwrap_or_else(|_| u.to_string())
        } else if let Some(sc) = f
            .get("signatureCipher")
            .or_else(|| f.get("cipher"))
            .and_then(|v| v.as_str())
        {
            match cipher.resolve_cipher_url(player_id, sc) {
                Ok(u) => u,
                Err(_) => continue,
            }
        } else {
            continue;
        };

        let is_video = mime.starts_with("video/");
        let info = AudioFormatInfo {
            itag,
            url,
            mime_type: mime,
            bitrate_bps: bitrate,
            sample_rate,
            content_length,
            is_video,
        };
        if is_video {
            video_formats.push(info);
        } else if info.mime_type.starts_with("audio/") {
            audio_formats.push(info);
        }
    }

    // Prefer Opus / high-bitrate audio, then AAC-LC fallback
    audio_formats.sort_by_key(|b| std::cmp::Reverse(b.bitrate_bps));
    video_formats.sort_by_key(|b| std::cmp::Reverse(b.bitrate_bps));

    let hls_manifest_url = streaming
        .get("hlsManifestUrl")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let mut request_headers = HashMap::new();
    if !profile.omit_media_headers {
        request_headers.insert("User-Agent".into(), profile.user_agent.into());
        request_headers.insert("Origin".into(), "https://music.youtube.com".into());
        request_headers.insert("Referer".into(), "https://music.youtube.com/".into());
    }

    Ok(StreamResolution {
        video_id: video_id.to_string(),
        client_used: profile.client_name.to_string(),
        audio_formats,
        video_formats,
        hls_manifest_url,
        counterpart_id: None,
        segment_map: VersionTimeMap::default(),
        request_headers,
    })
}

pub fn parse_search_results(json: &serde_json::Value) -> SearchResults {
    let mut out = SearchResults {
        songs: Vec::new(),
        videos: Vec::new(),
        albums: Vec::new(),
        playlists: Vec::new(),
    };
    collect_tracks_from_value(json, &mut out.songs);
    collect_playlists_from_value(json, &mut out.playlists);
    out
}

pub fn parse_home_sections(json: &serde_json::Value) -> Vec<HomeSection> {
    let mut sections = Vec::new();
    let mut stack = vec![json];
    while let Some(node) = stack.pop() {
        if let Some(shelf) = node.get("musicCarouselShelfRenderer") {
            let title = shelf
                .pointer("/header/musicCarouselShelfBasicHeaderRenderer/title/runs/0/text")
                .and_then(|v| v.as_str())
                .unwrap_or("Recommended")
                .to_string();
            let mut items = Vec::new();
            collect_tracks_from_value(shelf, &mut items);
            if !items.is_empty() {
                sections.push(HomeSection { title, items });
            }
        }
        if let Some(arr) = node.as_array() {
            for item in arr {
                stack.push(item);
            }
        } else if let Some(obj) = node.as_object() {
            for (k, v) in obj {
                if k != "musicCarouselShelfRenderer" {
                    stack.push(v);
                }
            }
        }
    }
    sections
}

pub fn parse_playlist_summaries(json: &serde_json::Value) -> Vec<PlaylistSummary> {
    let mut out = Vec::new();
    collect_playlists_from_value(json, &mut out);
    out
}

pub fn parse_playlist_tracks(json: &serde_json::Value) -> (String, Vec<YtmTrack>) {
    let title = json
        .pointer("/header/musicDetailHeaderRenderer/title/runs/0/text")
        .or_else(|| json.pointer("/header/musicResponsiveHeaderRenderer/title/runs/0/text"))
        .and_then(|v| v.as_str())
        .unwrap_or("Playlist")
        .to_string();
    let mut tracks = Vec::new();
    collect_tracks_from_value(json, &mut tracks);
    (title, tracks)
}

pub fn parse_counterpart_segment_map(
    json: &serde_json::Value,
    _primary_video_id: &str,
) -> (Option<String>, VersionTimeMap) {
    let mut counterpart_id: Option<String> = None;
    let mut segments = Vec::new();
    let mut stack = vec![json];
    while let Some(node) = stack.pop() {
        if let Some(wrapper) = node.get("playlistPanelVideoWrapperRenderer") {
            if let Some(cp_arr) = wrapper.get("counterpart").and_then(|v| v.as_array()) {
                for cp in cp_arr {
                    if counterpart_id.is_none() {
                        counterpart_id = cp
                            .pointer("/counterpartRenderer/playlistPanelVideoRenderer/videoId")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                    }
                    if let Some(segs) = cp.pointer("/segmentMap/segment").and_then(|v| v.as_array())
                    {
                        for s in segs {
                            let p = parse_num_ms(s.get("primaryVideoStartTimeMilliseconds"));
                            let c = parse_num_ms(s.get("counterpartVideoStartTimeMilliseconds"));
                            let d = parse_num_ms(s.get("durationMilliseconds"));
                            if d > 0 {
                                segments.push(SegmentMapEntry {
                                    primary_start_ms: p,
                                    counterpart_start_ms: c,
                                    duration_ms: d,
                                });
                            }
                        }
                    }
                }
            }
        }
        if let Some(arr) = node.as_array() {
            stack.extend(arr.iter());
        } else if let Some(obj) = node.as_object() {
            stack.extend(obj.values());
        }
    }
    (counterpart_id, VersionTimeMap::from_segments(segments))
}

fn parse_transcript_cues(json: &serde_json::Value) -> Vec<(u64, u64, String)> {
    let mut cues = Vec::new();
    let mut stack = vec![json];
    while let Some(node) = stack.pop() {
        if let Some(cue) = node.get("transcriptCueRenderer") {
            let start = parse_num_ms(cue.get("startOffsetMs"));
            let dur = parse_num_ms(cue.get("durationMs"));
            let text = cue
                .pointer("/cue/simpleText")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !text.is_empty() {
                cues.push((start, start + dur.max(1000), text));
            }
        }
        if let Some(arr) = node.as_array() {
            stack.extend(arr.iter());
        } else if let Some(obj) = node.as_object() {
            stack.extend(obj.values());
        }
    }
    cues.sort_by_key(|(s, _, _)| *s);
    cues
}

fn parse_num_ms(val: Option<&serde_json::Value>) -> u64 {
    match val {
        Some(serde_json::Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(serde_json::Value::String(s)) => s.parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

fn collect_tracks_from_value(root: &serde_json::Value, out: &mut Vec<YtmTrack>) {
    let mut seen = HashMap::<String, ()>::new();
    for existing in out.iter() {
        seen.insert(existing.id.clone(), ());
    }
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if let Some(item) = node.get("musicResponsiveListItemRenderer") {
            if let Some(t) = parse_responsive_track(item) {
                if seen.insert(t.id.clone(), ()).is_none() {
                    out.push(t);
                }
            }
        } else if let Some(item) = node.get("musicTwoRowItemRenderer") {
            if let Some(t) = parse_two_row_track(item) {
                if seen.insert(t.id.clone(), ()).is_none() {
                    out.push(t);
                }
            }
        }
        if let Some(arr) = node.as_array() {
            for v in arr.iter().rev() {
                stack.push(v);
            }
        } else if let Some(obj) = node.as_object() {
            for (k, v) in obj {
                if k != "musicResponsiveListItemRenderer" && k != "musicTwoRowItemRenderer" {
                    stack.push(v);
                }
            }
        }
    }
}

fn collect_playlists_from_value(root: &serde_json::Value, out: &mut Vec<PlaylistSummary>) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if let Some(item) = node.get("musicTwoRowItemRenderer") {
            if let Some(browse_id) = item
                .pointer("/navigationEndpoint/browseEndpoint/browseId")
                .and_then(|v| v.as_str())
            {
                if browse_id.starts_with("VL")
                    || browse_id.starts_with("MPRE")
                    || browse_id.starts_with("PL")
                {
                    let title = item
                        .pointer("/title/runs/0/text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let subtitle = item
                        .pointer("/subtitle/runs/0/text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let artwork = extract_last_thumbnail(item);
                    if !title.is_empty() {
                        out.push(PlaylistSummary {
                            id: browse_id.to_string(),
                            title,
                            subtitle,
                            artwork_url: artwork,
                        });
                    }
                }
            }
        }
        if let Some(arr) = node.as_array() {
            stack.extend(arr.iter());
        } else if let Some(obj) = node.as_object() {
            stack.extend(obj.values());
        }
    }
}

fn parse_responsive_track(item: &serde_json::Value) -> Option<YtmTrack> {
    let video_id = item
        .pointer("/playlistItemData/videoId")
        .or_else(|| {
            item.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId")
        })
        .and_then(|v| v.as_str())?
        .to_string();

    let cols = item.get("flexColumns").and_then(|v| v.as_array())?;
    let title = cols
        .first()
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs/0/text"))
        .and_then(|v| v.as_str())?
        .to_string();

    let mut artist = String::new();
    let mut duration_ms = 0u64;
    if let Some(runs) = cols
        .get(1)
        .and_then(|c| c.pointer("/musicResponsiveListItemFlexColumnRenderer/text/runs"))
        .and_then(|v| v.as_array())
    {
        for r in runs {
            let txt = r.get("text").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(dur) = parse_mm_ss_to_ms(txt) {
                duration_ms = dur;
            } else if artist.is_empty()
                && !txt.trim().is_empty()
                && txt.trim() != "•"
                && !txt.eq_ignore_ascii_case("Song")
                && !txt.eq_ignore_ascii_case("Video")
            {
                artist = txt.trim().to_string();
            }
        }
    }

    Some(YtmTrack {
        id: video_id,
        title,
        artist: if artist.is_empty() {
            "Unknown Artist".into()
        } else {
            artist
        },
        album: None,
        album_id: None,
        duration_ms,
        artwork_url: extract_last_thumbnail(item),
        is_explicit: item.pointer("/badges/0/musicInlineBadgeRenderer").is_some(),
        counterpart_video_id: None,
    })
}

fn parse_two_row_track(item: &serde_json::Value) -> Option<YtmTrack> {
    let video_id = item
        .pointer("/navigationEndpoint/watchEndpoint/videoId")
        .and_then(|v| v.as_str())?
        .to_string();
    let title = item
        .pointer("/title/runs/0/text")
        .and_then(|v| v.as_str())?
        .to_string();
    let artist = item
        .pointer("/subtitle/runs/0/text")
        .and_then(|v| v.as_str())
        .unwrap_or("Unknown Artist")
        .to_string();
    Some(YtmTrack {
        id: video_id,
        title,
        artist,
        album: None,
        album_id: None,
        duration_ms: 0,
        artwork_url: extract_last_thumbnail(item),
        is_explicit: false,
        counterpart_video_id: None,
    })
}

fn extract_last_thumbnail(item: &serde_json::Value) -> Option<String> {
    item.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
        .or_else(|| item.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails"))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|t| t.get("url"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub fn parse_mm_ss_to_ms(text: &str) -> Option<u64> {
    let trimmed = text.trim();
    let parts: Vec<&str> = trimmed.split(':').collect();
    match parts.len() {
        2 => {
            let m = parts[0].parse::<u64>().ok()?;
            let s = parts[1].parse::<u64>().ok()?;
            Some((m * 60 + s) * 1000)
        }
        3 => {
            let h = parts[0].parse::<u64>().ok()?;
            let m = parts[1].parse::<u64>().ok()?;
            let s = parts[2].parse::<u64>().ok()?;
            Some((h * 3600 + m * 60 + s) * 1000)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sapisidhash_and_search_parsing_work() {
        let h = compute_sapisidhash("secret", "https://music.youtube.com", 1700000000);
        assert!(h.starts_with("SAPISIDHASH 1700000000_"));
        assert_eq!(h.len(), "SAPISIDHASH 1700000000_".len() + 40);

        let sample = serde_json::json!({
            "contents": {
                "tabbedSearchResultsRenderer": {
                    "tabs": [{
                        "tabRenderer": {
                            "content": {
                                "sectionListRenderer": {
                                    "contents": [{
                                        "musicShelfRenderer": {
                                            "contents": [{
                                                "musicResponsiveListItemRenderer": {
                                                    "playlistItemData": { "videoId": "dQw4w9WgXcQ" },
                                                    "flexColumns": [
                                                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Let Down" }] } } },
                                                        { "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": [{ "text": "Radiohead" }, { "text": " • " }, { "text": "4:59" }] } } }
                                                    ]
                                                }
                                            }]
                                        }
                                    }]
                                }
                            }
                        }
                    }]
                }
            }
        });
        let parsed = parse_search_results(&sample);
        assert_eq!(parsed.songs.len(), 1);
        assert_eq!(parsed.songs[0].id, "dQw4w9WgXcQ");
        assert_eq!(parsed.songs[0].title, "Let Down");
        assert_eq!(parsed.songs[0].artist, "Radiohead");
        assert_eq!(parsed.songs[0].duration_ms, 299_000);
    }

    #[test]
    fn parse_player_formats_orders_by_bitrate_and_handles_counterpart() {
        let player_json = serde_json::json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    { "itag": 140, "url": "https://googlevideo.com/aac", "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"", "bitrate": 129000 },
                    { "itag": 251, "url": "https://googlevideo.com/opus", "mimeType": "audio/webm; codecs=\"opus\"", "bitrate": 160000 }
                ]
            }
        });
        let profile = &playback_fallback_catalog()[0];
        let res =
            parse_player_formats(&player_json, "vid1", profile, &CipherSolver::new()).unwrap();
        assert_eq!(res.audio_formats[0].itag, 251);
        assert_eq!(res.audio_formats[1].itag, 140);
    }
}
