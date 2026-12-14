use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncGranularity {
    None,
    Line,
    WordSyllable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineAlignment {
    Start,
    End,
    Center,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LyricSpan {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub is_word_start: bool,
    pub is_background: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LyricLine {
    pub id: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub spans: Vec<LyricSpan>,
    pub background_text: Option<String>,
    pub background_spans: Vec<LyricSpan>,
    pub background_translation: Option<String>,
    pub agent: Option<String>,
    pub alignment: LineAlignment,
    pub transliteration: Option<String>,
    pub translation: Option<String>,
    pub is_instrumental: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsDocument {
    pub track_key: String,
    pub provider_id: String,
    pub provider_name: String,
    pub granularity: SyncGranularity,
    pub lines: Vec<LyricLine>,
    pub raw_content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsQuery {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u64,
    pub isrc: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsProviderConfig {
    pub id: String,
    pub display_name: String,
    pub enabled: bool,
    pub priority: usize,
    pub custom_base_url: Option<String>,
}

pub fn default_provider_configs() -> Vec<LyricsProviderConfig> {
    vec![
        ("bini", "BiniLyrics", true),
        ("lrc_red", "lrc.red", true),
        ("better_lyrics", "BetterLyrics", true),
        ("lyrics_plus", "LyricsPlus", true),
        ("simpmusic", "SimpMusic", true),
        ("unison", "Unison", true),
        ("lrclib", "LRCLIB", true),
        ("kugou", "KuGou", true),
        ("megalobiz", "Megalobiz", false),
        ("genius", "Genius", true),
        ("youtube", "YouTube Music", true),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (id, name, enabled))| LyricsProviderConfig {
        id: id.into(),
        display_name: name.into(),
        enabled,
        priority: i,
        custom_base_url: None,
    })
    .collect()
}
