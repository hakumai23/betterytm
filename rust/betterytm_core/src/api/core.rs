use crate::analysis::{
    analyze_pcm_dsp, compute_beat_mel_window_bytes, decode_beat_logits_from_coreml,
    resample_linear_mono, BeatAnalysis, BEAT_SAMPLE_RATE,
};
use crate::audio::decoder::decode_all_mono;
use crate::audio::engine::{
    AudioEngine, EngineCommand, PlaybackStateSnapshot, QueueTrack, RepeatMode,
};
use crate::frb_generated::StreamSink;
use crate::innertube::potoken::PoTokenManager;
use crate::innertube::{HomeSection, InnerTubeClient, PlaylistSummary, SearchResults, YtmTrack};
use crate::lyrics::model::{
    LineAlignment, LyricLine, LyricSpan, LyricsDocument, LyricsProviderConfig, LyricsQuery,
    SyncGranularity,
};
use crate::lyrics::translator::{call_google_translate, TranslationBackendKind};
use crate::lyrics::LyricsRepository;
use crate::sources::addon::{
    fetch_addon_manifest, pick_best_addon_match, resolve_addon_stream, search_addon_tracks,
    AddonManifest,
};
use crate::sources::local::scan_local_folder;
use crate::sources::webdav::{list_webdav_directory, WebDavConfig, WebDavEntry};
use crate::storage::downloader::{download_track_with_tags, DownloadRequest};
use crate::storage::{
    AppStorage, StoredAccount, StoredDownload, StoredLocalTrack, StoredSourceModule,
};
use crate::sync::party::{PartyClient, PartyEvent, PartyMemberWire, PartySessionInfo};
use crate::sync::scrobble::{
    flush_pending_scrobbles, submit_now_playing, submit_scrobble, ScrobbleConfig,
    ScrobbleTrackPayload,
};
use crate::sync::spotify::import_spotify_playlist;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

static RUNTIME: OnceLock<Arc<CoreRuntime>> = OnceLock::new();
static INIT_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KvPair {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackDto {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub artwork_url: Option<String>,
    pub source_uri: Option<String>,
    pub source_badge: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackStateDto {
    pub is_playing: bool,
    pub is_buffering: bool,
    pub current_track: Option<TrackDto>,
    pub current_index: u32,
    pub queue_len: u32,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub anchor_epoch_ms: i64,
    pub volume: f32,
    pub repeat_mode: String, // "off" | "all" | "one"
    pub shuffle: bool,
    pub eq_enabled: bool,
    pub eq_bands_db: Vec<f32>,
    pub crossfade_seconds: f32,
    pub automix_enabled: bool,
    pub spectrum_bands: Vec<f32>,
    pub active_device: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricSpanDto {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub is_word_start: bool,
    pub is_background: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricLineDto {
    pub id: u32,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub spans: Vec<LyricSpanDto>,
    pub background_text: Option<String>,
    pub background_translation: Option<String>,
    pub alignment: String, // "start" | "end" | "center"
    pub transliteration: Option<String>,
    pub translation: Option<String>,
    pub is_instrumental: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsDocumentDto {
    pub track_key: String,
    pub provider_id: String,
    pub provider_name: String,
    pub granularity: String, // "none" | "line" | "word"
    pub lines: Vec<LyricLineDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsProviderDto {
    pub id: String,
    pub display_name: String,
    pub enabled: bool,
    pub priority: u32,
    pub custom_base_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeSectionDto {
    pub title: String,
    pub items: Vec<TrackDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistSummaryDto {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub artwork_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResultDto {
    pub songs: Vec<TrackDto>,
    pub playlists: Vec<PlaylistSummaryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadDto {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork_url: Option<String>,
    pub file_path: String,
    pub format: String,
    pub status: String,
    pub size_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddonModuleDto {
    pub id: String,
    pub name: String,
    pub base_url: String,
    pub version: String,
    pub description: String,
    pub enabled: bool,
    pub priority: i32,
    pub check_valid_lossless: bool,
    pub settings_schema_json: String,
    pub settings_values_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebDavEntryDto {
    pub href: String,
    pub name: String,
    pub is_dir: bool,
    pub content_length: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartyStateDto {
    pub connected: bool,
    pub server_url: String,
    pub code: String,
    pub member_id: String,
    pub clock_offset_ms: i64,
    pub host_only_control: bool,
    pub max_members: u32,
    pub is_playing: bool,
    pub target_playhead_ms: u64,
    pub current_track: Option<TrackDto>,
    pub members: Vec<PartyMemberDto>,
    pub last_activity: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PartyMemberDto {
    pub member_id: String,
    pub display_name: String,
    pub is_host: bool,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceDto {
    pub name: String,
    pub is_default: bool,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamResolvedDto {
    pub url: String,
    pub mime_type: String,
    pub counterpart_id: Option<String>,
    pub headers: Vec<KvPair>,
}

struct QueueState {
    tracks: Vec<QueueTrack>,
    index: usize,
    repeat_mode: RepeatMode,
    shuffle: bool,
}

struct CoreRuntime {
    tokio: tokio::runtime::Runtime,
    http: reqwest::Client,
    storage: AppStorage,
    ytm: InnerTubeClient,
    lyrics: LyricsRepository,
    audio: AudioEngine,
    queue_state: Mutex<QueueState>,
    play_generation: AtomicU64,
    party: PartyClient,
    party_event_tx: Mutex<Option<StreamSink<PartyStateDto>>>,
    translation_cancel: Mutex<CancellationToken>,
    scrobble_cfg: Mutex<ScrobbleConfig>,
    #[cfg(target_os = "linux")]
    discord: Mutex<crate::desktop::discord::DiscordRpcClient>,
}

fn rt() -> Result<&'static Arc<CoreRuntime>> {
    RUNTIME
        .get()
        .ok_or_else(|| anyhow!("CoreRuntime not initialized — call initCore first"))
}

pub fn init_core(data_dir: String) -> Result<()> {
    let _init_guard = INIT_LOCK.lock().expect("init lock");
    if RUNTIME.get().is_some() {
        return Ok(());
    }
    let tokio_rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()?;
    let storage = AppStorage::open_in_dir(data_dir)?;
    let potoken = PoTokenManager::new();
    if let Ok(Some(ext_url)) = storage.get_setting("external_potoken_url") {
        potoken.set_external_provider_url(Some(ext_url));
    }
    let ytm = InnerTubeClient::new(http.clone(), potoken);
    if let Ok(Some(acc)) = storage.active_account() {
        ytm.set_auth(Some(acc.cookies_json), Some(acc.sapisid));
    }
    let lyrics = LyricsRepository::new(http.clone(), storage.clone());
    let audio = AudioEngine::with_default_cpal();
    let party = PartyClient::new(http.clone());

    let scrobble_cfg = storage
        .get_setting("scrobble_config")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    #[cfg(target_os = "linux")]
    let discord = {
        let mut d = crate::desktop::discord::DiscordRpcClient::default();
        if let Ok(Some(v)) = storage.get_setting("discord_rpc_enabled") {
            d.set_enabled(v != "false");
        }
        Mutex::new(d)
    };

    let core = Arc::new(CoreRuntime {
        tokio: tokio_rt,
        http,
        storage,
        ytm,
        lyrics,
        audio,
        queue_state: Mutex::new(QueueState {
            tracks: Vec::new(),
            index: 0,
            repeat_mode: RepeatMode::Off,
            shuffle: false,
        }),
        play_generation: AtomicU64::new(0),
        party,
        party_event_tx: Mutex::new(None),
        translation_cancel: Mutex::new(CancellationToken::new()),
        scrobble_cfg: Mutex::new(scrobble_cfg),
        #[cfg(target_os = "linux")]
        discord,
    });

    let _ = RUNTIME.set(Arc::clone(&core));

    #[cfg(target_os = "linux")]
    {
        let core_mpris = Arc::clone(&core);
        let engine_clone = core.audio.clone();
        let (act_tx, mut act_rx) = mpsc::unbounded_channel();
        core.tokio.spawn(async move {
            crate::desktop::mpris::spawn_mpris_service(engine_clone, act_tx);
            while let Some(action) = act_rx.recv().await {
                use crate::desktop::mpris::MprisUserAction;
                match action {
                    MprisUserAction::Play => core_mpris.audio.send(EngineCommand::Play),
                    MprisUserAction::Pause => {
                        core_mpris.audio.send(EngineCommand::Pause);
                        core_mpris.discord.lock().expect("discord").clear_activity();
                    }
                    MprisUserAction::PlayPause => {
                        let playing = core_mpris.audio.snapshot().is_playing;
                        core_mpris.audio.send(if playing {
                            EngineCommand::Pause
                        } else {
                            EngineCommand::Play
                        });
                    }
                    MprisUserAction::Stop => {
                        core_mpris.audio.send(EngineCommand::Stop);
                        core_mpris.discord.lock().expect("discord").clear_activity();
                    }
                    MprisUserAction::SeekToMs(ms) => core_mpris.audio.send(EngineCommand::Seek(ms)),
                    MprisUserAction::Next => {
                        let _ = core_mpris.step_queue_sync(1);
                    }
                    MprisUserAction::Previous => {
                        let _ = core_mpris.step_queue_sync(-1);
                    }
                }
            }
        });
    }

    Ok(())
}

impl CoreRuntime {
    fn step_queue_sync(&self, delta: isize) -> Result<()> {
        let (track, next_idx, total_len, repeat_mode, shuffle) = {
            let mut qs = self.queue_state.lock().expect("queue_state");
            if qs.tracks.is_empty() {
                return Ok(());
            }
            let len = qs.tracks.len() as isize;
            let next_idx = match qs.repeat_mode {
                RepeatMode::One if delta > 0 => qs.index,
                _ => (qs.index as isize + delta).rem_euclid(len) as usize,
            };
            qs.index = next_idx;
            (
                qs.tracks[next_idx].clone(),
                next_idx,
                qs.tracks.len(),
                qs.repeat_mode,
                qs.shuffle,
            )
        };

        let gen_id = self.play_generation.fetch_add(1, Ordering::AcqRel) + 1;
        self.audio
            .update_queue_meta(next_idx, total_len, repeat_mode, shuffle);
        let this = RUNTIME.get().cloned();
        if let Some(c) = this {
            self.tokio.spawn(async move {
                let _ = c.play_queue_track_internal(track, 0, gen_id).await;
            });
        }
        Ok(())
    }

    async fn play_queue_track_internal(
        &self,
        track: QueueTrack,
        start_ms: u64,
        expected_gen: u64,
    ) -> Result<()> {
        let mut headers = track.request_headers.clone();
        let mut badge = track.source_badge.clone();

        let uri = if let Some(dl) = self.storage.get_download(&track.id)? {
            if Path::new(&dl.file_path).exists() {
                badge = "Offline".into();
                dl.file_path
            } else if let Some(u) = &track.source_uri {
                u.clone()
            } else {
                self.resolve_track_uri(&track, &mut headers, &mut badge)
                    .await?
            }
        } else if let Some(u) = &track.source_uri {
            u.clone()
        } else {
            self.resolve_track_uri(&track, &mut headers, &mut badge)
                .await?
        };

        if self.play_generation.load(Ordering::Acquire) != expected_gen {
            return Ok(());
        }

        let mut loaded_track = track.clone();
        loaded_track.source_badge = badge;

        let beat_analysis = self
            .storage
            .get_beat_analysis(&loaded_track.id)
            .ok()
            .flatten()
            .and_then(|(_, json, _)| serde_json::from_str::<BeatAnalysis>(&json).ok());

        self.audio.send(EngineCommand::LoadAndPlay {
            track: loaded_track.clone(),
            headers,
            uri: uri.clone(),
            start_pos_ms: start_ms,
            beat_analysis,
        });

        let _ = self.storage.record_play_history(
            &loaded_track.id,
            &loaded_track.title,
            &loaded_track.artist,
            loaded_track.artwork_url.as_deref(),
            loaded_track.duration_ms,
        );

        let scfg = self.scrobble_cfg.lock().expect("scrobble").clone();
        let sc_payload = ScrobbleTrackPayload {
            artist: loaded_track.artist.clone(),
            title: loaded_track.title.clone(),
            album: loaded_track.album.clone(),
            duration_ms: loaded_track.duration_ms,
            timestamp_s: chrono::Utc::now().timestamp(),
        };
        submit_now_playing(&self.http, &scfg, &sc_payload).await;
        let _ = flush_pending_scrobbles(&self.http, &self.storage, &scfg).await;

        #[cfg(target_os = "linux")]
        {
            self.discord.lock().expect("discord").update_listening(
                &loaded_track.title,
                &loaded_track.artist,
                loaded_track.artwork_url.as_deref(),
                loaded_track.duration_ms,
                start_ms,
                true,
            );
        }

        // Preload next track in background for gapless / automix (checking offline downloads first)
        let next_opt = {
            let qs = self.queue_state.lock().expect("queue_state");
            qs.tracks.get(qs.index + 1).cloned()
        };
        if let Some(next_tr) = next_opt {
            let mut nh = next_tr.request_headers.clone();
            let mut nb = next_tr.source_badge.clone();
            let offline_path = self
                .storage
                .get_download(&next_tr.id)
                .ok()
                .flatten()
                .filter(|dl| Path::new(&dl.file_path).exists())
                .map(|dl| dl.file_path);
            if let Ok(nuri) = if let Some(p) = offline_path {
                Ok(p)
            } else if let Some(u) = &next_tr.source_uri {
                Ok(u.clone())
            } else {
                self.resolve_track_uri(&next_tr, &mut nh, &mut nb).await
            } {
                if self.play_generation.load(Ordering::Acquire) == expected_gen {
                    let nba = self
                        .storage
                        .get_beat_analysis(&next_tr.id)
                        .ok()
                        .flatten()
                        .and_then(|(_, j, _)| serde_json::from_str::<BeatAnalysis>(&j).ok());
                    self.audio.send(EngineCommand::PreloadNext {
                        track: next_tr,
                        headers: nh,
                        uri: nuri,
                        beat_analysis: nba,
                    });
                }
            }
        }

        // Analyze local tracks in background for Linux Automix if not cached yet
        if !uri.starts_with("http://") && !uri.starts_with("https://") {
            let tid = loaded_track.id.clone();
            let path = uri.clone();
            let storage = self.storage.clone();
            if storage.get_beat_analysis(&tid).ok().flatten().is_none() {
                std::thread::spawn(move || {
                    if let Ok((mono, sr)) = decode_all_mono(&path, 240) {
                        let analysis = analyze_pcm_dsp(&mono, sr);
                        if let Ok(json) = serde_json::to_string(&analysis) {
                            let _ =
                                storage.upsert_beat_analysis(&tid, analysis.bpm, &json, "rust_dsp");
                        }
                    }
                });
            }
        }

        Ok(())
    }

    async fn resolve_track_uri(
        &self,
        track: &QueueTrack,
        headers: &mut HashMap<String, String>,
        badge: &mut String,
    ) -> Result<String> {
        // Check enabled external lossless addons first
        if let Ok(modules) = self.storage.list_source_modules() {
            for m in modules.into_iter().filter(|x| x.enabled) {
                if let Ok(manifest) = serde_json::from_str::<AddonManifest>(&m.manifest_json) {
                    let settings_map: HashMap<String, String> =
                        serde_json::from_str(&m.settings_json).unwrap_or_default();
                    if let Ok(candidates) = search_addon_tracks(
                        &self.http,
                        &m.base_url,
                        &manifest,
                        &settings_map,
                        &track.title,
                        &track.artist,
                    )
                    .await
                    {
                        if let Some(best) = pick_best_addon_match(
                            &candidates,
                            &track.title,
                            &track.artist,
                            track.duration_ms,
                        ) {
                            if let Some(direct) = &best.stream_url {
                                *badge = best
                                    .audio_quality
                                    .clone()
                                    .unwrap_or_else(|| "Lossless".into());
                                return Ok(direct.clone());
                            }
                            if let Ok(stream) = resolve_addon_stream(
                                &self.http,
                                &m.base_url,
                                &manifest,
                                &settings_map,
                                &best.id,
                            )
                            .await
                            {
                                headers.extend(stream.headers);
                                *badge = stream
                                    .quality
                                    .or(stream.codec)
                                    .unwrap_or_else(|| "Lossless".into());
                                return Ok(stream.url);
                            }
                        }
                    }
                }
            }
        }

        // Fallback to YouTube Music InnerTube
        let res = self.ytm.resolve_stream(&track.id).await?;
        *headers = res.request_headers;
        let chosen = res
            .audio_formats
            .first()
            .ok_or_else(|| anyhow!("no playable audio stream for {}", track.id))?;
        *badge = if chosen.mime_type.contains("opus") {
            "YTM Opus".into()
        } else {
            "YTM AAC".into()
        };
        Ok(chosen.url.clone())
    }
}

pub fn subscribe_playback_state(sink: StreamSink<PlaybackStateDto>) -> Result<()> {
    let core = rt()?;
    let rx = core.audio.subscribe();
    std::thread::Builder::new()
        .name("betterytm-state-bridge".into())
        .spawn(move || {
            while let Ok(snap) = rx.recv() {
                if sink.add(snap_to_dto(&snap)).is_err() {
                    break;
                }
            }
        })?;
    Ok(())
}

pub fn get_playback_state() -> Result<PlaybackStateDto> {
    Ok(snap_to_dto(&rt()?.audio.snapshot()))
}

pub fn play_tracks(tracks: Vec<TrackDto>, start_index: u32) -> Result<()> {
    let core = rt()?;
    if tracks.is_empty() {
        return Ok(());
    }
    let qtracks: Vec<QueueTrack> = tracks.into_iter().map(dto_to_queue_track).collect();
    let idx = (start_index as usize).min(qtracks.len() - 1);
    let chosen = qtracks[idx].clone();
    let len = qtracks.len();
    let (repeat_mode, shuffle) = {
        let mut qs = core.queue_state.lock().expect("queue_state");
        qs.tracks = qtracks;
        qs.index = idx;
        (qs.repeat_mode, qs.shuffle)
    };
    let gen_id = core.play_generation.fetch_add(1, Ordering::AcqRel) + 1;
    core.audio.update_queue_meta(idx, len, repeat_mode, shuffle);

    let c = Arc::clone(core);
    core.tokio.spawn(async move {
        let _ = c.play_queue_track_internal(chosen, 0, gen_id).await;
    });
    Ok(())
}

pub fn playback_play() -> Result<()> {
    rt()?.audio.send(EngineCommand::Play);
    Ok(())
}

pub fn playback_pause() -> Result<()> {
    let core = rt()?;
    core.audio.send(EngineCommand::Pause);
    #[cfg(target_os = "linux")]
    core.discord.lock().expect("discord").clear_activity();
    Ok(())
}

pub fn playback_seek(position_ms: u64) -> Result<()> {
    rt()?.audio.send(EngineCommand::Seek(position_ms));
    Ok(())
}

pub fn playback_next() -> Result<()> {
    rt()?.step_queue_sync(1)
}

pub fn playback_previous() -> Result<()> {
    rt()?.step_queue_sync(-1)
}

pub fn set_volume(volume: f32) -> Result<()> {
    rt()?.audio.send(EngineCommand::SetVolume(volume));
    Ok(())
}

pub fn set_eq(enabled: bool, bands_db: Vec<f32>) -> Result<()> {
    let mut arr = [0.0f32; 10];
    for (i, v) in bands_db.into_iter().take(10).enumerate() {
        arr[i] = v;
    }
    rt()?.audio.send(EngineCommand::SetEq {
        enabled,
        bands_db: arr,
    });
    Ok(())
}

pub fn set_crossfade(seconds: f32) -> Result<()> {
    rt()?.audio.send(EngineCommand::SetCrossfade(seconds));
    Ok(())
}

pub fn set_automix_enabled(enabled: bool) -> Result<()> {
    rt()?.audio.send(EngineCommand::SetAutomix(enabled));
    Ok(())
}

pub fn list_audio_devices() -> Result<Vec<AudioDeviceDto>> {
    Ok(rt()?
        .audio
        .list_devices()
        .into_iter()
        .map(|d| AudioDeviceDto {
            name: d.name,
            is_default: d.is_default,
            sample_rate: d.sample_rate,
        })
        .collect())
}

pub fn set_preferred_audio_device(device_name: Option<String>) -> Result<()> {
    rt()?
        .audio
        .send(EngineCommand::SetPreferredDevice(device_name));
    Ok(())
}

pub fn get_queue() -> Result<Vec<TrackDto>> {
    Ok(rt()?
        .queue_state
        .lock()
        .expect("queue_state")
        .tracks
        .iter()
        .map(queue_track_to_dto)
        .collect())
}

// --- InnerTube Search / Browse / Auth / Video Switching ---

pub fn ytm_home() -> Result<Vec<HomeSectionDto>> {
    let core = rt()?;
    let sections = core.tokio.block_on(core.ytm.home())?;
    Ok(sections
        .into_iter()
        .map(|s: HomeSection| HomeSectionDto {
            title: s.title,
            items: s.items.into_iter().map(ytm_to_dto).collect(),
        })
        .collect())
}

pub fn ytm_search(query: String) -> Result<SearchResultDto> {
    let core = rt()?;
    let res: SearchResults = core.tokio.block_on(core.ytm.search(&query))?;
    Ok(SearchResultDto {
        songs: res.songs.into_iter().map(ytm_to_dto).collect(),
        playlists: res
            .playlists
            .into_iter()
            .map(|p: PlaylistSummary| PlaylistSummaryDto {
                id: p.id,
                title: p.title,
                subtitle: p.subtitle,
                artwork_url: p.artwork_url,
            })
            .collect(),
    })
}

pub fn ytm_library_playlists() -> Result<Vec<PlaylistSummaryDto>> {
    let core = rt()?;
    let mut out: Vec<PlaylistSummaryDto> = core
        .storage
        .list_local_playlists()?
        .into_iter()
        .map(|(id, title, desc, art, count)| PlaylistSummaryDto {
            id,
            title,
            subtitle: if desc.is_empty() {
                format!("{count} tracks")
            } else {
                format!("{desc} • {count} tracks")
            },
            artwork_url: art,
        })
        .collect();

    if core.ytm.is_logged_in() {
        if let Ok(remote) = core.tokio.block_on(core.ytm.browse_library_playlists()) {
            for p in remote {
                out.push(PlaylistSummaryDto {
                    id: p.id,
                    title: p.title,
                    subtitle: p.subtitle,
                    artwork_url: p.artwork_url,
                });
            }
        }
    }
    Ok(out)
}

pub fn ytm_playlist_tracks(playlist_id: String) -> Result<Vec<TrackDto>> {
    let core = rt()?;
    if playlist_id.starts_with("spotify:") || playlist_id.starts_with("local:") {
        return Ok(core
            .storage
            .list_playlist_tracks(&playlist_id)?
            .into_iter()
            .map(|(id, title, artist, artwork_url, duration_ms)| TrackDto {
                id,
                title,
                artist,
                album: String::new(),
                duration_ms,
                artwork_url,
                source_uri: None,
                source_badge: "YTM".into(),
            })
            .collect());
    }
    let (_, tracks) = core
        .tokio
        .block_on(core.ytm.browse_playlist(&playlist_id))?;
    Ok(tracks.into_iter().map(ytm_to_dto).collect())
}

pub fn resolve_video_stream(video_id: String) -> Result<StreamResolvedDto> {
    let core = rt()?;
    let res = core.tokio.block_on(core.ytm.resolve_stream(&video_id))?;
    let fmt = res
        .video_formats
        .first()
        .or_else(|| res.audio_formats.first())
        .ok_or_else(|| anyhow!("no video format found"))?;
    Ok(StreamResolvedDto {
        url: fmt.url.clone(),
        mime_type: fmt.mime_type.clone(),
        counterpart_id: res.counterpart_id,
        headers: res
            .request_headers
            .into_iter()
            .map(|(k, v)| KvPair { key: k, value: v })
            .collect(),
    })
}

pub fn set_google_auth_cookies(account_name: String, cookie_header: String) -> Result<bool> {
    let core = rt()?;
    let sapisid = crate::innertube::extract_cookie_value(&cookie_header, "SAPISID")
        .or_else(|| crate::innertube::extract_cookie_value(&cookie_header, "__Secure-3PAPISID"))
        .unwrap_or_default();
    if sapisid.is_empty() {
        return Ok(false);
    }
    core.ytm
        .set_auth(Some(cookie_header.clone()), Some(sapisid.clone()));
    core.storage.upsert_account(&StoredAccount {
        id: "primary".into(),
        name: if account_name.trim().is_empty() {
            "Google Account".into()
        } else {
            account_name
        },
        cookies_json: cookie_header,
        sapisid,
        active: true,
    })?;
    Ok(true)
}

pub fn logout_google_account() -> Result<()> {
    let core = rt()?;
    core.ytm.set_auth(None, None);
    core.storage.clear_active_account()?;
    Ok(())
}

pub fn is_google_logged_in() -> Result<bool> {
    Ok(rt()?.ytm.is_logged_in())
}

pub fn submit_webview_po_token(binding: String, po_token: String) -> Result<()> {
    rt()?
        .ytm
        .potoken()
        .set_webview_token(&binding, &po_token, 6 * 3600);
    Ok(())
}

pub fn set_external_potoken_url(url: Option<String>) -> Result<()> {
    let core = rt()?;
    let val = url.clone().unwrap_or_default();
    core.storage.set_setting("external_potoken_url", &val)?;
    core.ytm.potoken().set_external_provider_url(url);
    Ok(())
}

// --- Lyrics & Translation ---

pub fn fetch_lyrics(
    video_id: String,
    title: String,
    artist: String,
    album: Option<String>,
    duration_ms: u64,
    forced_provider_id: Option<String>,
) -> Result<LyricsDocumentDto> {
    let core = rt()?;
    let query = LyricsQuery {
        video_id,
        title,
        artist,
        album,
        duration_ms,
        isrc: None,
    };
    let doc = core.tokio.block_on(core.lyrics.get_lyrics(
        Some(&core.ytm),
        &query,
        forced_provider_id.as_deref(),
    ))?;
    Ok(lyrics_doc_to_dto(&doc))
}

pub fn translate_lyrics_doc(
    doc_dto: LyricsDocumentDto,
    target_lang: String,
    backend_kind: String, // "google" | "openai" | "gemini"
    api_key: Option<String>,
    endpoint: Option<String>,
    model: Option<String>,
) -> Result<LyricsDocumentDto> {
    let core = rt()?;
    let mut prev_guard = core.translation_cancel.lock().expect("cancel mutex");
    prev_guard.cancel();
    let token = CancellationToken::new();
    *prev_guard = token.clone();
    drop(prev_guard);

    let backend = match backend_kind.as_str() {
        "openai" => TranslationBackendKind::OpenAiCompatible {
            endpoint: endpoint.unwrap_or_else(|| "https://api.openai.com/v1".into()),
            api_key: api_key.unwrap_or_default(),
            model: model.unwrap_or_else(|| "gpt-4o-mini".into()),
        },
        "gemini" => TranslationBackendKind::Gemini {
            api_key: api_key.unwrap_or_default(),
            model: model.unwrap_or_else(|| "gemini-2.5-flash".into()),
        },
        _ => TranslationBackendKind::GoogleTranslate,
    };

    let mut doc = dto_to_lyrics_doc(&doc_dto);
    let out =
        core.tokio.block_on(
            core.lyrics
                .translate_document(&doc, &target_lang, &backend, token),
        )?;
    doc.lines = out.lines;
    Ok(lyrics_doc_to_dto(&doc))
}

pub fn romanize_line_sample(text: String) -> Result<String> {
    let core = rt()?;
    let (rom, _) = core
        .tokio
        .block_on(call_google_translate(&core.http, &text, "auto", "en", "rm"))?;
    Ok(rom)
}

pub fn list_lyrics_providers() -> Result<Vec<LyricsProviderDto>> {
    Ok(rt()?
        .lyrics
        .list_providers()
        .into_iter()
        .map(|p| LyricsProviderDto {
            id: p.id,
            display_name: p.display_name,
            enabled: p.enabled,
            priority: p.priority as u32,
            custom_base_url: p.custom_base_url,
        })
        .collect())
}

pub fn save_lyrics_providers(providers: Vec<LyricsProviderDto>) -> Result<()> {
    let mapped: Vec<LyricsProviderConfig> = providers
        .into_iter()
        .map(|p| LyricsProviderConfig {
            id: p.id,
            display_name: p.display_name,
            enabled: p.enabled,
            priority: p.priority as usize,
            custom_base_url: p.custom_base_url,
        })
        .collect();
    rt()?.lyrics.save_providers(mapped)
}

// --- Downloads, Local Library, WebDAV ---

pub fn download_track(track: TrackDto) -> Result<DownloadDto> {
    let core = rt()?;
    let res = core.tokio.block_on(core.ytm.resolve_stream(&track.id))?;
    let fmt = res
        .audio_formats
        .first()
        .ok_or_else(|| anyhow!("no downloadable audio format"))?;
    let ext = if fmt.mime_type.contains("webm") {
        "webm"
    } else if fmt.mime_type.contains("opus") || fmt.mime_type.contains("ogg") {
        "opus"
    } else {
        "m4a"
    };
    let req = DownloadRequest {
        track_id: track.id,
        title: track.title,
        artist: track.artist,
        album: track.album,
        artwork_url: track.artwork_url,
        stream_url: fmt.url.clone(),
        request_headers: res.request_headers,
        extension: ext.into(),
        bitrate_kbps: (fmt.bitrate_bps / 1000) as u32,
        synced_lrc: None,
    };
    let dl = core.tokio.block_on(download_track_with_tags(
        &core.http,
        &core.storage,
        req,
        |_, _| {},
    ))?;
    Ok(stored_dl_to_dto(dl))
}

pub fn list_downloads() -> Result<Vec<DownloadDto>> {
    Ok(rt()?
        .storage
        .list_downloads()?
        .into_iter()
        .map(stored_dl_to_dto)
        .collect())
}

pub fn delete_download(track_id: String) -> Result<()> {
    let core = rt()?;
    if let Some(dl) = core.storage.get_download(&track_id)? {
        let _ = std::fs::remove_file(&dl.file_path);
    }
    core.storage.delete_download(&track_id)
}

pub fn scan_local_music_folder(folder_path: String) -> Result<Vec<TrackDto>> {
    let core = rt()?;
    let scanned = scan_local_folder(&core.storage, Path::new(&folder_path))?;
    Ok(scanned.into_iter().map(local_track_to_dto).collect())
}

pub fn search_local_music(query: String) -> Result<Vec<TrackDto>> {
    Ok(rt()?
        .storage
        .search_local_tracks(&query)?
        .into_iter()
        .map(local_track_to_dto)
        .collect())
}

pub fn browse_webdav(
    base_url: String,
    username: Option<String>,
    password: Option<String>,
    rel_path: String,
) -> Result<Vec<WebDavEntryDto>> {
    let core = rt()?;
    let cfg = WebDavConfig {
        base_url,
        username,
        password,
    };
    let entries: Vec<WebDavEntry> = core
        .tokio
        .block_on(list_webdav_directory(&core.http, &cfg, &rel_path))?;
    Ok(entries
        .into_iter()
        .map(|e| WebDavEntryDto {
            href: e.href,
            name: e.name,
            is_dir: e.is_dir,
            content_length: e.content_length,
        })
        .collect())
}

// --- External Lossless Source Modules ---

pub fn add_source_module(base_url: String) -> Result<AddonModuleDto> {
    let core = rt()?;
    let (norm_base, manifest) = core
        .tokio
        .block_on(fetch_addon_manifest(&core.http, &base_url))?;
    let manifest_json = serde_json::to_string(&manifest)?;
    let stored = StoredSourceModule {
        id: manifest.id.clone(),
        base_url: norm_base.clone(),
        manifest_json,
        enabled: true,
        priority: 0,
        settings_json: "{}".into(),
    };
    core.storage.upsert_source_module(&stored)?;
    Ok(AddonModuleDto {
        id: manifest.id,
        name: manifest.name,
        base_url: norm_base,
        version: manifest.version.unwrap_or_else(|| "1.0.0".into()),
        description: manifest.description.unwrap_or_default(),
        enabled: true,
        priority: 0,
        check_valid_lossless: manifest.check_valid_lossless,
        settings_schema_json: serde_json::to_string(&manifest.settings)?,
        settings_values_json: "{}".into(),
    })
}

pub fn list_source_modules() -> Result<Vec<AddonModuleDto>> {
    let list = rt()?.storage.list_source_modules()?;
    let mut out = Vec::new();
    for m in list {
        if let Ok(manifest) = serde_json::from_str::<AddonManifest>(&m.manifest_json) {
            out.push(AddonModuleDto {
                id: m.id,
                name: manifest.name,
                base_url: m.base_url,
                version: manifest.version.unwrap_or_else(|| "1.0.0".into()),
                description: manifest.description.unwrap_or_default(),
                enabled: m.enabled,
                priority: m.priority,
                check_valid_lossless: manifest.check_valid_lossless,
                settings_schema_json: serde_json::to_string(&manifest.settings)?,
                settings_values_json: m.settings_json,
            });
        }
    }
    Ok(out)
}

pub fn toggle_source_module(id: String, enabled: bool, settings_values_json: String) -> Result<()> {
    let core = rt()?;
    let mut list = core.storage.list_source_modules()?;
    if let Some(m) = list.iter_mut().find(|x| x.id == id) {
        m.enabled = enabled;
        if !settings_values_json.trim().is_empty() {
            m.settings_json = settings_values_json;
        }
        core.storage.upsert_source_module(m)?;
    }
    Ok(())
}

pub fn remove_source_module(id: String) -> Result<()> {
    rt()?.storage.remove_source_module(&id)
}

// --- Listen Together (bitchord.v1) ---

pub fn subscribe_party_events(sink: StreamSink<PartyStateDto>) -> Result<()> {
    *rt()?.party_event_tx.lock().expect("party sink") = Some(sink);
    Ok(())
}

pub fn create_listen_party(
    server_url: String,
    display_name: String,
    max_members: u32,
) -> Result<PartyStateDto> {
    let core = rt()?;
    let (tx, rx) = mpsc::unbounded_channel();
    spawn_party_forwarder(Arc::clone(core), rx);
    let device_id = uuid::Uuid::new_v4().to_string();
    let info = core.tokio.block_on(core.party.create_party(
        &server_url,
        &display_name,
        &device_id,
        &display_name,
        max_members as usize,
        tx,
    ))?;
    Ok(party_session_to_dto(&info, None))
}

pub fn join_listen_party(
    server_url: String,
    code: String,
    display_name: String,
) -> Result<PartyStateDto> {
    let core = rt()?;
    let (tx, rx) = mpsc::unbounded_channel();
    spawn_party_forwarder(Arc::clone(core), rx);
    let device_id = uuid::Uuid::new_v4().to_string();
    let info = core.tokio.block_on(core.party.join_party(
        &server_url,
        &code,
        &display_name,
        &device_id,
        &display_name,
        tx,
    ))?;
    Ok(party_session_to_dto(&info, None))
}

pub fn send_party_control_json(payload_json: String) -> Result<()> {
    let val: serde_json::Value = serde_json::from_str(&payload_json)?;
    rt()?.party.send_control(val)
}

pub fn leave_listen_party() -> Result<()> {
    let core = rt()?;
    core.tokio.block_on(core.party.leave_party())
}

fn spawn_party_forwarder(core: Arc<CoreRuntime>, mut rx: mpsc::UnboundedReceiver<PartyEvent>) {
    let handle = core.tokio.handle().clone();
    handle.spawn(async move {
        while let Some(ev) = rx.recv().await {
            if let PartyEvent::Closed(reason) = ev {
                if let Some(sink) = core.party_event_tx.lock().expect("sink").as_ref() {
                    let _ = sink.add(PartyStateDto {
                        connected: false,
                        server_url: String::new(),
                        code: String::new(),
                        member_id: String::new(),
                        clock_offset_ms: 0,
                        host_only_control: false,
                        max_members: 5,
                        is_playing: false,
                        target_playhead_ms: 0,
                        current_track: None,
                        members: vec![],
                        last_activity: Some(reason),
                    });
                }
                break;
            }
            let Some(sess) = core.party.current_session() else {
                continue;
            };
            let note = match &ev {
                PartyEvent::Activity { action, by, detail } => {
                    Some(format!("{by} {action} {detail}"))
                }
                PartyEvent::Closed(r) => Some(format!("Closed: {r}")),
                _ => None,
            };
            if let PartyEvent::PlaybackUpdated {
                playback,
                target_playhead_ms,
            } = &ev
            {
                if let Some(tr) = &playback.track {
                    let cur = core.audio.snapshot();
                    let cur_id = cur.current_track.as_ref().map(|c| c.id.as_str());
                    if cur_id != Some(tr.video_id.as_str()) {
                        let qt = QueueTrack {
                            id: tr.video_id.clone(),
                            title: tr.title.clone(),
                            artist: tr.artist.clone(),
                            album: String::new(),
                            duration_ms: tr.duration_ms.unwrap_or(0).max(0) as u64,
                            artwork_url: tr.thumbnail_url.clone(),
                            source_uri: None,
                            request_headers: HashMap::new(),
                            source_badge: "Party".into(),
                        };
                        let gen_id = core.play_generation.fetch_add(1, Ordering::AcqRel) + 1;
                        let _ = core
                            .play_queue_track_internal(qt, *target_playhead_ms, gen_id)
                            .await;
                    } else if (cur.position_ms as i64 - *target_playhead_ms as i64).abs() > 350 {
                        core.audio.send(EngineCommand::Seek(*target_playhead_ms));
                    }
                    core.audio.send(if playback.is_playing {
                        EngineCommand::Play
                    } else {
                        EngineCommand::Pause
                    });
                }
            }
            if let Some(sink) = core.party_event_tx.lock().expect("sink").as_ref() {
                let _ = sink.add(party_session_to_dto(&sess, note));
            }
        }
    });
}

// --- Spotify, Scrobbling, Discord, Automix CoreML Bridge, Artwork Palette ---

pub fn import_spotify(playlist_url: String, oauth_token: Option<String>) -> Result<String> {
    let core = rt()?;
    let res = core.tokio.block_on(import_spotify_playlist(
        &core.ytm,
        &core.storage,
        &playlist_url,
        oauth_token.as_deref(),
        |_, _| {},
    ))?;
    Ok(format!(
        "Imported '{}' ({}/{} tracks matched)",
        res.playlist_title, res.matched_tracks, res.total_tracks
    ))
}

pub fn save_scrobble_settings(
    lastfm_api_key: String,
    lastfm_api_secret: String,
    lastfm_session_key: String,
    listenbrainz_token: String,
) -> Result<()> {
    let core = rt()?;
    let cfg = ScrobbleConfig {
        lastfm_api_key,
        lastfm_api_secret,
        lastfm_session_key,
        listenbrainz_token,
    };
    let json = serde_json::to_string(&cfg)?;
    core.storage.set_setting("scrobble_config", &json)?;
    *core.scrobble_cfg.lock().expect("scrobble") = cfg;
    Ok(())
}

pub fn trigger_scrobble_current() -> Result<()> {
    let core = rt()?;
    let snap = core.audio.snapshot();
    let Some(tr) = snap.current_track else {
        return Ok(());
    };
    let cfg = core.scrobble_cfg.lock().expect("scrobble").clone();
    let payload = ScrobbleTrackPayload {
        artist: tr.artist,
        title: tr.title,
        album: tr.album,
        duration_ms: snap.duration_ms,
        timestamp_s: chrono::Utc::now().timestamp(),
    };
    let http = core.http.clone();
    let storage = core.storage.clone();
    core.tokio.spawn(async move {
        submit_scrobble(&http, &storage, &cfg, &payload).await;
    });
    Ok(())
}

pub fn set_discord_rpc_enabled(enabled: bool) -> Result<()> {
    let core = rt()?;
    core.storage.set_setting(
        "discord_rpc_enabled",
        if enabled { "true" } else { "false" },
    )?;
    #[cfg(target_os = "linux")]
    core.discord.lock().expect("discord").set_enabled(enabled);
    Ok(())
}

/// Prepares 1500x128 Slaney Mel spectrogram LE bytes for iOS Core ML `BeatThisCoreML`.
pub fn prepare_beat_mel_window(file_path: String) -> Result<Vec<u8>> {
    let (mono, sr) = decode_all_mono(&file_path, 35)?;
    let mono_22k = resample_linear_mono(&mono, sr, BEAT_SAMPLE_RATE);
    Ok(compute_beat_mel_window_bytes(&mono_22k))
}

pub fn submit_coreml_beat_logits(
    track_id: String,
    beat_bytes: Vec<u8>,
    downbeat_bytes: Vec<u8>,
    duration_ms: u64,
) -> Result<f32> {
    let core = rt()?;
    let analysis = decode_beat_logits_from_coreml(&beat_bytes, &downbeat_bytes, duration_ms)
        .ok_or_else(|| anyhow!("invalid Core ML beat logits"))?;
    let json = serde_json::to_string(&analysis)?;
    core.storage
        .upsert_beat_analysis(&track_id, analysis.bpm, &json, "coreml")?;
    Ok(analysis.bpm)
}

fn is_safe_public_artwork_url(raw: &str) -> bool {
    let Ok(u) = url::Url::parse(raw) else {
        return false;
    };
    if u.scheme() != "https" && u.scheme() != "http" {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    if host.eq_ignore_ascii_case("localhost") || host.ends_with(".local") {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                !v4.is_loopback()
                    && !v4.is_private()
                    && !v4.is_link_local()
                    && !v4.is_unspecified()
                    && !v4.is_multicast()
            }
            std::net::IpAddr::V6(v6) => {
                !v6.is_loopback() && !v6.is_unspecified() && !v6.is_multicast()
            }
        };
    }
    true
}

/// Extracts 4 rich ARGB colors from an image URL or cached artwork file for `mesh_backdrop.frag`.
pub fn extract_artwork_palette(source: String) -> Result<Vec<u32>> {
    const MAX_ARTWORK_BYTES: usize = 10 * 1024 * 1024;
    let core = rt()?;
    let bytes = if source.starts_with("http://") || source.starts_with("https://") {
        anyhow::ensure!(
            is_safe_public_artwork_url(&source),
            "disallowed artwork URL"
        );
        core.tokio.block_on(async {
            let mut r = core.http.get(&source).send().await?.error_for_status()?;
            if let Some(len) = r.content_length() {
                anyhow::ensure!(len as usize <= MAX_ARTWORK_BYTES, "artwork too large");
            }
            let mut buf = Vec::new();
            while let Some(chunk) = r.chunk().await? {
                anyhow::ensure!(
                    buf.len() + chunk.len() <= MAX_ARTWORK_BYTES,
                    "artwork exceeds max byte limit"
                );
                buf.extend_from_slice(&chunk);
            }
            Ok::<Vec<u8>, anyhow::Error>(buf)
        })?
    } else {
        let canon = std::fs::canonicalize(&source)?;
        let art_root = std::fs::canonicalize(core.storage.artwork_cache_dir()).ok();
        let dl_root = std::fs::canonicalize(core.storage.downloads_dir()).ok();
        let allowed = art_root.is_some_and(|r| canon.starts_with(&r))
            || dl_root.is_some_and(|r| canon.starts_with(&r));
        anyhow::ensure!(allowed, "disallowed local artwork path");
        use std::io::Read;
        let f = std::fs::File::open(&canon)?;
        let mut buf = Vec::new();
        f.take(MAX_ARTWORK_BYTES as u64 + 1).read_to_end(&mut buf)?;
        anyhow::ensure!(buf.len() <= MAX_ARTWORK_BYTES, "artwork file too large");
        buf
    };
    Ok(palette_from_image_bytes(&bytes))
}

pub fn palette_from_image_bytes(bytes: &[u8]) -> Vec<u32> {
    let Ok(mut reader) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()
    else {
        return default_palette();
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let Ok(img) = reader.decode() else {
        return default_palette();
    };
    let thumb = img
        .resize_exact(16, 16, image::imageops::FilterType::Triangle)
        .to_rgb8();
    let quadrants = [(0, 0), (8, 0), (0, 8), (8, 8)];
    let mut colors = Vec::with_capacity(4);
    for (qx, qy) in quadrants {
        let mut r = 0u32;
        let mut g = 0u32;
        let mut b = 0u32;
        let mut cnt = 0u32;
        for y in qy..qy + 8 {
            for x in qx..qx + 8 {
                let p = thumb.get_pixel(x, y);
                r += p[0] as u32;
                g += p[1] as u32;
                b += p[2] as u32;
                cnt += 1;
            }
        }
        let mut rr = (r / cnt) as f32;
        let mut gg = (g / cnt) as f32;
        let mut bb = (b / cnt) as f32;
        // Boost saturation slightly & clamp brightness so white lyrics remain legible
        let max_c = rr.max(gg).max(bb).max(1.0);
        if max_c > 180.0 {
            let scale = 180.0 / max_c;
            rr *= scale;
            gg *= scale;
            bb *= scale;
        }
        let argb = 0xFF00_0000u32
            | ((rr as u32 & 0xFF) << 16)
            | ((gg as u32 & 0xFF) << 8)
            | (bb as u32 & 0xFF);
        colors.push(argb);
    }
    colors
}

fn default_palette() -> Vec<u32> {
    vec![0xFF7A1C3C, 0xFF282058, 0xFF143C54, 0xFF421C4A]
}

// --- DTO Converters ---

fn snap_to_dto(s: &PlaybackStateSnapshot) -> PlaybackStateDto {
    PlaybackStateDto {
        is_playing: s.is_playing,
        is_buffering: s.is_buffering,
        current_track: s.current_track.as_ref().map(queue_track_to_dto),
        current_index: s.current_index as u32,
        queue_len: s.queue_len as u32,
        position_ms: s.position_ms,
        duration_ms: s.duration_ms,
        anchor_epoch_ms: s.anchor_epoch_ms,
        volume: s.volume,
        repeat_mode: match s.repeat_mode {
            RepeatMode::Off => "off".into(),
            RepeatMode::All => "all".into(),
            RepeatMode::One => "one".into(),
        },
        shuffle: s.shuffle,
        eq_enabled: s.eq_enabled,
        eq_bands_db: s.eq_bands_db.to_vec(),
        crossfade_seconds: s.crossfade_seconds,
        automix_enabled: s.automix_enabled,
        spectrum_bands: s.spectrum_bands.to_vec(),
        active_device: s.active_device.clone(),
        error_message: s.error_message.clone(),
    }
}

fn dto_to_queue_track(d: TrackDto) -> QueueTrack {
    QueueTrack {
        id: d.id,
        title: d.title,
        artist: d.artist,
        album: d.album,
        duration_ms: d.duration_ms,
        artwork_url: d.artwork_url,
        source_uri: d.source_uri,
        request_headers: HashMap::new(),
        source_badge: d.source_badge,
    }
}

fn queue_track_to_dto(q: &QueueTrack) -> TrackDto {
    TrackDto {
        id: q.id.clone(),
        title: q.title.clone(),
        artist: q.artist.clone(),
        album: q.album.clone(),
        duration_ms: q.duration_ms,
        artwork_url: q.artwork_url.clone(),
        source_uri: q.source_uri.clone(),
        source_badge: q.source_badge.clone(),
    }
}

fn ytm_to_dto(t: YtmTrack) -> TrackDto {
    TrackDto {
        id: t.id,
        title: t.title,
        artist: t.artist,
        album: t.album.unwrap_or_default(),
        duration_ms: t.duration_ms,
        artwork_url: t.artwork_url,
        source_uri: None,
        source_badge: "YTM".into(),
    }
}

fn stored_dl_to_dto(d: StoredDownload) -> DownloadDto {
    DownloadDto {
        track_id: d.track_id,
        title: d.title,
        artist: d.artist,
        album: d.album,
        artwork_url: d.artwork_url,
        file_path: d.file_path,
        format: d.format,
        status: d.status,
        size_bytes: d.size_bytes,
    }
}

fn local_track_to_dto(t: StoredLocalTrack) -> TrackDto {
    TrackDto {
        id: t.id,
        title: t.title,
        artist: t.artist,
        album: t.album,
        duration_ms: t.duration_ms,
        artwork_url: t.artwork_path,
        source_uri: Some(t.file_path),
        source_badge: if t.source_kind == "webdav" {
            "WebDAV".into()
        } else {
            "Local".into()
        },
    }
}

fn lyrics_doc_to_dto(d: &LyricsDocument) -> LyricsDocumentDto {
    LyricsDocumentDto {
        track_key: d.track_key.clone(),
        provider_id: d.provider_id.clone(),
        provider_name: d.provider_name.clone(),
        granularity: match d.granularity {
            SyncGranularity::None => "none".into(),
            SyncGranularity::Line => "line".into(),
            SyncGranularity::WordSyllable => "word".into(),
        },
        lines: d
            .lines
            .iter()
            .map(|l| LyricLineDto {
                id: l.id as u32,
                start_ms: l.start_ms,
                end_ms: l.end_ms,
                text: l.text.clone(),
                spans: l
                    .spans
                    .iter()
                    .map(|s| LyricSpanDto {
                        text: s.text.clone(),
                        start_ms: s.start_ms,
                        end_ms: s.end_ms,
                        is_word_start: s.is_word_start,
                        is_background: s.is_background,
                    })
                    .collect(),
                background_text: l.background_text.clone(),
                background_translation: l.background_translation.clone(),
                alignment: match l.alignment {
                    LineAlignment::Start => "start".into(),
                    LineAlignment::End => "end".into(),
                    LineAlignment::Center => "center".into(),
                },
                transliteration: l.transliteration.clone(),
                translation: l.translation.clone(),
                is_instrumental: l.is_instrumental,
            })
            .collect(),
    }
}

fn dto_to_lyrics_doc(d: &LyricsDocumentDto) -> LyricsDocument {
    LyricsDocument {
        track_key: d.track_key.clone(),
        provider_id: d.provider_id.clone(),
        provider_name: d.provider_name.clone(),
        granularity: match d.granularity.as_str() {
            "word" => SyncGranularity::WordSyllable,
            "line" => SyncGranularity::Line,
            _ => SyncGranularity::None,
        },
        lines: d
            .lines
            .iter()
            .map(|l| LyricLine {
                id: l.id as usize,
                start_ms: l.start_ms,
                end_ms: l.end_ms,
                text: l.text.clone(),
                spans: l
                    .spans
                    .iter()
                    .map(|s| LyricSpan {
                        text: s.text.clone(),
                        start_ms: s.start_ms,
                        end_ms: s.end_ms,
                        is_word_start: s.is_word_start,
                        is_background: s.is_background,
                    })
                    .collect(),
                background_text: l.background_text.clone(),
                background_spans: Vec::new(),
                background_translation: l.background_translation.clone(),
                agent: None,
                alignment: match l.alignment.as_str() {
                    "end" => LineAlignment::End,
                    "center" => LineAlignment::Center,
                    _ => LineAlignment::Start,
                },
                transliteration: l.transliteration.clone(),
                translation: l.translation.clone(),
                is_instrumental: l.is_instrumental,
            })
            .collect(),
        raw_content: String::new(),
    }
}

fn party_session_to_dto(s: &PartySessionInfo, activity: Option<String>) -> PartyStateDto {
    PartyStateDto {
        connected: true,
        server_url: s.server_url.clone(),
        code: s.code.clone(),
        member_id: s.member_id.clone(),
        clock_offset_ms: s.clock_offset_ms,
        host_only_control: s.party.host_only_control,
        max_members: s.party.max_members as u32,
        is_playing: s.party.playback.is_playing,
        target_playhead_ms: s.party.playback.effective_position_ms.max(0) as u64,
        current_track: s.party.playback.track.as_ref().map(|t| TrackDto {
            id: t.video_id.clone(),
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: String::new(),
            duration_ms: t.duration_ms.unwrap_or(0).max(0) as u64,
            artwork_url: t.thumbnail_url.clone(),
            source_uri: None,
            source_badge: "Party".into(),
        }),
        members: s
            .party
            .members
            .iter()
            .map(|m: &PartyMemberWire| PartyMemberDto {
                member_id: m.member_id.clone(),
                display_name: m.display_name.clone(),
                is_host: m.is_host,
                connected: m.connected,
            })
            .collect(),
        last_activity: activity,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_palette_and_dto_conversions_work() {
        let p = palette_from_image_bytes(b"not-an-image");
        assert_eq!(p.len(), 4);
        assert_eq!(p[0] >> 24, 0xFF);
    }
}
