use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const BOTGUARD_REQUEST_KEY: &str = "O43z0dpjhgX20SCx4KAo";

fn resolve_botguard_api_key() -> Result<String> {
    std::env::var("BETTERYTM_BOTGUARD_API_KEY")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| anyhow!("BETTERYTM_BOTGUARD_API_KEY not configured"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PoTokenEntry {
    pub token: String,
    pub binding: String, // visitor_data or video_id
    pub minted_at_epoch_s: i64,
    pub ttl_seconds: i64,
}

impl PoTokenEntry {
    pub fn is_valid(&self, now_s: i64) -> bool {
        !self.token.is_empty() && now_s < self.minted_at_epoch_s + self.ttl_seconds
    }
}

#[derive(Clone, Default)]
pub struct PoTokenManager {
    cache: Arc<Mutex<HashMap<String, PoTokenEntry>>>,
    external_provider_url: Arc<Mutex<Option<String>>>,
}

impl PoTokenManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_external_provider_url(&self, url: Option<String>) {
        let cleaned = url.and_then(|u| {
            let trimmed = u.trim().trim_end_matches('/').to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });
        *self
            .external_provider_url
            .lock()
            .expect("potoken url mutex") = cleaned;
    }

    pub fn external_provider_url(&self) -> Option<String> {
        self.external_provider_url
            .lock()
            .expect("potoken url mutex")
            .clone()
    }

    /// L1: Store PO token minted by app WebView (WKWebView on iOS / WebKitGTK on Linux)
    pub fn set_webview_token(&self, binding: &str, token: &str, ttl_seconds: i64) {
        if token.trim().is_empty() {
            return;
        }
        let now = chrono::Utc::now().timestamp();
        self.cache.lock().expect("potoken cache").insert(
            binding.to_string(),
            PoTokenEntry {
                token: token.trim().to_string(),
                binding: binding.to_string(),
                minted_at_epoch_s: now,
                ttl_seconds: ttl_seconds.max(60),
            },
        );
    }

    pub fn get_cached_token(&self, binding: &str) -> Option<String> {
        let now = chrono::Utc::now().timestamp();
        let guard = self.cache.lock().expect("potoken cache");
        guard
            .get(binding)
            .filter(|e| e.is_valid(now))
            .map(|e| e.token.clone())
    }

    /// L1 + L2 lookup: returns cached WebView token, else queries configured external provider
    /// (compatible with `bgutil-ytdlp-pot-provider` POST `/get_pot`).
    pub async fn resolve_token(
        &self,
        client: &reqwest::Client,
        binding: &str,
        bypass_cache: bool,
    ) -> Option<String> {
        if !bypass_cache {
            if let Some(tok) = self.get_cached_token(binding) {
                return Some(tok);
            }
        }
        let ext_url = self.external_provider_url()?;
        if let Ok(tok) = fetch_external_po_token(client, &ext_url, binding).await {
            self.set_webview_token(binding, &tok, 6 * 3600);
            return Some(tok);
        }
        None
    }

    /// Calls BotGuard Create challenge endpoint (used if native JS challenge runner executes it)
    pub async fn create_botguard_challenge(
        &self,
        client: &reqwest::Client,
    ) -> Result<serde_json::Value> {
        let api_key = resolve_botguard_api_key()?;
        let body = serde_json::json!([BOTGUARD_REQUEST_KEY]);
        let resp = client
            .post("https://www.youtube.com/api/jnn/v1/Create")
            .header("Content-Type", "application/json+protobuf")
            .header("x-goog-api-key", api_key)
            .header("x-user-agent", "grpc-web-javascript/0.1")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;
        Ok(resp)
    }

    pub async fn generate_integrity_token(
        &self,
        client: &reqwest::Client,
        bg_response: &str,
    ) -> Result<serde_json::Value> {
        let api_key = resolve_botguard_api_key()?;
        let body = serde_json::json!([BOTGUARD_REQUEST_KEY, bg_response]);
        let resp = client
            .post("https://www.youtube.com/api/jnn/v1/GenerateIT")
            .header("Content-Type", "application/json+protobuf")
            .header("x-goog-api-key", api_key)
            .header("x-user-agent", "grpc-web-javascript/0.1")
            .json(&body)
            .send()
            .await?
            .error_for_status()?
            .json::<serde_json::Value>()
            .await?;
        Ok(resp)
    }
}

async fn fetch_external_po_token(
    client: &reqwest::Client,
    base_url: &str,
    binding: &str,
) -> Result<String> {
    let endpoint = format!("{base_url}/get_pot");
    let body = serde_json::json!({
        "content_binding": binding,
        "bypass_cache": false
    });
    let json: serde_json::Value = client
        .post(&endpoint)
        .timeout(std::time::Duration::from_secs(8))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    json.get("poToken")
        .or_else(|| json.get("po_token"))
        .or_else(|| json.get("token"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("external PO token response missing token field"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_cache_respects_ttl_and_url_trim() {
        let mgr = PoTokenManager::new();
        mgr.set_external_provider_url(Some(" http://127.0.0.1:4416/ ".into()));
        assert_eq!(
            mgr.external_provider_url().as_deref(),
            Some("http://127.0.0.1:4416")
        );

        mgr.set_webview_token("visitor_1", "tok_abc", 120);
        assert_eq!(
            mgr.get_cached_token("visitor_1").as_deref(),
            Some("tok_abc")
        );
    }
}
