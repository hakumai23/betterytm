use crate::storage::{AppStorage, StoredDownload};
use anyhow::{Context, Result};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::Accessor;
use std::collections::HashMap;
use std::path::Path;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub artwork_url: Option<String>,
    pub stream_url: String,
    pub request_headers: HashMap<String, String>,
    pub extension: String,
    pub bitrate_kbps: u32,
    pub synced_lrc: Option<String>,
}

fn sanitize_extension(raw: &str) -> &'static str {
    let trimmed = raw.trim().trim_start_matches('.').to_ascii_lowercase();
    match trimmed.as_str() {
        "" | "m4a" | "mp4" => "m4a",
        "webm" => "webm",
        "opus" => "opus",
        "ogg" => "ogg",
        "flac" => "flac",
        "mp3" => "mp3",
        "wav" => "wav",
        _ => "bin",
    }
}

pub async fn download_track_with_tags<F>(
    client: &reqwest::Client,
    storage: &AppStorage,
    req: DownloadRequest,
    mut on_progress: F,
) -> Result<StoredDownload>
where
    F: FnMut(u64, Option<u64>) + Send,
{
    let dl_dir = storage.downloads_dir();
    tokio::fs::create_dir_all(&dl_dir).await?;
    let mut safe_id: String = req
        .track_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe_id.trim_matches('_').is_empty() {
        safe_id = uuid::Uuid::new_v4().to_string();
    }
    let ext = sanitize_extension(&req.extension);
    let target_path = dl_dir.join(format!("{safe_id}.{ext}"));
    anyhow::ensure!(
        target_path.parent() == Some(dl_dir.as_path()),
        "invalid download path"
    );
    let part_path = dl_dir.join(format!("{safe_id}.{ext}.part"));

    let dl_client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(15))
        .build()
        .unwrap_or_else(|_| client.clone());
    let mut request = dl_client.get(&req.stream_url);
    for (k, v) in &req.request_headers {
        request = request.header(k, v);
    }

    let resp = request
        .send()
        .await
        .context("download request failed")?
        .error_for_status()
        .context("download HTTP status error")?;

    let total_len = resp.content_length();
    let mut file = tokio::fs::File::create(&part_path).await?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;

    use futures_util::StreamExt;
    let write_res: Result<()> = async {
        while let Some(chunk) = stream.next().await {
            let bytes = chunk?;
            file.write_all(&bytes).await?;
            downloaded += bytes.len() as u64;
            on_progress(downloaded, total_len);
        }
        file.flush().await?;
        Ok(())
    }
    .await;
    drop(file);
    if let Err(e) = write_res {
        let _ = tokio::fs::remove_file(&part_path).await;
        return Err(e);
    }
    tokio::fs::rename(&part_path, &target_path).await?;

    let artwork_bytes = if let Some(url) = &req.artwork_url {
        match dl_client.get(url).send().await {
            Ok(r) if r.status().is_success() => r.bytes().await.ok().map(|b| b.to_vec()),
            _ => None,
        }
    } else {
        None
    };

    let _ = embed_metadata(
        &target_path,
        &req.title,
        &req.artist,
        &req.album,
        artwork_bytes.as_deref(),
        req.synced_lrc.as_deref(),
    );

    let final_size = tokio::fs::metadata(&target_path)
        .await
        .map(|m| m.len() as i64)
        .unwrap_or(downloaded as i64);

    let record = StoredDownload {
        track_id: req.track_id,
        title: req.title,
        artist: req.artist,
        album: req.album,
        artwork_url: req.artwork_url,
        file_path: target_path.to_string_lossy().to_string(),
        format: ext.to_string(),
        bitrate_kbps: req.bitrate_kbps,
        status: "completed".to_string(),
        size_bytes: final_size,
        created_at: chrono::Utc::now().timestamp(),
    };
    storage.upsert_download(&record)?;
    Ok(record)
}

pub fn embed_metadata(
    path: &Path,
    title: &str,
    artist: &str,
    album: &str,
    artwork: Option<&[u8]>,
    lyrics: Option<&str>,
) -> Result<()> {
    let mut tagged_file = Probe::open(path)?.guess_file_type()?.read()?;
    let primary_type = tagged_file.primary_tag_type();
    if tagged_file.primary_tag().is_none() {
        tagged_file.insert_tag(lofty::tag::Tag::new(primary_type));
    }
    if let Some(tag) = tagged_file.primary_tag_mut() {
        tag.set_title(title.to_string());
        tag.set_artist(artist.to_string());
        if !album.is_empty() {
            tag.set_album(album.to_string());
        }
        if let Some(lyr) = lyrics {
            tag.insert_text(lofty::tag::ItemKey::Lyrics, lyr.to_string());
        }
        if let Some(bytes) = artwork {
            let mime = if bytes.starts_with(b"\x89PNG") {
                MimeType::Png
            } else {
                MimeType::Jpeg
            };
            tag.push_picture(
                Picture::unchecked(bytes.to_vec())
                    .pic_type(PictureType::CoverFront)
                    .mime_type(mime)
                    .build(),
            );
        }
    }
    tagged_file.save_to_path(path, WriteOptions::default())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn embed_metadata_roundtrip_on_wav_with_id3() {
        let dir = tempfile::tempdir().unwrap();
        let wav_path = dir.path().join("sample.wav");
        // Minimal valid 16-bit PCM WAV header + 1 sample
        let mut f = std::fs::File::create(&wav_path).unwrap();
        let data_len: u32 = 4;
        let riff_len: u32 = 36 + data_len;
        f.write_all(b"RIFF").unwrap();
        f.write_all(&riff_len.to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&2u16.to_le_bytes()).unwrap();
        f.write_all(&44100u32.to_le_bytes()).unwrap();
        f.write_all(&(44100u32 * 4).to_le_bytes()).unwrap();
        f.write_all(&4u16.to_le_bytes()).unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&data_len.to_le_bytes()).unwrap();
        f.write_all(&[0u8; 4]).unwrap();
        drop(f);

        embed_metadata(
            &wav_path,
            "Test Song",
            "Test Artist",
            "Test Album",
            None,
            Some("[00:01.00]Hello"),
        )
        .unwrap();

        let read_back = Probe::open(&wav_path).unwrap().read().unwrap();
        let tag = read_back.primary_tag().expect("tag present");
        assert_eq!(tag.title().as_deref(), Some("Test Song"));
        assert_eq!(tag.artist().as_deref(), Some("Test Artist"));
    }

    #[test]
    fn sanitize_extension_blocks_path_traversal() {
        assert_eq!(sanitize_extension("m4a/../../evil"), "bin");
        assert_eq!(sanitize_extension(".WEBM"), "webm");
        assert_eq!(sanitize_extension(""), "m4a");
        assert_eq!(sanitize_extension("opus"), "opus");
    }
}
