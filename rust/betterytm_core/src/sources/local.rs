use super::webdav::is_audio_filename;
use crate::storage::{AppStorage, StoredLocalTrack};
use anyhow::Result;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::Accessor;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub fn scan_local_folder(storage: &AppStorage, root_dir: &Path) -> Result<Vec<StoredLocalTrack>> {
    let mut files = Vec::new();
    collect_audio_files(root_dir, &mut files, 0);

    let art_dir = storage.artwork_cache_dir();
    std::fs::create_dir_all(&art_dir)?;
    let now = chrono::Utc::now().timestamp();
    let mut indexed = Vec::new();

    for path in files {
        let path_str = path.to_string_lossy().to_string();
        let id = format!(
            "local:{}",
            hex::encode(&Sha256::digest(path_str.as_bytes())[..12])
        );
        let fallback_title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Unknown Track")
            .to_string();

        let (title, artist, album, duration_ms, artwork_path) =
            match Probe::open(&path).and_then(|p| p.read()) {
                Ok(tagged) => {
                    let dur = tagged.properties().duration().as_millis() as u64;
                    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
                    let (t, a, al, art) = if let Some(t) = tag {
                        let title = t.title().map(|s| s.into_owned()).unwrap_or(fallback_title);
                        let artist = t
                            .artist()
                            .map(|s| s.into_owned())
                            .unwrap_or_else(|| "Unknown Artist".into());
                        let album = t.album().map(|s| s.into_owned()).unwrap_or_default();
                        let art_p = t.pictures().first().and_then(|pic| {
                            let out = art_dir.join(format!(
                                "{}.img",
                                hex::encode(&Sha256::digest(path_str.as_bytes())[..8])
                            ));
                            if !out.exists() {
                                std::fs::write(&out, pic.data()).ok()?;
                            }
                            Some(out.to_string_lossy().to_string())
                        });
                        (title, artist, album, art_p)
                    } else {
                        (fallback_title, "Unknown Artist".into(), String::new(), None)
                    };
                    (t, a, al, dur, art)
                }
                Err(_) => (
                    fallback_title,
                    "Unknown Artist".into(),
                    String::new(),
                    0,
                    None,
                ),
            };

        let record = StoredLocalTrack {
            id,
            file_path: path_str,
            title,
            artist,
            album,
            duration_ms,
            source_kind: "local".into(),
            artwork_path,
            updated_at: now,
        };
        storage.upsert_local_track(&record)?;
        indexed.push(record);
    }

    Ok(indexed)
}

fn collect_audio_files(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth >= 32 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            collect_audio_files(&p, out, depth + 1);
        } else if ft.is_file()
            && p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_audio_filename)
        {
            out.push(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn scans_folder_and_indexes_into_sqlite() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("song.wav");
        let mut f = std::fs::File::create(&wav).unwrap();
        f.write_all(b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00\x01\x00\x02\x00\x44\xac\x00\x00\x10\xb1\x02\x00\x04\x00\x10\x00data\x00\x00\x00\x00").unwrap();
        drop(f);

        let store = AppStorage::open_in_memory().unwrap();
        let list = scan_local_folder(&store, dir.path()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(store.search_local_tracks("song").unwrap().len(), 1);
    }
}
