use anyhow::{anyhow, Result};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonSettingOption {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonSettingDef {
    pub key: String,
    #[serde(default)]
    pub r#type: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub help: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub options: Vec<AddonSettingOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub resources: Vec<String>,
    #[serde(default = "default_true")]
    pub allow_downloads: bool,
    #[serde(default)]
    pub check_valid_lossless: bool,
    #[serde(default)]
    pub bitchord_auth: bool,
    #[serde(default)]
    pub settings: Vec<AddonSettingDef>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonTrackResult {
    pub id: String,
    #[serde(default)]
    pub source_id: Option<String>,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub duration: Option<u64>,
    #[serde(default)]
    pub duration_sec: Option<u64>,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub isrc: Option<String>,
    #[serde(default)]
    pub audio_quality: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub stream_url: Option<String>,
    #[serde(default)]
    pub artwork_url: Option<String>,
    #[serde(default)]
    pub sample_rate_hz: Option<u32>,
    #[serde(default)]
    pub bit_depth: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonStreamInfo {
    pub url: String,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub codec: Option<String>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub bit_depth: Option<u32>,
    #[serde(default)]
    pub bitrate_kbps: Option<u32>,
    #[serde(default)]
    pub encrypted: Option<Value>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub headers: HashMap<String, String>,
}

pub fn normalize_addon_base(input: &str) -> String {
    let trimmed = input.trim().trim_end_matches('/');
    if trimmed.ends_with(".json") {
        if let Some((prefix, _)) = trimmed.rsplit_once('/') {
            return prefix.to_string();
        }
    }
    trimmed.to_string()
}

pub async fn fetch_addon_manifest(
    http: &reqwest::Client,
    raw_url: &str,
) -> Result<(String, AddonManifest)> {
    let base = normalize_addon_base(raw_url);
    let manifest_url = format!("{base}/manifest.json");
    let raw: Value = http
        .get(&manifest_url)
        .timeout(std::time::Duration::from_secs(15))
        .header("Accept", "application/json")
        .header("User-Agent", "BitChord/v1.0.0")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let manifest = parse_manifest_value(&raw)?;
    Ok((base, manifest))
}

pub fn parse_manifest_value(raw: &Value) -> Result<AddonManifest> {
    let id = raw
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("manifest missing id"))?;
    let name = raw
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&id)
        .to_string();
    let resources: Vec<String> = raw
        .get("resources")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let allow_downloads = parse_bool_flag(raw.get("allowDownloads"), true);
    let check_valid_lossless = parse_bool_flag(raw.get("checkValidLossless"), false);
    let bitchord_auth = parse_bool_flag(raw.get("bitchordAuth"), false);
    let settings: Vec<AddonSettingDef> = raw
        .get("settings")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    Ok(AddonManifest {
        id,
        name,
        version: raw
            .get("version")
            .and_then(|v| v.as_str())
            .map(String::from),
        description: raw
            .get("description")
            .and_then(|v| v.as_str())
            .map(String::from),
        icon: raw.get("icon").and_then(|v| v.as_str()).map(String::from),
        resources,
        allow_downloads,
        check_valid_lossless,
        bitchord_auth,
        settings,
    })
}

fn parse_bool_flag(v: Option<&Value>, default_val: bool) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.trim().to_lowercase().as_str(), "1" | "true" | "yes"),
        _ => default_val,
    }
}

pub async fn search_addon_tracks(
    http: &reqwest::Client,
    base_url: &str,
    manifest: &AddonManifest,
    settings_values: &HashMap<String, String>,
    title: &str,
    artist: &str,
) -> Result<Vec<AddonTrackResult>> {
    let q = format!("{title} {artist}").trim().to_string();
    let mut url = reqwest::Url::parse(&format!("{}/search", normalize_addon_base(base_url)))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("q", &q);
        pairs.append_pair("title", title);
        pairs.append_pair("artist", artist);
        for s in &manifest.settings {
            if let Some(val) = settings_values.get(&s.key) {
                pairs.append_pair(&s.key, val);
            } else if let Some(def) = s.default.as_ref().and_then(|v| v.as_str()) {
                pairs.append_pair(&s.key, def);
            }
        }
    }

    let json: Value = http
        .get(url)
        .timeout(std::time::Duration::from_secs(20))
        .header("Accept", "application/json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let tracks: Vec<AddonTrackResult> = json
        .get("tracks")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    Ok(tracks)
}

pub fn pick_best_addon_match<'a>(
    candidates: &'a [AddonTrackResult],
    title: &str,
    artist: &str,
    duration_ms: u64,
) -> Option<&'a AddonTrackResult> {
    let t_low = title.to_lowercase();
    let a_low = artist.to_lowercase();
    let target_s = duration_ms as i64 / 1000;

    candidates
        .iter()
        .filter_map(|c| {
            let ct = c.title.to_lowercase();
            let ca = c.artist.to_lowercase();
            let mut score = 0i32;
            if ct == t_low {
                score += 60;
            } else if ct.contains(&t_low) || t_low.contains(&ct) {
                score += 30;
            }
            if ca == a_low {
                score += 40;
            } else if ca.contains(&a_low) || a_low.contains(&ca) {
                score += 20;
            }
            let dur_s = c.duration.or(c.duration_sec).unwrap_or(0) as i64;
            if target_s > 0 && dur_s > 0 {
                let diff = (dur_s - target_s).abs();
                if diff <= 3 {
                    score += 25;
                } else if diff > 15 {
                    score -= 30;
                }
            }
            (score >= 45).then_some((score, c))
        })
        .max_by_key(|(s, _)| *s)
        .map(|(_, c)| c)
}

pub async fn resolve_addon_stream(
    http: &reqwest::Client,
    base_url: &str,
    manifest: &AddonManifest,
    settings_values: &HashMap<String, String>,
    track_id: &str,
) -> Result<AddonStreamInfo> {
    let enc_id = urlencoding::encode(track_id);
    let mut url = reqwest::Url::parse(&format!(
        "{}/stream/{enc_id}",
        normalize_addon_base(base_url)
    ))?;
    {
        let mut pairs = url.query_pairs_mut();
        for s in &manifest.settings {
            if let Some(val) = settings_values.get(&s.key) {
                pairs.append_pair(&s.key, val);
            } else if let Some(def) = s.default.as_ref().and_then(|v| v.as_str()) {
                pairs.append_pair(&s.key, def);
            }
        }
    }

    let raw: Value = http
        .get(url)
        .timeout(std::time::Duration::from_secs(20))
        .header("Accept", "application/json")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    if let Some(err) = raw.get("error").and_then(|v| v.as_str()) {
        if !err.trim().is_empty() {
            return Err(anyhow!("addon stream error: {err}"));
        }
    }
    let info: AddonStreamInfo = serde_json::from_value(raw)?;
    if let Some(enc) = &info.encrypted {
        let is_encrypted = match enc {
            Value::Bool(b) => *b,
            Value::String(s) => !s.is_empty() && !s.eq_ignore_ascii_case("none"),
            _ => false,
        };
        if is_encrypted {
            return Err(anyhow!("addon stream is DRM encrypted"));
        }
    }
    if info.url.trim().is_empty() {
        return Err(anyhow!("addon stream missing url"));
    }
    Ok(info)
}

pub fn build_addon_proof_message(host: &str, timestamp_ms: i64, token: &str) -> String {
    let token_hash =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()));
    format!(
        "bitchord-addon-proof/v1\n{}\n{}\n{}",
        host.to_lowercase(),
        timestamp_ms,
        token_hash
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_bitchord_manifest_and_matches_tracks() {
        let manifest_json = serde_json::json!({
            "id": "com.example.tidal",
            "name": "Tidal Lossless",
            "version": "1.2.0",
            "resources": ["search", "stream"],
            "allowDownloads": 1,
            "checkValidLossless": 1,
            "settings": [{
                "key": "quality",
                "type": "select",
                "label": "Quality",
                "default": "flac",
                "options": [{ "value": "flac", "label": "Lossless FLAC" }]
            }]
        });
        let m = parse_manifest_value(&manifest_json).unwrap();
        assert_eq!(m.id, "com.example.tidal");
        assert!(m.allow_downloads);
        assert!(m.check_valid_lossless);
        assert_eq!(m.settings.len(), 1);

        let search_json = serde_json::json!({
            "tracks": [{
                "id": "tidal:58990515",
                "title": "Let Down",
                "artist": "Radiohead",
                "duration": 299,
                "format": "flac"
            }]
        });
        let tracks: Vec<AddonTrackResult> =
            serde_json::from_value(search_json["tracks"].clone()).unwrap();
        let best = pick_best_addon_match(&tracks, "Let Down", "Radiohead", 299_000).unwrap();
        assert_eq!(best.id, "tidal:58990515");
    }
}
