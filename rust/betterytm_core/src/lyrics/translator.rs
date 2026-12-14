use super::model::LyricLine;
use crate::storage::{AppStorage, StoredLyricsTranslation};
use anyhow::{anyhow, Result};
use futures_util::stream::{self, StreamExt};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

pub const MAX_BATCH_CHARS: usize = 3_500;
pub const MAX_PARALLEL_REQUESTS: usize = 2;
pub const CALL_TIMEOUT_SECS: u64 = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TranslationBackendKind {
    GoogleTranslate,
    OpenAiCompatible {
        endpoint: String,
        api_key: String,
        model: String,
    },
    Gemini {
        api_key: String,
        model: String,
    },
}

#[derive(Debug, Clone)]
pub struct TextSlot {
    pub line_idx: usize,
    pub is_bg: bool,
    pub was_bracketed_header: bool,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationOutput {
    pub target_lang: String,
    pub detected_source_lang: Option<String>,
    pub same_language: bool,
    pub lines: Vec<LyricLine>,
}

pub fn normalize_lang_tag(tag: &str) -> String {
    let base = tag.trim().to_ascii_lowercase().replace('_', "-");
    let primary = base.split('-').next().unwrap_or(&base);
    match primary {
        "iw" => "he".into(),
        "in" => "id".into(),
        "ji" => "yi".into(),
        _ => base,
    }
}

fn lang_matches_primary(a: &str, b: &str) -> bool {
    let na = normalize_lang_tag(a);
    let nb = normalize_lang_tag(b);
    if na == nb {
        return true;
    }
    let pa = na.split('-').next().unwrap_or(&na);
    let pb = nb.split('-').next().unwrap_or(&nb);
    // Distinguish zh-hans / zh-cn vs zh-hant / zh-tw while collapsing regional variants (ja-JP == ja).
    if pa == "zh" && pb == "zh" {
        return na == nb;
    }
    pa == pb
}

fn is_safe_ai_endpoint(endpoint: &str) -> bool {
    let Ok(u) = url::Url::parse(endpoint.trim()) else {
        return false;
    };
    match u.scheme() {
        "https" => true,
        "http" => matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "::1")),
        _ => false,
    }
}

fn is_safe_model_name(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

pub fn build_slots(lines: &[LyricLine]) -> Vec<TextSlot> {
    let mut slots = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        if line.is_instrumental {
            continue;
        }
        let main = line.text.trim();
        if !main.is_empty() {
            let (clean, was_header) =
                if main.starts_with('[') && main.ends_with(']') && main.len() > 2 {
                    (main[1..main.len() - 1].to_string(), true)
                } else {
                    (main.to_string(), false)
                };
            slots.push(TextSlot {
                line_idx: idx,
                is_bg: false,
                was_bracketed_header: was_header,
                text: clean,
            });
        }
        if let Some(bg) = &line.background_text {
            let bgt = bg.trim();
            if !bgt.is_empty() {
                slots.push(TextSlot {
                    line_idx: idx,
                    is_bg: true,
                    was_bracketed_header: false,
                    text: bgt.to_string(),
                });
            }
        }
    }
    slots
}

pub fn chunk_slots_to_batches(slots: &[TextSlot]) -> Vec<Vec<TextSlot>> {
    let mut batches = Vec::new();
    let mut current: Vec<TextSlot> = Vec::new();
    let mut current_chars = 0usize;

    for slot in slots {
        let extra = if current.is_empty() {
            slot.text.chars().count()
        } else {
            slot.text.chars().count() + 8 // `\n\uE0000000\uE001\n`
        };
        if !current.is_empty() && current_chars + extra > MAX_BATCH_CHARS {
            batches.push(std::mem::take(&mut current));
            current_chars = 0;
        }
        current_chars += if current.is_empty() {
            slot.text.chars().count()
        } else {
            slot.text.chars().count() + 8
        };
        current.push(slot.clone());
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

pub fn join_batch_with_pua_delimiters(batch: &[TextSlot]) -> String {
    let mut out = String::new();
    for (i, slot) in batch.iter().enumerate() {
        if i > 0 {
            out.push_str(&format!("\n\u{E000}{i:04}\u{E001}\n"));
        }
        out.push_str(&slot.text);
    }
    out
}

pub fn split_pua_response(raw: &str, expected_count: usize) -> Option<Vec<String>> {
    let sep_re = Regex::new(r"\u{E000}[^\u{E000}\u{E001}]*[\u{E000}\u{E001}]").unwrap();
    let parts: Vec<String> = sep_re.split(raw).map(|s| s.trim().to_string()).collect();
    if parts.len() != expected_count || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    Some(parts)
}

pub fn is_predominantly_latin(text: &str) -> bool {
    let mut latin = 0usize;
    let mut letters = 0usize;
    for ch in text.chars() {
        if ch.is_alphabetic() {
            letters += 1;
            if ch.is_ascii_alphabetic() || ('\u{00C0}'..='\u{024F}').contains(&ch) {
                latin += 1;
            }
        }
    }
    letters > 0 && latin * 10 >= letters * 7
}

#[allow(clippy::too_many_arguments)]
pub async fn translate_lyrics(
    http: &reqwest::Client,
    storage: &AppStorage,
    track_key: &str,
    provider_id: &str,
    lines: &[LyricLine],
    target_lang: &str,
    backend: &TranslationBackendKind,
    cancel: CancellationToken,
) -> Result<TranslationOutput> {
    let norm_target = normalize_lang_tag(target_lang);
    let slots = build_slots(lines);
    if slots.is_empty() {
        return Ok(TranslationOutput {
            target_lang: norm_target,
            detected_source_lang: None,
            same_language: true,
            lines: lines.to_vec(),
        });
    }

    // Check SQLite cache keyed by SHA-256 of track + target + slots
    let cache_hash = compute_slots_hash(track_key, &norm_target, &slots);
    if let Ok(Some(cached)) = storage.get_cached_translation(&cache_hash, provider_id, &norm_target)
    {
        if let Ok(saved_map) = serde_json::from_str::<
            HashMap<usize, (Option<String>, Option<String>)>,
        >(&cached.translation_json)
        {
            let mut merged = lines.to_vec();
            for (idx, (main_t, bg_t)) in saved_map {
                if let Some(line) = merged.get_mut(idx) {
                    line.translation = main_t;
                    line.background_translation = bg_t;
                }
            }
            return Ok(TranslationOutput {
                target_lang: norm_target,
                detected_source_lang: None,
                same_language: false,
                lines: merged,
            });
        }
    }

    let batches = chunk_slots_to_batches(&slots);
    let lang_weights = std::sync::Arc::new(Mutex::new(HashMap::<String, usize>::new()));

    let translated_batches = stream::iter(batches.into_iter().enumerate())
        .map(|(batch_idx, batch)| {
            let http = http.clone();
            let norm_target = norm_target.clone();
            let backend = backend.clone();
            let cancel = cancel.clone();
            let lang_weights = std::sync::Arc::clone(&lang_weights);
            async move {
                if cancel.is_cancelled() {
                    return Err(anyhow!("translation cancelled"));
                }
                let fut = translate_single_batch(&http, &batch, &norm_target, &backend, &lang_weights);
                tokio::select! {
                    _ = cancel.cancelled() => Err(anyhow!("translation cancelled")),
                    res = tokio::time::timeout(std::time::Duration::from_secs(CALL_TIMEOUT_SECS), fut) => {
                        match res {
                            Ok(inner) => inner.map(|parts| (batch_idx, batch, parts)),
                            Err(_) => Err(anyhow!("translation request timed out")),
                        }
                    }
                }
            }
        })
        .buffer_unordered(MAX_PARALLEL_REQUESTS)
        .collect::<Vec<_>>()
        .await;

    let mut ordered_results: Vec<(usize, Vec<TextSlot>, Vec<String>)> = Vec::new();
    for res in translated_batches {
        ordered_results.push(res?);
    }
    ordered_results.sort_by_key(|(idx, _, _)| *idx);

    let dominant_src = {
        let weights = lang_weights.lock().await;
        weights
            .iter()
            .max_by_key(|(_, w)| *w)
            .map(|(l, _)| l.clone())
    };
    if let Some(ref src) = dominant_src {
        if lang_matches_primary(src, &norm_target) {
            return Ok(TranslationOutput {
                target_lang: norm_target,
                detected_source_lang: Some(src.clone()),
                same_language: true,
                lines: lines.to_vec(),
            });
        }
    }

    let mut out_lines = lines.to_vec();
    let mut cache_map: HashMap<usize, (Option<String>, Option<String>)> = HashMap::new();

    for (_, batch, parts) in ordered_results {
        for (slot, part) in batch.into_iter().zip(parts) {
            let final_text = if slot.was_bracketed_header {
                format!("[{part}]")
            } else {
                part
            };
            if let Some(line) = out_lines.get_mut(slot.line_idx) {
                let entry = cache_map.entry(slot.line_idx).or_insert_with(|| {
                    (
                        line.translation.clone(),
                        line.background_translation.clone(),
                    )
                });
                if slot.is_bg {
                    line.background_translation = Some(final_text.clone());
                    entry.1 = Some(final_text);
                } else {
                    line.translation = Some(final_text.clone());
                    entry.0 = Some(final_text);
                }
            }
        }
    }

    if let Ok(json) = serde_json::to_string(&cache_map) {
        let _ = storage.cache_lyrics_translation(&StoredLyricsTranslation {
            track_key: cache_hash,
            provider_id: provider_id.to_string(),
            target_lang: norm_target.clone(),
            translation_json: json,
            updated_at: chrono::Utc::now().timestamp(),
        });
    }

    Ok(TranslationOutput {
        target_lang: norm_target,
        detected_source_lang: dominant_src,
        same_language: false,
        lines: out_lines,
    })
}

async fn translate_single_batch(
    http: &reqwest::Client,
    batch: &[TextSlot],
    target_lang: &str,
    backend: &TranslationBackendKind,
    lang_weights: &Mutex<HashMap<String, usize>>,
) -> Result<Vec<String>> {
    let payload = join_batch_with_pua_delimiters(batch);
    match backend {
        TranslationBackendKind::GoogleTranslate => {
            let (mut translated, detected) =
                call_google_translate(http, &payload, "auto", target_lang, "t").await?;
            let mut parts = split_pua_response(&translated, batch.len())
                .ok_or_else(|| anyhow!("google translate delimiter mismatch"))?;

            if let Some(ref src) = detected {
                let norm_src = normalize_lang_tag(src);
                if !lang_matches_primary(&norm_src, target_lang) && is_predominantly_latin(&payload)
                {
                    let unchanged_chars: usize = batch
                        .iter()
                        .zip(&parts)
                        .filter(|(s, p)| s.text.eq_ignore_ascii_case(p))
                        .map(|(s, _)| s.text.chars().count())
                        .sum();
                    let total_chars: usize = batch.iter().map(|s| s.text.chars().count()).sum();
                    if unchanged_chars * 3 >= total_chars.max(1) {
                        if let Ok(native) = call_google_input_tools(http, &payload, &norm_src).await
                        {
                            if let Ok((retried, _)) =
                                call_google_translate(http, &native, &norm_src, target_lang, "t")
                                    .await
                            {
                                translated = retried;
                                if let Some(p2) = split_pua_response(&translated, batch.len()) {
                                    parts = p2;
                                }
                            }
                        }
                    }
                }
                let mut w = lang_weights.lock().await;
                *w.entry(norm_src).or_insert(0) += payload.chars().count();
            }
            Ok(parts)
        }
        TranslationBackendKind::OpenAiCompatible {
            endpoint,
            api_key,
            model,
        } => {
            if !is_safe_ai_endpoint(endpoint) {
                return Err(anyhow!("invalid AI endpoint scheme/host"));
            }
            if !is_safe_model_name(model) {
                return Err(anyhow!("invalid AI model name"));
            }
            let url = format!("{}/chat/completions", endpoint.trim_end_matches('/'));
            let prompt = format!(
                "Translate each lyric line separated by `\u{E000}NNNN\u{E001}` markers into `{target_lang}`. Preserve every `\u{E000}NNNN\u{E001}` marker verbatim and output ONLY the translated lines with markers."
            );
            let body = serde_json::json!({
                "model": model,
                "temperature": 0.2,
                "messages": [
                    { "role": "system", "content": prompt },
                    { "role": "user", "content": payload }
                ]
            });
            let json: serde_json::Value = http
                .post(&url)
                .bearer_auth(api_key)
                .json(&body)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let content = json
                .pointer("/choices/0/message/content")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("OpenAI response missing content"))?;
            split_pua_response(content, batch.len())
                .ok_or_else(|| anyhow!("AI translation delimiter mismatch"))
        }
        TranslationBackendKind::Gemini { api_key, model } => {
            if !is_safe_model_name(model) {
                return Err(anyhow!("invalid Gemini model name"));
            }
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            );
            let prompt = format!(
                "Translate the following lyric segments into `{target_lang}` while preserving the exact `\u{E000}NNNN\u{E001}` marker lines between segments:\n\n{payload}"
            );
            let body = serde_json::json!({
                "contents": [{ "parts": [{ "text": prompt }] }]
            });
            let json: serde_json::Value = http
                .post(&url)
                .header("x-goog-api-key", api_key)
                .json(&body)
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            let content = json
                .pointer("/candidates/0/content/parts/0/text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("Gemini response missing text"))?;
            split_pua_response(content, batch.len())
                .ok_or_else(|| anyhow!("Gemini translation delimiter mismatch"))
        }
    }
}

pub async fn call_google_translate(
    http: &reqwest::Client,
    payload: &str,
    source_lang: &str,
    target_lang: &str,
    dt: &str, // "t" for translation, "rm" for romanization
) -> Result<(String, Option<String>)> {
    let form = [
        ("client", "dict-chrome-ex"),
        ("sl", source_lang),
        ("tl", target_lang),
        ("dt", dt),
        ("q", payload),
    ];
    let json: serde_json::Value = http
        .post("https://translate.googleapis.com/translate_a/single")
        .header("User-Agent", "BitChord/1.7.1")
        .header("Accept", "application/json")
        .form(&form)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let seg_idx = if dt == "rm" { 3 } else { 0 };
    let mut joined = String::new();
    if let Some(arr) = json.get(0).and_then(|v| v.as_array()) {
        for seg in arr {
            if let Some(s) = seg.get(seg_idx).and_then(|v| v.as_str()) {
                joined.push_str(s);
            }
        }
    }
    if joined.trim().is_empty() {
        return Err(anyhow!("empty google translate result"));
    }
    let detected = json.get(2).and_then(|v| v.as_str()).map(|s| s.to_string());
    Ok((joined, detected))
}

async fn call_google_input_tools(
    http: &reqwest::Client,
    payload: &str,
    source_lang: &str,
) -> Result<String> {
    let itc = format!("{source_lang}-t-i0-und");
    let form = [
        ("text", payload),
        ("itc", itc.as_str()),
        ("num", "1"),
        ("cp", "0"),
        ("cs", "1"),
        ("ie", "utf-8"),
        ("oe", "utf-8"),
    ];
    let json: serde_json::Value = http
        .post("https://inputtools.google.com/request")
        .header("User-Agent", "BitChord/1.7.1")
        .form(&form)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let candidate = json
        .pointer("/1/0/1/0")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("inputtools missing candidate"))?;
    Ok(candidate.to_string())
}

fn compute_slots_hash(track_key: &str, target: &str, slots: &[TextSlot]) -> String {
    let mut h = Sha256::new();
    h.update(track_key.as_bytes());
    h.update(b"\x00");
    h.update(target.as_bytes());
    for s in slots {
        h.update(b"\x00");
        h.update(s.text.as_bytes());
    }
    hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::model::LineAlignment;

    #[test]
    fn pua_batch_splitting_and_3500_char_limit_work() {
        let mut lines = Vec::new();
        for i in 0..80 {
            lines.push(LyricLine {
                id: i,
                start_ms: i as u64 * 1000,
                end_ms: i as u64 * 1000 + 800,
                text: format!(
                    "Line number {i} with some extra lyric words to reach batch boundary"
                ),
                spans: vec![],
                background_text: (i % 10 == 0).then(|| "(ooh)".to_string()),
                background_spans: vec![],
                background_translation: None,
                agent: None,
                alignment: LineAlignment::Start,
                transliteration: None,
                translation: None,
                is_instrumental: i % 15 == 0,
            });
        }
        let slots = build_slots(&lines);
        // Instrumental lines skipped
        assert!(slots.iter().all(|s| !lines[s.line_idx].is_instrumental));

        let batches = chunk_slots_to_batches(&slots);
        assert!(batches.len() >= 2);
        for b in &batches {
            let joined = join_batch_with_pua_delimiters(b);
            assert!(joined.chars().count() <= MAX_BATCH_CHARS);
            // Simulate zh-CN rewriting \uE001 to \uE000
            let corrupted = joined.replace('\u{E001}', "\u{E000}");
            let restored = split_pua_response(&corrupted, b.len()).unwrap();
            assert_eq!(restored.len(), b.len());
        }
    }

    #[test]
    fn language_tag_normalization_maps_legacy_codes() {
        assert_eq!(normalize_lang_tag("iw-IL"), "he");
        assert_eq!(normalize_lang_tag("in"), "id");
        assert_eq!(normalize_lang_tag("ja-JP"), "ja-jp");
    }
}
