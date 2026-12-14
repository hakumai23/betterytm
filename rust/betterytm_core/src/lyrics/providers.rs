use super::model::{
    LineAlignment, LyricLine, LyricSpan, LyricsDocument, LyricsProviderConfig, LyricsQuery,
    SyncGranularity,
};
use super::parser_lrc::parse_lrc_or_plain;
use super::parser_ttml::{insert_instrumental_gaps, parse_ttml};
use crate::innertube::InnerTubeClient;
use anyhow::{anyhow, Result};
use base64::Engine;
use regex::Regex;

pub const LYRICS_USER_AGENT: &str = "BitChord (https://github.com/bitchord)";
pub const GENIUS_USER_AGENT: &str = "BitChord";

const LYRICSPLUS_DEFAULT_MIRRORS: &[&str] = &[
    "https://lyricsplus.prjktla.my.id",
    "https://lyricsplus.binimum.org",
    "https://lyricsplus.prjktla.workers.dev",
    "https://lyricsplus-seven.vercel.app",
    "https://lyrics-plus-backend.vercel.app",
    "https://lyricsplus.atomix.one",
];

pub fn clean_track_title(raw: &str) -> String {
    let re = Regex::new(
        r"(?i)\s*[\(\[]\s*(?:official\s*(?:music\s*)?video|official\s*audio|lyric\s*video|lyrics|audio|mv|hd|4k|remastered(?:\s*\d{4})?|feat\.?[^\)\]]*|ft\.?[^\)\]]*)\s*[\)\]]",
    )
    .unwrap();
    let stripped = re.replace_all(raw, "");
    let feat_re = Regex::new(r"(?i)\s+(?:feat\.|ft\.|featuring)\s+.*$").unwrap();
    feat_re.replace(&stripped, "").trim().to_string()
}

pub fn clean_artist_name(raw: &str) -> String {
    raw.split([',', '&', '•'])
        .next()
        .unwrap_or(raw)
        .trim()
        .to_string()
}

pub async fn fetch_from_provider(
    http: &reqwest::Client,
    ytm: Option<&InnerTubeClient>,
    cfg: &LyricsProviderConfig,
    query: &LyricsQuery,
) -> Result<LyricsDocument> {
    match cfg.id.as_str() {
        "bini" => fetch_bini(http, cfg, query).await,
        "lrc_red" => fetch_lrc_red(http, cfg, query).await,
        "better_lyrics" => fetch_better_lyrics(http, cfg, query).await,
        "lyrics_plus" => fetch_lyrics_plus(http, cfg, query).await,
        "simpmusic" => fetch_simpmusic(http, cfg, query).await,
        "unison" => fetch_unison(http, cfg, query).await,
        "lrclib" => fetch_lrclib(http, cfg, query).await,
        "kugou" => fetch_kugou(http, cfg, query).await,
        "megalobiz" => fetch_megalobiz(http, cfg, query).await,
        "genius" => fetch_genius(http, cfg, query).await,
        "youtube" => {
            let client = ytm.ok_or_else(|| anyhow!("youtube client unavailable"))?;
            fetch_youtube_transcript(client, query).await
        }
        other => Err(anyhow!("unknown lyrics provider: {other}")),
    }
}

fn lyrics_get(http: &reqwest::Client, url: &str) -> reqwest::RequestBuilder {
    http.get(url)
        .timeout(std::time::Duration::from_secs(6))
        .header("User-Agent", LYRICS_USER_AGENT)
        .header("Accept", "application/json")
}

// 1. BiniLyrics
async fn fetch_bini(
    http: &reqwest::Client,
    cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let base = cfg
        .custom_base_url
        .as_deref()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .unwrap_or("https://lrc.red/api/v1");

    let title = clean_track_title(&q.title);
    let artist = clean_artist_name(&q.artist);
    let secs = q.duration_ms / 1000;
    let url = if let Some(isrc) = q.isrc.as_deref().filter(|s| !s.trim().is_empty()) {
        format!("{base}/?isrc={}", urlencoding::encode(isrc))
    } else {
        let mut u = format!(
            "{base}/?track={}&artist={}",
            urlencoding::encode(&title),
            urlencoding::encode(&artist)
        );
        if let Some(album) = q.album.as_deref().filter(|s| !s.is_empty()) {
            u.push_str(&format!("&album={}", urlencoding::encode(album)));
        }
        if secs > 0 {
            u.push_str(&format!("&duration={secs}"));
        }
        u
    };

    let json: serde_json::Value = lyrics_get(http, &url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let lyrics_url = json
        .pointer("/results/0/lyricsUrl")
        .and_then(|v| v.as_str())
        .filter(|u| u.starts_with("https://"))
        .ok_or_else(|| anyhow!("BiniLyrics no valid HTTPS lyricsUrl"))?;
    let raw = http
        .get(lyrics_url)
        .timeout(std::time::Duration::from_secs(6))
        .header("User-Agent", LYRICS_USER_AGENT)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    sniff_and_parse_lyrics(&raw, &q.video_id, "bini", "BiniLyrics")
        .ok_or_else(|| anyhow!("BiniLyrics parse failed"))
}

// 2. lrc.red
async fn fetch_lrc_red(
    http: &reqwest::Client,
    cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let base = cfg
        .custom_base_url
        .as_deref()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .unwrap_or("https://lrc.red");
    let isrc_re = Regex::new(r"^[A-Z]{2}[A-Z0-9]{3}\d{7}$").unwrap();

    if let Some(isrc) = q
        .isrc
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| isrc_re.is_match(s))
    {
        let url = format!("{base}/s/{isrc}.ttml");
        if let Ok(resp) = http
            .get(&url)
            .timeout(std::time::Duration::from_secs(6))
            .header("User-Agent", LYRICS_USER_AGENT)
            .header("Accept", "application/ttml+xml, text/xml, */*")
            .send()
            .await
        {
            if resp.status().is_success() {
                let raw = resp.text().await?;
                if let Some(doc) = sniff_and_parse_lyrics(&raw, &q.video_id, "lrc_red", "lrc.red") {
                    return Ok(doc);
                }
            }
        }
    }

    let query_str = format!(
        "{} {}",
        clean_track_title(&q.title),
        clean_artist_name(&q.artist)
    );
    let search_url = format!("{base}/search.json?q={}", urlencoding::encode(&query_str));
    let json: serde_json::Value = lyrics_get(http, &search_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let target_secs = q.duration_ms as f64 / 1000.0;
    let best_isrc = select_lrc_red_best(&json, &q.title, &q.artist, target_secs)
        .ok_or_else(|| anyhow!("lrc.red no matching hit"))?;

    let ttml_url = format!("{base}/s/{best_isrc}.ttml");
    let raw = http
        .get(&ttml_url)
        .timeout(std::time::Duration::from_secs(6))
        .header("User-Agent", LYRICS_USER_AGENT)
        .header("Accept", "application/ttml+xml, text/xml, */*")
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    sniff_and_parse_lyrics(&raw, &q.video_id, "lrc_red", "lrc.red")
        .ok_or_else(|| anyhow!("lrc.red parse failed"))
}

pub fn select_lrc_red_best(
    json: &serde_json::Value,
    title: &str,
    artist: &str,
    target_secs: f64,
) -> Option<String> {
    let isrc_re = Regex::new(r"^[A-Z]{2}[A-Z0-9]{3}\d{7}$").unwrap();
    let hits = json.get("hits")?.as_array()?;
    let core_title = clean_track_title(title).to_lowercase();
    let artist_token = clean_artist_name(artist).to_lowercase();

    hits.iter()
        .filter_map(|h| {
            let isrc = h.get("isrc")?.as_str()?;
            if !isrc_re.is_match(isrc) {
                return None;
            }
            let ht = h.get("title")?.as_str()?.to_lowercase();
            let ha = h.get("artist")?.as_str()?.to_lowercase();
            let dur = h.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if !ht.contains(&core_title) && !core_title.contains(&clean_track_title(&ht)) {
                return None;
            }
            if !artist_token.is_empty()
                && !ha.contains(&artist_token)
                && !artist_token.contains(&ha)
            {
                return None;
            }
            let delta = if target_secs > 0.0 && dur > 0.0 {
                (dur - target_secs).abs()
            } else {
                0.0
            };
            if target_secs > 0.0 && dur > 0.0 && delta > 3.0 {
                return None;
            }
            Some((delta, isrc.to_string()))
        })
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(_, isrc)| isrc)
}

// 3. BetterLyrics
async fn fetch_better_lyrics(
    http: &reqwest::Client,
    cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let base = cfg
        .custom_base_url
        .as_deref()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .unwrap_or("https://lyrics-api.boidu.dev");
    let title = clean_track_title(&q.title);
    let artist = clean_artist_name(&q.artist);
    let secs = q.duration_ms / 1000;

    let mut params = format!(
        "s={}&a={}",
        urlencoding::encode(&title),
        urlencoding::encode(&artist)
    );
    if secs > 0 {
        params.push_str(&format!("&d={secs}"));
    }
    if let Some(al) = q.album.as_deref().filter(|s| !s.is_empty()) {
        params.push_str(&format!("&al={}", urlencoding::encode(al)));
    }

    for path in ["getLyrics", "qq/getLyrics"] {
        let url = format!("{base}/{path}?{params}");
        if let Ok(resp) = lyrics_get(http, &url).send().await {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    if let Some(doc) = parse_better_lyrics_json(&json, &q.video_id) {
                        return Ok(doc);
                    }
                }
            }
        }
    }
    Err(anyhow!("BetterLyrics no match"))
}

pub fn parse_better_lyrics_json(
    json: &serde_json::Value,
    track_key: &str,
) -> Option<LyricsDocument> {
    if json.get("isError").and_then(|v| v.as_bool()) == Some(true)
        || json.get("ok").and_then(|v| v.as_bool()) == Some(false)
    {
        return None;
    }
    if json
        .get("error")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty())
    {
        return None;
    }
    let raw = extract_provider_lyrics_string(json)?;
    let unescaped = raw
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"");
    // Handle QRC wrapped in <QrcInfos>...<Lyric_1 ... LyricContent="..."/>
    if unescaped.contains("LyricContent=\"") {
        let re = Regex::new(r#"LyricContent="([^"]+)""#).unwrap();
        if let Some(cap) = re.captures(&unescaped) {
            let content = cap.get(1)?.as_str();
            return sniff_and_parse_lyrics(content, track_key, "better_lyrics", "BetterLyrics");
        }
    }
    sniff_and_parse_lyrics(&unescaped, track_key, "better_lyrics", "BetterLyrics")
}

fn extract_provider_lyrics_string(val: &serde_json::Value) -> Option<String> {
    const KEYS: &[&str] = &[
        "ttml",
        "ttmlContent",
        "lyrics",
        "lrc",
        "content",
        "text",
        "plainLyrics",
        "syncedLyrics",
        "line",
        "lines",
        "lyric",
        "data",
        "result",
        "response",
        "metadata",
        "words",
    ];
    match val {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        serde_json::Value::Object(map) => {
            for k in KEYS {
                if let Some(v) = map.get(*k) {
                    if let Some(found) = extract_provider_lyrics_string(v) {
                        return Some(found);
                    }
                }
            }
            None
        }
        serde_json::Value::Array(arr) => arr.iter().find_map(extract_provider_lyrics_string),
        _ => None,
    }
}

// 4. LyricsPlus (mirrors + /v2/lyrics/get JSON syllabus)
async fn fetch_lyrics_plus(
    http: &reqwest::Client,
    cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let mirrors: Vec<String> = if let Some(custom) = cfg
        .custom_base_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        vec![custom.trim_end_matches('/').to_string()]
    } else {
        LYRICSPLUS_DEFAULT_MIRRORS
            .iter()
            .map(|s| (*s).to_string())
            .collect()
    };

    let title = clean_track_title(&q.title);
    let artist = clean_artist_name(&q.artist);
    let secs = q.duration_ms / 1000;
    let mut qs = format!(
        "title={}&artist={}",
        urlencoding::encode(&title),
        urlencoding::encode(&artist)
    );
    if secs > 0 {
        qs.push_str(&format!("&duration={secs}"));
    }
    if let Some(al) = q.album.as_deref().filter(|s| !s.is_empty()) {
        qs.push_str(&format!("&album={}", urlencoding::encode(al)));
    }
    if let Some(isrc) = q.isrc.as_deref().filter(|s| !s.is_empty()) {
        qs.push_str(&format!("&isrc={}", urlencoding::encode(isrc)));
    }

    for host in mirrors {
        let url = format!("{host}/v2/lyrics/get?{qs}");
        if let Ok(resp) = lyrics_get(http, &url).send().await {
            if resp.status().is_success() {
                if let Ok(json) = resp.json::<serde_json::Value>().await {
                    if let Some(doc) = parse_lyrics_plus_json(&json, &q.video_id) {
                        return Ok(doc);
                    }
                }
            }
        }
    }
    Err(anyhow!("LyricsPlus no match across mirrors"))
}

pub fn parse_lyrics_plus_json(json: &serde_json::Value, track_key: &str) -> Option<LyricsDocument> {
    let arr = json.get("lyrics")?.as_array()?;
    let mut lines = Vec::new();
    for item in arr {
        let start = item.get("time").and_then(|v| v.as_u64()).unwrap_or(0);
        let dur = item
            .get("duration")
            .and_then(|v| v.as_u64())
            .unwrap_or(3000);
        let text = item
            .get("text")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mut spans = Vec::new();
        if let Some(syls) = item.get("syllabus").and_then(|v| v.as_array()) {
            for s in syls {
                let st = s.get("time").and_then(|v| v.as_u64()).unwrap_or(start);
                let sd = s.get("duration").and_then(|v| v.as_u64()).unwrap_or(200);
                let txt = s.get("text").and_then(|v| v.as_str()).unwrap_or("");
                if !txt.is_empty() {
                    spans.push(LyricSpan {
                        text: txt.to_string(),
                        start_ms: st,
                        end_ms: st + sd,
                        is_word_start: true,
                        is_background: false,
                    });
                }
            }
        }
        let singer = item
            .pointer("/element/singer")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let align = if item
            .pointer("/element")
            .and_then(|v| v.as_array())
            .is_some_and(|a| {
                a.iter()
                    .any(|x| x.as_str() == Some("opposite") || x.as_str() == Some("right"))
            }) {
            LineAlignment::End
        } else {
            LineAlignment::Start
        };

        if !text.is_empty() {
            lines.push(LyricLine {
                id: lines.len(),
                start_ms: start,
                end_ms: start + dur,
                text,
                spans,
                background_text: None,
                background_spans: Vec::new(),
                background_translation: None,
                agent: singer,
                alignment: align,
                transliteration: None,
                translation: None,
                is_instrumental: false,
            });
        }
    }
    if lines.is_empty() {
        return None;
    }
    let has_words = lines.iter().any(|l| l.spans.len() > 1);
    insert_instrumental_gaps(&mut lines);
    Some(LyricsDocument {
        track_key: track_key.to_string(),
        provider_id: "lyrics_plus".into(),
        provider_name: "LyricsPlus".into(),
        granularity: if has_words {
            SyncGranularity::WordSyllable
        } else {
            SyncGranularity::Line
        },
        lines,
        raw_content: json.to_string(),
    })
}

// 5. SimpMusic
async fn fetch_simpmusic(
    http: &reqwest::Client,
    cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let base = cfg
        .custom_base_url
        .as_deref()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .unwrap_or("https://api-lyrics.simpmusic.org/v1");
    let url = format!("{base}/{}", urlencoding::encode(&q.video_id));
    let json: serde_json::Value = lyrics_get(http, &url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    parse_simpmusic_json(&json, &q.video_id, q.duration_ms)
        .ok_or_else(|| anyhow!("SimpMusic no matching lyrics"))
}

pub fn parse_simpmusic_json(
    json: &serde_json::Value,
    track_key: &str,
    duration_ms: u64,
) -> Option<LyricsDocument> {
    let target_s = duration_ms as i64 / 1000;
    let items = json.get("data")?.as_array()?;
    let best = items.iter().find(|item| {
        let d = item
            .get("duration")
            .or_else(|| item.get("durationSeconds"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        target_s == 0 || d == 0 || (d - target_s).abs() <= 10
    })?;
    let raw = best
        .get("richSyncLyrics")
        .or_else(|| best.get("syncedLyrics"))
        .or_else(|| best.get("plainLyrics"))
        .or_else(|| best.get("plainLyric"))
        .and_then(|v| v.as_str())?;
    let unescaped = raw.replace("&lt;", "<").replace("&gt;", ">");
    sniff_and_parse_lyrics(&unescaped, track_key, "simpmusic", "SimpMusic")
}

// 6. Unison
async fn fetch_unison(
    http: &reqwest::Client,
    cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let base = cfg
        .custom_base_url
        .as_deref()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .unwrap_or("https://unison.boidu.dev");
    let title = clean_track_title(&q.title);
    let artist = clean_artist_name(&q.artist);
    let secs = q.duration_ms / 1000;
    let mut url = format!(
        "{base}/lyrics?song={}&artist={}",
        urlencoding::encode(&title),
        urlencoding::encode(&artist)
    );
    if let Some(al) = q.album.as_deref().filter(|s| !s.is_empty()) {
        url.push_str(&format!("&album={}", urlencoding::encode(al)));
    }
    if secs > 0 {
        url.push_str(&format!("&duration={secs}"));
    }
    let json: serde_json::Value = lyrics_get(http, &url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let raw = json
        .pointer("/data/lyrics")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("Unison empty"))?;
    sniff_and_parse_lyrics(raw, &q.video_id, "unison", "Unison")
        .ok_or_else(|| anyhow!("Unison parse failed"))
}

// 7. LRCLIB
async fn fetch_lrclib(
    http: &reqwest::Client,
    cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let base = cfg
        .custom_base_url
        .as_deref()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .unwrap_or("https://lrclib.net/api");
    let title = clean_track_title(&q.title);
    let artist = clean_artist_name(&q.artist);
    let secs = q.duration_ms / 1000;

    let get_url = if secs > 0 {
        format!(
            "{base}/get?track_name={}&artist_name={}&duration={secs}",
            urlencoding::encode(&title),
            urlencoding::encode(&artist)
        )
    } else {
        format!(
            "{base}/get?track_name={}&artist_name={}",
            urlencoding::encode(&title),
            urlencoding::encode(&artist)
        )
    };
    if let Ok(resp) = lyrics_get(http, &get_url).send().await {
        if resp.status().is_success() {
            if let Ok(json) = resp.json::<serde_json::Value>().await {
                if let Some(doc) = parse_lrclib_track(&json, &q.video_id) {
                    return Ok(doc);
                }
            }
        }
    }

    let search_url = format!(
        "{base}/search?track_name={}&artist_name={}",
        urlencoding::encode(&title),
        urlencoding::encode(&artist)
    );
    let arr: serde_json::Value = lyrics_get(http, &search_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    parse_lrclib_search_array(&arr, &q.video_id, secs as f64)
        .ok_or_else(|| anyhow!("LRCLIB no match"))
}

pub fn parse_lrclib_track(json: &serde_json::Value, track_key: &str) -> Option<LyricsDocument> {
    if json.get("instrumental").and_then(|v| v.as_bool()) == Some(true) {
        return None;
    }
    let raw = json
        .get("syncedLyrics")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            json.get("plainLyrics")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
        })?;
    sniff_and_parse_lyrics(raw, track_key, "lrclib", "LRCLIB")
}

pub fn parse_lrclib_search_array(
    arr: &serde_json::Value,
    track_key: &str,
    target_secs: f64,
) -> Option<LyricsDocument> {
    let items = arr.as_array()?;
    let best = items
        .iter()
        .filter(|item| {
            item.get("syncedLyrics")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.trim().is_empty())
                || item
                    .get("plainLyrics")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| !s.trim().is_empty())
        })
        .min_by(|a, b| {
            let sync_a = a
                .get("syncedLyrics")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.is_empty());
            let sync_b = b
                .get("syncedLyrics")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.is_empty());
            match sync_b.cmp(&sync_a) {
                std::cmp::Ordering::Equal => {
                    let da = (a.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0)
                        - target_secs)
                        .abs();
                    let db = (b.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0)
                        - target_secs)
                        .abs();
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                }
                other => other,
            }
        })?;
    parse_lrclib_track(best, track_key)
}

// 8. KuGou (3-step search -> lyric search -> base64 download)
async fn fetch_kugou(
    http: &reqwest::Client,
    _cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let title = clean_track_title(&q.title);
    let artist = clean_artist_name(&q.artist);
    let keyword = format!("{title} - {artist}");
    let secs = (q.duration_ms / 1000) as i64;

    let song_url = format!(
        "https://mobileservice.kugou.com/api/v3/search/song?version=9108&plat=0&pagesize=8&showtype=0&keyword={}",
        urlencoding::encode(&keyword)
    );
    let song_json: serde_json::Value = lyrics_get(http, &song_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let hash = song_json
        .pointer("/data/info")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|item| {
                let d = item.get("duration").and_then(|v| v.as_i64()).unwrap_or(0);
                if secs == 0 || d == 0 || (d - secs).abs() <= 8 {
                    item.get("hash")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                } else {
                    None
                }
            })
        });

    let lrc_search_url = if let Some(h) = hash {
        format!(
            "https://lyrics.kugou.com/search?ver=1&man=yes&client=pc&hash={}",
            urlencoding::encode(&h)
        )
    } else {
        format!(
            "https://lyrics.kugou.com/search?ver=1&man=yes&client=pc&keyword={}&duration={}",
            urlencoding::encode(&keyword),
            q.duration_ms
        )
    };
    let lrc_json: serde_json::Value = lyrics_get(http, &lrc_search_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let cand = lrc_json
        .pointer("/candidates/0")
        .ok_or_else(|| anyhow!("KuGou no candidates"))?;
    let id = cand
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("missing id"))?;
    let key = cand
        .get("accesskey")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("missing accesskey"))?;

    let dl_url = format!(
        "https://lyrics.kugou.com/download?fmt=lrc&charset=utf8&client=pc&ver=1&id={}&accesskey={}",
        urlencoding::encode(id),
        urlencoding::encode(key)
    );
    let dl_json: serde_json::Value = lyrics_get(http, &dl_url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    parse_kugou_download_json(&dl_json, &q.video_id).ok_or_else(|| anyhow!("KuGou parse failed"))
}

pub fn parse_kugou_download_json(
    json: &serde_json::Value,
    track_key: &str,
) -> Option<LyricsDocument> {
    let b64 = json.get("content")?.as_str()?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?;
    let raw = String::from_utf8(bytes).ok()?;
    if raw.contains("纯音乐") && raw.contains("欣赏") {
        return None;
    }
    let credit_re = Regex::new(r"^\[[^\]]+\][^\[]+[:：].+$").unwrap();
    let cleaned: String = raw
        .lines()
        .filter(|l| !credit_re.is_match(l.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    parse_lrc_or_plain(&cleaned, track_key, "kugou", "KuGou")
}

// 9. Megalobiz
async fn fetch_megalobiz(
    http: &reqwest::Client,
    cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let base = cfg
        .custom_base_url
        .as_deref()
        .map(|s| s.trim_end_matches('/'))
        .filter(|s| !s.is_empty())
        .unwrap_or("https://www.megalobiz.com");
    let qry = format!(
        "{} {}",
        clean_artist_name(&q.artist),
        clean_track_title(&q.title)
    );
    let search_url = format!("{base}/searchall?qry={}", urlencoding::encode(&qry));
    let html = http
        .get(&search_url)
        .timeout(std::time::Duration::from_secs(6))
        .header("User-Agent", LYRICS_USER_AGENT)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let link_re = Regex::new(r#"href=["'](/lrc/maker/download/[^"']+)["']"#).unwrap();
    let rel = link_re
        .captures(&html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .ok_or_else(|| anyhow!("Megalobiz no download link"))?;
    let page_html = http
        .get(format!("{base}{rel}"))
        .timeout(std::time::Duration::from_secs(6))
        .header("User-Agent", LYRICS_USER_AGENT)
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    parse_megalobiz_html(&page_html, &q.video_id).ok_or_else(|| anyhow!("Megalobiz parse failed"))
}

pub fn parse_megalobiz_html(html: &str, track_key: &str) -> Option<LyricsDocument> {
    let span_re = Regex::new(r#"(?s)id=["']lrc_[^"']*_details["'][^>]*>(.*?)</span>"#).unwrap();
    let inner = span_re.captures(html)?.get(1)?.as_str();
    let with_newlines = Regex::new(r"(?i)<br\s*/?>")
        .unwrap()
        .replace_all(inner, "\n");
    let stripped = Regex::new(r"<[^>]+>")
        .unwrap()
        .replace_all(&with_newlines, "");
    parse_lrc_or_plain(&stripped, track_key, "megalobiz", "Megalobiz")
}

// 10. Genius (requires `User-Agent: BitChord` to avoid Cloudflare 403)
async fn fetch_genius(
    http: &reqwest::Client,
    _cfg: &LyricsProviderConfig,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let title = clean_track_title(&q.title);
    let artist = clean_artist_name(&q.artist);
    let search_url = format!(
        "https://genius.com/api/search/multi?q={}",
        urlencoding::encode(&format!("{title} {artist}"))
    );
    let json: serde_json::Value = http
        .get(&search_url)
        .timeout(std::time::Duration::from_secs(6))
        .header("User-Agent", GENIUS_USER_AGENT)
        .header("Accept", "application/json")
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let song_url = select_genius_best_url(&json, &title, &artist)
        .filter(|u| u.starts_with("https://genius.com/"))
        .ok_or_else(|| anyhow!("Genius no matching song"))?;

    let html = http
        .get(&song_url)
        .timeout(std::time::Duration::from_secs(6))
        .header("User-Agent", GENIUS_USER_AGENT)
        .header("Accept", "text/html")
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    parse_genius_html(&html, &q.video_id).ok_or_else(|| anyhow!("Genius HTML parse failed"))
}

pub fn select_genius_best_url(
    json: &serde_json::Value,
    title: &str,
    artist: &str,
) -> Option<String> {
    let sections = json.pointer("/response/sections")?.as_array()?;
    let t_low = title.to_lowercase();
    let a_low = artist.to_lowercase();

    let mut best: Option<(i32, String)> = None;
    for sec in sections {
        let Some(hits) = sec.get("hits").and_then(|v| v.as_array()) else {
            continue;
        };
        for hit in hits {
            let Some(res) = hit.get("result") else {
                continue;
            };
            let ht = res
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let ha = res
                .get("artist_names")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_lowercase();
            let url = res.get("url").and_then(|v| v.as_str()).unwrap_or("");
            if url.is_empty() {
                continue;
            }
            let mut score = 0i32;
            if ht == t_low {
                score += 50;
            } else if ht.contains(&t_low) || t_low.contains(&ht) {
                score += 25;
            }
            if ha == a_low {
                score += 40;
            } else if ha.contains(&a_low) || a_low.contains(&ha) {
                score += 20;
            }
            for bad in [
                "translation",
                "türkçe",
                "turkce",
                "polskie-tlumaczenie",
                "tracklist",
                "album-art",
            ] {
                if ht.contains(bad) || url.to_lowercase().contains(bad) {
                    score -= 40;
                }
            }
            if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
                best = Some((score, url.to_string()));
            }
        }
    }
    best.filter(|(s, _)| *s >= 15).map(|(_, u)| u)
}

pub fn parse_genius_html(html: &str, track_key: &str) -> Option<LyricsDocument> {
    let open_re = Regex::new(r#"<div[^>]*data-lyrics-container=["']true["'][^>]*>"#).unwrap();
    let div_tag_re = Regex::new(r#"(?i)<(/?)div\b[^>]*>"#).unwrap();
    let mut combined = String::new();
    for m in open_re.find_iter(html) {
        let content_start = m.end();
        let rest = &html[content_start..];
        let mut depth = 1usize;
        let mut content_end = rest.len();
        for tag_cap in div_tag_re.captures_iter(rest) {
            let full = tag_cap.get(0).unwrap();
            let is_close = !tag_cap.get(1).unwrap().as_str().is_empty();
            if is_close {
                depth -= 1;
                if depth == 0 {
                    content_end = full.start();
                    break;
                }
            } else if !full.as_str().ends_with("/>") {
                depth += 1;
            }
        }
        combined.push_str(&rest[..content_end]);
        combined.push('\n');
    }
    if combined.is_empty() {
        return None;
    }
    let no_exclude =
        Regex::new(r#"(?s)<[^>]*data-exclude-from-selection=["']true["'][^>]*>.*?</[^>]+>"#)
            .unwrap()
            .replace_all(&combined, "");
    let with_br = Regex::new(r"(?i)<br\s*/?>")
        .unwrap()
        .replace_all(&no_exclude, "\n");
    let stripped = Regex::new(r"<[^>]+>").unwrap().replace_all(&with_br, "");
    let unescaped = stripped
        .replace("&#x27;", "'")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">");
    let clean = Regex::new(r"(?m)\d*You might also like|\d*Embed$")
        .unwrap()
        .replace_all(unescaped.trim(), "");

    parse_lrc_or_plain(&clean, track_key, "genius", "Genius")
}

// 11. YouTube Music transcript fallback
async fn fetch_youtube_transcript(
    ytm: &InnerTubeClient,
    q: &LyricsQuery,
) -> Result<LyricsDocument> {
    let cues = ytm.fetch_transcript_lines(&q.video_id).await?;
    if cues.is_empty() {
        return Err(anyhow!("YouTube transcript empty"));
    }
    let mut lines: Vec<LyricLine> = cues
        .into_iter()
        .enumerate()
        .map(|(i, (start, end, text))| LyricLine {
            id: i,
            start_ms: start,
            end_ms: end,
            text,
            spans: Vec::new(),
            background_text: None,
            background_spans: Vec::new(),
            background_translation: None,
            agent: None,
            alignment: LineAlignment::Start,
            transliteration: None,
            translation: None,
            is_instrumental: false,
        })
        .collect();
    insert_instrumental_gaps(&mut lines);
    Ok(LyricsDocument {
        track_key: q.video_id.clone(),
        provider_id: "youtube".into(),
        provider_name: "YouTube Music".into(),
        granularity: SyncGranularity::Line,
        lines,
        raw_content: String::new(),
    })
}

pub fn sniff_and_parse_lyrics(
    raw: &str,
    track_key: &str,
    provider_id: &str,
    provider_name: &str,
) -> Option<LyricsDocument> {
    let trimmed = raw.trim();
    if trimmed.contains("<tt") || trimmed.contains("</p>") {
        if let Some(doc) = parse_ttml(trimmed, track_key, provider_id, provider_name) {
            return Some(doc);
        }
    }
    parse_lrc_or_plain(trimmed, track_key, provider_id, provider_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_normalization_strips_video_and_feat_noise() {
        assert_eq!(
            clean_track_title("Let Down (Official Music Video) (Remastered 2017)"),
            "Let Down"
        );
        assert_eq!(clean_track_title("Creep feat. Someone"), "Creep");
        assert_eq!(clean_artist_name("Radiohead, Thom Yorke"), "Radiohead");
    }

    #[test]
    fn mocked_provider_parsers_handle_all_shapes() {
        // lrc.red best selection
        let lrcred_json = serde_json::json!({
            "hits": [
                { "isrc": "GBAYE9701374", "title": "Let Down", "artist": "Radiohead", "duration": 299.0 },
                { "isrc": "US1234567890", "title": "Wrong", "artist": "Other", "duration": 200.0 }
            ]
        });
        assert_eq!(
            select_lrc_red_best(&lrcred_json, "Let Down", "Radiohead", 298.5).as_deref(),
            Some("GBAYE9701374")
        );

        // BetterLyrics TTML JSON
        let bl_json = serde_json::json!({
            "ttml": "<tt><body><div><p begin='1s' end='3s'><span>Hi</span></p></div></body></tt>"
        });
        assert!(parse_better_lyrics_json(&bl_json, "t1").is_some());

        // LyricsPlus JSON syllabus
        let lp_json = serde_json::json!({
            "lyrics": [{
                "time": 1000,
                "duration": 2000,
                "text": "Hello world",
                "syllabus": [
                    { "time": 1000, "duration": 800, "text": "Hello " },
                    { "time": 1800, "duration": 1000, "text": "world" }
                ]
            }]
        });
        let lp_doc = parse_lyrics_plus_json(&lp_json, "t1").unwrap();
        assert_eq!(lp_doc.granularity, SyncGranularity::WordSyllable);

        // SimpMusic
        let simp_json = serde_json::json!({
            "success": true,
            "data": [{ "duration": 240, "syncedLyrics": "[00:05.00]Line one\n" }]
        });
        assert!(parse_simpmusic_json(&simp_json, "t1", 240_000).is_some());

        // LRCLIB
        let lrclib_arr = serde_json::json!([
            { "duration": 240.0, "plainLyrics": "plain" },
            { "duration": 241.0, "syncedLyrics": "[00:02.00]synced line\n" }
        ]);
        let ldoc = parse_lrclib_search_array(&lrclib_arr, "t1", 240.0).unwrap();
        assert_eq!(ldoc.granularity, SyncGranularity::Line);

        // KuGou base64
        let encoded = base64::engine::general_purpose::STANDARD.encode("[00:10.00]Kugou line\n");
        let kg_json = serde_json::json!({ "content": encoded });
        assert!(parse_kugou_download_json(&kg_json, "t1").is_some());

        // Megalobiz HTML
        let mega_html = r#"<span id="lrc_99_details">[00:01.00]Mega line<br/>[00:04.00]Two</span>"#;
        assert!(parse_megalobiz_html(mega_html, "t1").is_some());

        // Genius search + HTML
        let genius_search = serde_json::json!({
            "response": {
                "sections": [{
                    "hits": [{
                        "result": { "title": "Let Down", "artist_names": "Radiohead", "url": "https://genius.com/Radiohead-let-down-lyrics" }
                    }]
                }]
            }
        });
        assert_eq!(
            select_genius_best_url(&genius_search, "Let Down", "Radiohead").as_deref(),
            Some("https://genius.com/Radiohead-let-down-lyrics")
        );
        let g_html = r#"<div data-lyrics-container="true">First line<br/>Second line12Embed</div>"#;
        let gdoc = parse_genius_html(g_html, "t1").unwrap();
        assert_eq!(gdoc.lines[1].text, "Second line");
    }
}
