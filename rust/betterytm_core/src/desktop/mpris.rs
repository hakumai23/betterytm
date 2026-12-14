use crate::audio::engine::{AudioEngine, EngineCommand, PlaybackStateSnapshot};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

#[derive(Debug, Clone)]
pub enum MprisUserAction {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
    Stop,
    SeekToMs(u64),
}

struct MprisRoot;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl MprisRoot {
    fn raise(&self) {}
    fn quit(&self) {}

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> String {
        "BetterYTM".into()
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        "com.betterytm.betterytm".into()
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        vec!["https".into(), "file".into()]
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        vec![
            "audio/mpeg".into(),
            "audio/flac".into(),
            "audio/mp4".into(),
            "audio/ogg".into(),
        ]
    }
}

struct MprisPlayer {
    state: Arc<Mutex<PlaybackStateSnapshot>>,
    actions: mpsc::UnboundedSender<MprisUserAction>,
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl MprisPlayer {
    fn next(&self) {
        let _ = self.actions.send(MprisUserAction::Next);
    }

    fn previous(&self) {
        let _ = self.actions.send(MprisUserAction::Previous);
    }

    fn pause(&self) {
        let _ = self.actions.send(MprisUserAction::Pause);
    }

    fn play_pause(&self) {
        let _ = self.actions.send(MprisUserAction::PlayPause);
    }

    fn stop(&self) {
        let _ = self.actions.send(MprisUserAction::Stop);
    }

    fn play(&self) {
        let _ = self.actions.send(MprisUserAction::Play);
    }

    fn seek(&self, offset_us: i64) {
        let cur = self.state.lock().expect("mpris state").position_ms as i64;
        let next = (cur + offset_us / 1000).max(0) as u64;
        let _ = self.actions.send(MprisUserAction::SeekToMs(next));
    }

    fn set_position(&self, _track_id: ObjectPath<'_>, position_us: i64) {
        let ms = (position_us / 1000).max(0) as u64;
        let _ = self.actions.send(MprisUserAction::SeekToMs(ms));
    }

    #[zbus(property)]
    fn playback_status(&self) -> String {
        let s = self.state.lock().expect("mpris state");
        if s.is_playing {
            "Playing".into()
        } else if s.current_track.is_some() {
            "Paused".into()
        } else {
            "Stopped".into()
        }
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.state.lock().expect("mpris state").volume as f64
    }

    #[zbus(property)]
    fn position(&self) -> i64 {
        let s = self.state.lock().expect("mpris state");
        (s.position_ms as i64) * 1000
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<String, OwnedValue> {
        let s = self.state.lock().expect("mpris state");
        let mut map = HashMap::new();
        if let Some(t) = &s.current_track {
            let track_obj = format!("/org/betterytm/Track/{}", sanitize_path(&t.id));
            if let Ok(op) = ObjectPath::try_from(track_obj.as_str()) {
                if let Ok(ov) = OwnedValue::try_from(Value::from(op)) {
                    map.insert("mpris:trackid".into(), ov);
                }
            }
            if let Ok(ov) = OwnedValue::try_from(Value::from((s.duration_ms as i64) * 1000)) {
                map.insert("mpris:length".into(), ov);
            }
            if let Ok(ov) = OwnedValue::try_from(Value::from(t.title.clone())) {
                map.insert("xesam:title".into(), ov);
            }
            if let Ok(ov) = OwnedValue::try_from(Value::from(vec![t.artist.clone()])) {
                map.insert("xesam:artist".into(), ov);
            }
            if !t.album.is_empty() {
                if let Ok(ov) = OwnedValue::try_from(Value::from(t.album.clone())) {
                    map.insert("xesam:album".into(), ov);
                }
            }
            if let Some(art) = &t.artwork_url {
                if let Ok(ov) = OwnedValue::try_from(Value::from(art.clone())) {
                    map.insert("mpris:artUrl".into(), ov);
                }
            }
        }
        map
    }
}

fn sanitize_path(id: &str) -> String {
    let clean: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if clean.is_empty() {
        "none".into()
    } else {
        clean
    }
}

pub fn spawn_mpris_service(
    engine: AudioEngine,
    actions_tx: mpsc::UnboundedSender<MprisUserAction>,
) {
    let state = Arc::new(Mutex::new(engine.snapshot()));
    let state_clone = Arc::clone(&state);
    let rx = engine.subscribe();

    tokio::spawn(async move {
        let Ok(conn) = zbus::Connection::session().await else {
            return;
        };
        let path = "/org/mpris/MediaPlayer2";
        if conn.object_server().at(path, MprisRoot).await.is_err() {
            return;
        }
        let player = MprisPlayer {
            state: state_clone,
            actions: actions_tx,
        };
        if conn.object_server().at(path, player).await.is_err() {
            return;
        }
        if conn
            .request_name("org.mpris.MediaPlayer2.betterytm")
            .await
            .is_err()
        {
            return;
        }

        let mut last_track_id: Option<String> = None;
        let mut last_playing = false;

        loop {
            while let Ok(snap) = rx.try_recv() {
                let tid = snap.current_track.as_ref().map(|t| t.id.clone());
                let playing = snap.is_playing;
                *state.lock().expect("mpris state") = snap;

                if tid != last_track_id || playing != last_playing {
                    last_track_id = tid;
                    last_playing = playing;
                    if let Ok(iface_ref) =
                        conn.object_server().interface::<_, MprisPlayer>(path).await
                    {
                        let iface = iface_ref.get().await;
                        let ctx: &SignalEmitter<'_> = iface_ref.signal_emitter();
                        let _ = iface.playback_status_changed(ctx).await;
                        let _ = iface.metadata_changed(ctx).await;
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    });

    // Wire basic seek/play/pause directly if caller doesn't intercept
    let _ = &engine;
    let _ = EngineCommand::Play;
}
