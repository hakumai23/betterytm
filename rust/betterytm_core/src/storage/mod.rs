pub mod downloader;

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredAccount {
    pub id: String,
    pub name: String,
    pub cookies_json: String,
    pub sapisid: String,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSourceModule {
    pub id: String,
    pub base_url: String,
    pub manifest_json: String,
    pub enabled: bool,
    pub priority: i32,
    pub settings_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredLyricsCache {
    pub track_key: String,
    pub provider_id: String,
    pub format: String,
    pub raw_content: String,
    pub parsed_json: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredLyricsTranslation {
    pub track_key: String,
    pub provider_id: String,
    pub target_lang: String,
    pub translation_json: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredDownload {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork_url: Option<String>,
    pub file_path: String,
    pub format: String,
    pub bitrate_kbps: u32,
    pub status: String,
    pub size_bytes: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredLocalTrack {
    pub id: String,
    pub file_path: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub source_kind: String, // "local" | "webdav"
    pub artwork_path: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredScrobbleItem {
    pub id: i64,
    pub service: String,
    pub payload_json: String,
    pub created_at: i64,
}

#[derive(Clone)]
pub struct AppStorage {
    conn: Arc<Mutex<Connection>>,
    data_dir: PathBuf,
}

impl AppStorage {
    pub fn open_in_dir(data_dir: impl AsRef<Path>) -> Result<Self> {
        let dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir).with_context(|| format!("create data dir {:?}", dir))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        }
        let db_path = dir.join("betterytm.sqlite");
        let conn = Connection::open(&db_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for suffix in ["", "-wal", "-shm"] {
                let p = dir.join(format!("betterytm.sqlite{suffix}"));
                if p.exists() {
                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
            data_dir: dir,
        };
        storage.migrate()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for suffix in ["-wal", "-shm"] {
                let p = storage.data_dir.join(format!("betterytm.sqlite{suffix}"));
                if p.exists() {
                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
                }
            }
        }
        Ok(storage)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let storage = Self {
            conn: Arc::new(Mutex::new(conn)),
            data_dir: std::env::temp_dir().join("betterytm_mem"),
        };
        storage.migrate()?;
        Ok(storage)
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.data_dir.join("downloads")
    }

    pub fn artwork_cache_dir(&self) -> PathBuf {
        self.data_dir.join("artwork")
    }

    fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS tracks (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                album TEXT NOT NULL DEFAULT '',
                album_id TEXT NOT NULL DEFAULT '',
                duration_ms INTEGER NOT NULL DEFAULT 0,
                artwork_url TEXT,
                isrc TEXT,
                source_kind TEXT NOT NULL DEFAULT 'ytm',
                extra_json TEXT NOT NULL DEFAULT '{}',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS playlists (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                artwork_url TEXT,
                source_kind TEXT NOT NULL DEFAULT 'local',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS playlist_tracks (
                playlist_id TEXT NOT NULL,
                position INTEGER NOT NULL,
                track_id TEXT NOT NULL,
                PRIMARY KEY (playlist_id, position),
                FOREIGN KEY (playlist_id) REFERENCES playlists(id) ON DELETE CASCADE,
                FOREIGN KEY (track_id) REFERENCES tracks(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS play_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id TEXT NOT NULL,
                played_at INTEGER NOT NULL,
                position_ms INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS queue_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                current_index INTEGER NOT NULL DEFAULT 0,
                position_ms INTEGER NOT NULL DEFAULT 0,
                shuffle INTEGER NOT NULL DEFAULT 0,
                repeat_mode TEXT NOT NULL DEFAULT 'off',
                queue_json TEXT NOT NULL DEFAULT '[]',
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS lyrics_cache (
                track_key TEXT NOT NULL,
                provider_id TEXT NOT NULL,
                format TEXT NOT NULL,
                raw_content TEXT NOT NULL,
                parsed_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (track_key, provider_id)
            );

            CREATE TABLE IF NOT EXISTS lyrics_translations (
                track_key TEXT NOT NULL,
                provider_id TEXT NOT NULL,
                target_lang TEXT NOT NULL,
                translation_json TEXT NOT NULL,
                updated_at INTEGER NOT NULL,
                PRIMARY KEY (track_key, provider_id, target_lang)
            );

            CREATE TABLE IF NOT EXISTS downloads (
                track_id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                album TEXT NOT NULL DEFAULT '',
                artwork_url TEXT,
                file_path TEXT NOT NULL,
                format TEXT NOT NULL,
                bitrate_kbps INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL,
                size_bytes INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS beat_analyses (
                track_id TEXT PRIMARY KEY,
                bpm REAL NOT NULL,
                analysis_json TEXT NOT NULL,
                analyzer_kind TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS source_modules (
                id TEXT PRIMARY KEY,
                base_url TEXT NOT NULL,
                manifest_json TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                priority INTEGER NOT NULL DEFAULT 0,
                settings_json TEXT NOT NULL DEFAULT '{}'
            );

            CREATE TABLE IF NOT EXISTS local_tracks (
                id TEXT PRIMARY KEY,
                file_path TEXT NOT NULL UNIQUE,
                title TEXT NOT NULL,
                artist TEXT NOT NULL,
                album TEXT NOT NULL DEFAULT '',
                duration_ms INTEGER NOT NULL DEFAULT 0,
                source_kind TEXT NOT NULL DEFAULT 'local',
                artwork_path TEXT,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS auth_accounts (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                cookies_json TEXT NOT NULL,
                sapisid TEXT NOT NULL,
                active INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS scrobble_queue (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                service TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            "#,
        )?;

        conn.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (1, strftime('%s','now'))",
            [],
        )?;
        Ok(())
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let val = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn upsert_account(&self, account: &StoredAccount) -> Result<()> {
        let mut conn = self.conn.lock().expect("sqlite mutex poisoned");
        let tx = conn.transaction()?;
        if account.active {
            tx.execute("UPDATE auth_accounts SET active = 0", [])?;
        }
        tx.execute(
            r#"
            INSERT INTO auth_accounts (id, name, cookies_json, sapisid, active)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                cookies_json = excluded.cookies_json,
                sapisid = excluded.sapisid,
                active = excluded.active
            "#,
            params![
                account.id,
                account.name,
                account.cookies_json,
                account.sapisid,
                if account.active { 1 } else { 0 }
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn active_account(&self) -> Result<Option<StoredAccount>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let row = conn
            .query_row(
                "SELECT id, name, cookies_json, sapisid, active FROM auth_accounts WHERE active = 1 LIMIT 1",
                [],
                |r| {
                    Ok(StoredAccount {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        cookies_json: r.get(2)?,
                        sapisid: r.get(3)?,
                        active: r.get::<_, i64>(4)? != 0,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn list_accounts(&self) -> Result<Vec<StoredAccount>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt =
            conn.prepare("SELECT id, name, cookies_json, sapisid, active FROM auth_accounts")?;
        let rows = stmt.query_map([], |r| {
            Ok(StoredAccount {
                id: r.get(0)?,
                name: r.get(1)?,
                cookies_json: r.get(2)?,
                sapisid: r.get(3)?,
                active: r.get::<_, i64>(4)? != 0,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn clear_active_account(&self) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute("UPDATE auth_accounts SET active = 0", [])?;
        Ok(())
    }

    pub fn cache_lyrics(&self, entry: &StoredLyricsCache) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO lyrics_cache (track_key, provider_id, format, raw_content, parsed_json, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(track_key, provider_id) DO UPDATE SET
                format = excluded.format,
                raw_content = excluded.raw_content,
                parsed_json = excluded.parsed_json,
                updated_at = excluded.updated_at
            "#,
            params![
                entry.track_key,
                entry.provider_id,
                entry.format,
                entry.raw_content,
                entry.parsed_json,
                entry.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_cached_lyrics(
        &self,
        track_key: &str,
        provider_id: &str,
    ) -> Result<Option<StoredLyricsCache>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let row = conn
            .query_row(
                "SELECT track_key, provider_id, format, raw_content, parsed_json, updated_at FROM lyrics_cache WHERE track_key = ?1 AND provider_id = ?2",
                params![track_key, provider_id],
                |r| {
                    Ok(StoredLyricsCache {
                        track_key: r.get(0)?,
                        provider_id: r.get(1)?,
                        format: r.get(2)?,
                        raw_content: r.get(3)?,
                        parsed_json: r.get(4)?,
                        updated_at: r.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn get_any_cached_lyrics(&self, track_key: &str) -> Result<Option<StoredLyricsCache>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let row = conn
            .query_row(
                "SELECT track_key, provider_id, format, raw_content, parsed_json, updated_at FROM lyrics_cache WHERE track_key = ?1 ORDER BY updated_at DESC LIMIT 1",
                params![track_key],
                |r| {
                    Ok(StoredLyricsCache {
                        track_key: r.get(0)?,
                        provider_id: r.get(1)?,
                        format: r.get(2)?,
                        raw_content: r.get(3)?,
                        parsed_json: r.get(4)?,
                        updated_at: r.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn cache_lyrics_translation(&self, entry: &StoredLyricsTranslation) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO lyrics_translations (track_key, provider_id, target_lang, translation_json, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(track_key, provider_id, target_lang) DO UPDATE SET
                translation_json = excluded.translation_json,
                updated_at = excluded.updated_at
            "#,
            params![
                entry.track_key,
                entry.provider_id,
                entry.target_lang,
                entry.translation_json,
                entry.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_cached_translation(
        &self,
        track_key: &str,
        provider_id: &str,
        target_lang: &str,
    ) -> Result<Option<StoredLyricsTranslation>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let row = conn
            .query_row(
                "SELECT track_key, provider_id, target_lang, translation_json, updated_at FROM lyrics_translations WHERE track_key = ?1 AND provider_id = ?2 AND target_lang = ?3",
                params![track_key, provider_id, target_lang],
                |r| {
                    Ok(StoredLyricsTranslation {
                        track_key: r.get(0)?,
                        provider_id: r.get(1)?,
                        target_lang: r.get(2)?,
                        translation_json: r.get(3)?,
                        updated_at: r.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_source_module(&self, module: &StoredSourceModule) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO source_modules (id, base_url, manifest_json, enabled, priority, settings_json)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(id) DO UPDATE SET
                base_url = excluded.base_url,
                manifest_json = excluded.manifest_json,
                enabled = excluded.enabled,
                priority = excluded.priority,
                settings_json = excluded.settings_json
            "#,
            params![
                module.id,
                module.base_url,
                module.manifest_json,
                if module.enabled { 1 } else { 0 },
                module.priority,
                module.settings_json
            ],
        )?;
        Ok(())
    }

    pub fn list_source_modules(&self) -> Result<Vec<StoredSourceModule>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, base_url, manifest_json, enabled, priority, settings_json FROM source_modules ORDER BY priority ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(StoredSourceModule {
                id: r.get(0)?,
                base_url: r.get(1)?,
                manifest_json: r.get(2)?,
                enabled: r.get::<_, i64>(3)? != 0,
                priority: r.get(4)?,
                settings_json: r.get(5)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn remove_source_module(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute("DELETE FROM source_modules WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn upsert_download(&self, dl: &StoredDownload) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO downloads (track_id, title, artist, album, artwork_url, file_path, format, bitrate_kbps, status, size_bytes, created_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(track_id) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                album = excluded.album,
                artwork_url = excluded.artwork_url,
                file_path = excluded.file_path,
                format = excluded.format,
                bitrate_kbps = excluded.bitrate_kbps,
                status = excluded.status,
                size_bytes = excluded.size_bytes,
                created_at = excluded.created_at
            "#,
            params![
                dl.track_id,
                dl.title,
                dl.artist,
                dl.album,
                dl.artwork_url,
                dl.file_path,
                dl.format,
                dl.bitrate_kbps,
                dl.status,
                dl.size_bytes,
                dl.created_at
            ],
        )?;
        Ok(())
    }

    pub fn list_downloads(&self) -> Result<Vec<StoredDownload>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT track_id, title, artist, album, artwork_url, file_path, format, bitrate_kbps, status, size_bytes, created_at FROM downloads ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(StoredDownload {
                track_id: r.get(0)?,
                title: r.get(1)?,
                artist: r.get(2)?,
                album: r.get(3)?,
                artwork_url: r.get(4)?,
                file_path: r.get(5)?,
                format: r.get(6)?,
                bitrate_kbps: r.get::<_, u32>(7)?,
                status: r.get(8)?,
                size_bytes: r.get(9)?,
                created_at: r.get(10)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn get_download(&self, track_id: &str) -> Result<Option<StoredDownload>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let row = conn
            .query_row(
                "SELECT track_id, title, artist, album, artwork_url, file_path, format, bitrate_kbps, status, size_bytes, created_at FROM downloads WHERE track_id = ?1",
                params![track_id],
                |r| {
                    Ok(StoredDownload {
                        track_id: r.get(0)?,
                        title: r.get(1)?,
                        artist: r.get(2)?,
                        album: r.get(3)?,
                        artwork_url: r.get(4)?,
                        file_path: r.get(5)?,
                        format: r.get(6)?,
                        bitrate_kbps: r.get::<_, u32>(7)?,
                        status: r.get(8)?,
                        size_bytes: r.get(9)?,
                        created_at: r.get(10)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn delete_download(&self, track_id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            "DELETE FROM downloads WHERE track_id = ?1",
            params![track_id],
        )?;
        Ok(())
    }

    pub fn upsert_local_track(&self, t: &StoredLocalTrack) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute(
            r#"
            INSERT INTO local_tracks (id, file_path, title, artist, album, duration_ms, source_kind, artwork_path, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(file_path) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                album = excluded.album,
                duration_ms = excluded.duration_ms,
                source_kind = excluded.source_kind,
                artwork_path = excluded.artwork_path,
                updated_at = excluded.updated_at
            "#,
            params![
                t.id,
                t.file_path,
                t.title,
                t.artist,
                t.album,
                t.duration_ms as i64,
                t.source_kind,
                t.artwork_path,
                t.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn search_local_tracks(&self, query: &str) -> Result<Vec<StoredLocalTrack>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let escaped = query
            .trim()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("%{escaped}%");
        let mut stmt = conn.prepare(
            "SELECT id, file_path, title, artist, album, duration_ms, source_kind, artwork_path, updated_at
             FROM local_tracks
             WHERE title LIKE ?1 ESCAPE '\\' OR artist LIKE ?1 ESCAPE '\\' OR album LIKE ?1 ESCAPE '\\'
             ORDER BY artist ASC, album ASC, title ASC
             LIMIT 500",
        )?;
        let rows = stmt.query_map(params![pattern], |r| {
            Ok(StoredLocalTrack {
                id: r.get(0)?,
                file_path: r.get(1)?,
                title: r.get(2)?,
                artist: r.get(3)?,
                album: r.get(4)?,
                duration_ms: r.get::<_, i64>(5)?.max(0) as u64,
                source_kind: r.get(6)?,
                artwork_path: r.get(7)?,
                updated_at: r.get(8)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn upsert_beat_analysis(
        &self,
        track_id: &str,
        bpm: f32,
        analysis_json: &str,
        analyzer_kind: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            r#"
            INSERT INTO beat_analyses (track_id, bpm, analysis_json, analyzer_kind, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(track_id) DO UPDATE SET
                bpm = excluded.bpm,
                analysis_json = excluded.analysis_json,
                analyzer_kind = excluded.analyzer_kind,
                updated_at = excluded.updated_at
            "#,
            params![track_id, bpm, analysis_json, analyzer_kind, now],
        )?;
        Ok(())
    }

    pub fn get_beat_analysis(&self, track_id: &str) -> Result<Option<(f32, String, String)>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let row = conn
            .query_row(
                "SELECT bpm, analysis_json, analyzer_kind FROM beat_analyses WHERE track_id = ?1",
                params![track_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(row)
    }

    pub fn enqueue_scrobble(&self, service: &str, payload_json: &str) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            "INSERT INTO scrobble_queue (service, payload_json, created_at) VALUES (?1, ?2, ?3)",
            params![service, payload_json, now],
        )?;
        Ok(())
    }

    pub fn list_pending_scrobbles(&self, limit: usize) -> Result<Vec<StoredScrobbleItem>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, service, payload_json, created_at FROM scrobble_queue ORDER BY id ASC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(StoredScrobbleItem {
                id: r.get(0)?,
                service: r.get(1)?,
                payload_json: r.get(2)?,
                created_at: r.get(3)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn remove_scrobble(&self, id: i64) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        conn.execute("DELETE FROM scrobble_queue WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn record_play_history(
        &self,
        track_id: &str,
        title: &str,
        artist: &str,
        artwork_url: Option<&str>,
        duration_ms: u64,
    ) -> Result<()> {
        let mut conn = self.conn.lock().expect("sqlite mutex poisoned");
        let tx = conn.transaction()?;
        let now = chrono::Utc::now().timestamp();
        tx.execute(
            r#"
            INSERT INTO tracks (id, title, artist, artwork_url, duration_ms, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                artist = excluded.artist,
                artwork_url = COALESCE(excluded.artwork_url, tracks.artwork_url),
                duration_ms = CASE WHEN excluded.duration_ms > 0 THEN excluded.duration_ms ELSE tracks.duration_ms END,
                updated_at = excluded.updated_at
            "#,
            params![track_id, title, artist, artwork_url, duration_ms as i64, now],
        )?;
        tx.execute(
            "INSERT INTO play_history (track_id, played_at, position_ms) VALUES (?1, ?2, 0)",
            params![track_id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_playlist(
        &self,
        id: &str,
        title: &str,
        description: &str,
        artwork_url: Option<&str>,
        source_kind: &str,
    ) -> Result<()> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            r#"
            INSERT INTO playlists (id, title, description, artwork_url, source_kind, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                description = excluded.description,
                artwork_url = COALESCE(excluded.artwork_url, playlists.artwork_url),
                updated_at = excluded.updated_at
            "#,
            params![id, title, description, artwork_url, source_kind, now],
        )?;
        Ok(())
    }

    pub fn save_playlist_tracks(
        &self,
        playlist_id: &str,
        tracks: &[(String, String, String, Option<String>, u64)],
    ) -> Result<()> {
        let mut conn = self.conn.lock().expect("sqlite mutex poisoned");
        let tx = conn.transaction()?;
        let now = chrono::Utc::now().timestamp();
        tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist_id],
        )?;
        for (idx, (tid, title, artist, art, dur)) in tracks.iter().enumerate() {
            tx.execute(
                r#"
                INSERT INTO tracks (id, title, artist, artwork_url, duration_ms, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(id) DO UPDATE SET title = excluded.title, artist = excluded.artist, updated_at = excluded.updated_at
                "#,
                params![tid, title, artist, art, *dur as i64, now],
            )?;
            tx.execute(
                "INSERT INTO playlist_tracks (playlist_id, position, track_id) VALUES (?1, ?2, ?3)",
                params![playlist_id, idx as i64, tid],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_local_playlists(&self) -> Result<Vec<LocalPlaylistRow>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT p.id, p.title, p.description, p.artwork_url, COUNT(pt.track_id)
             FROM playlists p
             LEFT JOIN playlist_tracks pt ON p.id = pt.playlist_id
             GROUP BY p.id
             ORDER BY p.updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, i64>(4)? as usize,
            ))
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    pub fn list_playlist_tracks(&self, playlist_id: &str) -> Result<Vec<PlaylistTrackRow>> {
        let conn = self.conn.lock().expect("sqlite mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT t.id, t.title, t.artist, t.artwork_url, t.duration_ms
             FROM playlist_tracks pt
             JOIN tracks t ON pt.track_id = t.id
             WHERE pt.playlist_id = ?1
             ORDER BY pt.position ASC",
        )?;
        let rows = stmt.query_map(params![playlist_id], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, i64>(4)?.max(0) as u64,
            ))
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }
}

pub type LocalPlaylistRow = (String, String, String, Option<String>, usize);
pub type PlaylistTrackRow = (String, String, String, Option<String>, u64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_roundtrip_all_tables() {
        let store = AppStorage::open_in_memory().expect("open memory db");
        store.set_setting("theme_mode", "dark").unwrap();
        assert_eq!(
            store.get_setting("theme_mode").unwrap().as_deref(),
            Some("dark")
        );

        let acc = StoredAccount {
            id: "acc1".into(),
            name: "Tester".into(),
            cookies_json: r#"{"SAPISID":"abc"}"#.into(),
            sapisid: "abc".into(),
            active: true,
        };
        store.upsert_account(&acc).unwrap();
        assert_eq!(store.active_account().unwrap().unwrap().sapisid, "abc");

        store
            .cache_lyrics(&StoredLyricsCache {
                track_key: "vid123".into(),
                provider_id: "bini".into(),
                format: "ttml".into(),
                raw_content: "<tt/>".into(),
                parsed_json: "[]".into(),
                updated_at: 100,
            })
            .unwrap();
        assert!(store.get_cached_lyrics("vid123", "bini").unwrap().is_some());

        store
            .save_playlist("sp:1", "My Mix", "Imported", None, "spotify")
            .unwrap();
        store
            .save_playlist_tracks(
                "sp:1",
                &[(
                    "vid123".into(),
                    "Let Down".into(),
                    "Radiohead".into(),
                    None,
                    299_000,
                )],
            )
            .unwrap();
        let playlists = store.list_local_playlists().unwrap();
        assert_eq!(playlists.len(), 1);
        assert_eq!(playlists[0].4, 1);
    }
}
