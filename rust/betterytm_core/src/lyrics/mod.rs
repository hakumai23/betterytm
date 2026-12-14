pub mod model;
pub mod parser_lrc;
pub mod parser_ttml;
pub mod providers;
pub mod translator;

use crate::innertube::InnerTubeClient;
use crate::storage::{AppStorage, StoredLyricsCache};
use anyhow::{anyhow, Result};
use model::{default_provider_configs, LyricsDocument, LyricsProviderConfig, LyricsQuery};
use providers::fetch_from_provider;
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;
use translator::{translate_lyrics, TranslationBackendKind, TranslationOutput};

const SETTINGS_PROVIDERS_KEY: &str = "lyrics_providers_config_v1";

#[derive(Clone)]
pub struct LyricsRepository {
    http: reqwest::Client,
    storage: AppStorage,
    providers: Arc<Mutex<Vec<LyricsProviderConfig>>>,
}

impl LyricsRepository {
    pub fn new(http: reqwest::Client, storage: AppStorage) -> Self {
        let loaded = storage
            .get_setting(SETTINGS_PROVIDERS_KEY)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str::<Vec<LyricsProviderConfig>>(&s).ok())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(default_provider_configs);

        Self {
            http,
            storage,
            providers: Arc::new(Mutex::new(loaded)),
        }
    }

    pub fn list_providers(&self) -> Vec<LyricsProviderConfig> {
        let mut list = self.providers.lock().expect("providers mutex").clone();
        list.sort_by_key(|p| p.priority);
        list
    }

    pub fn save_providers(&self, mut configs: Vec<LyricsProviderConfig>) -> Result<()> {
        configs.sort_by_key(|p| p.priority);
        let json = serde_json::to_string(&configs)?;
        self.storage.set_setting(SETTINGS_PROVIDERS_KEY, &json)?;
        *self.providers.lock().expect("providers mutex") = configs;
        Ok(())
    }

    /// Resolves lyrics across configured enabled providers with SQLite persistence.
    /// If `forced_provider_id` is `Some(id)`, skips cache and queries that provider directly.
    pub async fn get_lyrics(
        &self,
        ytm: Option<&InnerTubeClient>,
        query: &LyricsQuery,
        forced_provider_id: Option<&str>,
    ) -> Result<LyricsDocument> {
        let track_key = if query.video_id.trim().is_empty() {
            format!("{}::{}", query.artist, query.title)
        } else {
            query.video_id.clone()
        };

        if let Some(pid) = forced_provider_id {
            let cfg = self
                .list_providers()
                .into_iter()
                .find(|p| p.id == pid)
                .ok_or_else(|| anyhow!("provider not found: {pid}"))?;
            // Fetch fresh from the explicitly requested provider instead of returning stale cache.
            if let Ok(doc) = fetch_from_provider(&self.http, ytm, &cfg, query).await {
                self.persist_doc(&track_key, &doc);
                return Ok(doc);
            }
            if let Ok(Some(cached)) = self.storage.get_cached_lyrics(&track_key, pid) {
                if let Ok(doc) = serde_json::from_str::<LyricsDocument>(&cached.parsed_json) {
                    return Ok(doc);
                }
            }
            return Err(anyhow!("provider {pid} failed and no cached entry exists"));
        }

        let ordered: Vec<LyricsProviderConfig> = self
            .list_providers()
            .into_iter()
            .filter(|p| p.enabled)
            .collect();

        if let Ok(Some(cached)) = self.storage.get_any_cached_lyrics(&track_key) {
            if ordered.iter().any(|p| p.id == cached.provider_id) {
                if let Ok(doc) = serde_json::from_str::<LyricsDocument>(&cached.parsed_json) {
                    return Ok(doc);
                }
            }
        }

        let mut last_err = anyhow!("no enabled lyrics providers succeeded");
        for cfg in ordered {
            match fetch_from_provider(&self.http, ytm, &cfg, query).await {
                Ok(doc) => {
                    self.persist_doc(&track_key, &doc);
                    return Ok(doc);
                }
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    pub async fn translate_document(
        &self,
        doc: &LyricsDocument,
        target_lang: &str,
        backend: &TranslationBackendKind,
        cancel: CancellationToken,
    ) -> Result<TranslationOutput> {
        translate_lyrics(
            &self.http,
            &self.storage,
            &doc.track_key,
            &doc.provider_id,
            &doc.lines,
            target_lang,
            backend,
            cancel,
        )
        .await
    }

    fn persist_doc(&self, track_key: &str, doc: &LyricsDocument) {
        if let Ok(parsed_json) = serde_json::to_string(doc) {
            let _ = self.storage.cache_lyrics(&StoredLyricsCache {
                track_key: track_key.to_string(),
                provider_id: doc.provider_id.clone(),
                format: format!("{:?}", doc.granularity),
                raw_content: doc.raw_content.clone(),
                parsed_json,
                updated_at: chrono::Utc::now().timestamp(),
            });
        }
    }
}
