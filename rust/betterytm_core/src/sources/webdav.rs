use anyhow::Result;
use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebDavConfig {
    pub base_url: String,
    pub username: Option<String>,
    pub password: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebDavEntry {
    pub href: String,
    pub name: String,
    pub is_dir: bool,
    pub content_length: u64,
    pub content_type: Option<String>,
}

impl WebDavConfig {
    pub fn auth_headers(&self) -> HashMap<String, String> {
        let mut h = HashMap::new();
        if let (Some(u), Some(p)) = (&self.username, &self.password) {
            if !u.is_empty() {
                use base64::Engine;
                let tok = base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"));
                h.insert("Authorization".into(), format!("Basic {tok}"));
            }
        }
        h
    }
}

pub async fn list_webdav_directory(
    http: &reqwest::Client,
    cfg: &WebDavConfig,
    rel_path: &str,
) -> Result<Vec<WebDavEntry>> {
    let mut url = reqwest::Url::parse(cfg.base_url.trim())?;
    {
        let mut segs = url
            .path_segments_mut()
            .map_err(|_| anyhow::anyhow!("invalid WebDAV base URL"))?;
        segs.pop_if_empty();
        for seg in rel_path.split('/') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            anyhow::ensure!(seg != "..", "path traversal segment rejected");
            segs.push(seg);
        }
        segs.push("");
    }
    let full_url = url.to_string();

    let method = reqwest::Method::from_bytes(b"PROPFIND")?;
    let mut req = http
        .request(method, &full_url)
        .header("Depth", "1")
        .header("Content-Type", "application/xml; charset=utf-8")
        .body(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <D:propfind xmlns:D="DAV:">
              <D:prop>
                <D:displayname/>
                <D:getcontentlength/>
                <D:getcontenttype/>
                <D:resourcetype/>
              </D:prop>
            </D:propfind>"#,
        );

    for (k, v) in cfg.auth_headers() {
        req = req.header(k, v);
    }

    let xml = req.send().await?.error_for_status()?.text().await?;
    Ok(parse_propfind_xml(&xml, &full_url))
}

pub fn parse_propfind_xml(xml: &str, request_url: &str) -> Vec<WebDavEntry> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut out = Vec::new();
    let mut cur_href = String::new();
    let mut cur_name = String::new();
    let mut cur_len = 0u64;
    let mut cur_type: Option<String> = None;
    let mut cur_is_dir = false;
    let mut in_response = false;
    let mut cur_tag = String::new();

    let req_path = normalize_dav_path(request_url);

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(Event::Start(ref e)) => {
                let tag = local_name(e.name().as_ref()).to_string();
                if tag == "response" {
                    in_response = true;
                    cur_href.clear();
                    cur_name.clear();
                    cur_len = 0;
                    cur_type = None;
                    cur_is_dir = false;
                } else if in_response {
                    if tag == "collection" {
                        cur_is_dir = true;
                    }
                    cur_tag = tag;
                }
            }
            Ok(Event::Empty(ref e)) => {
                if in_response && local_name(e.name().as_ref()) == "collection" {
                    cur_is_dir = true;
                }
            }
            Ok(Event::Text(ref t)) => {
                if in_response {
                    if let Ok(val) = t.unescape() {
                        let txt = val.trim();
                        match cur_tag.as_str() {
                            "href" => cur_href = txt.to_string(),
                            "displayname" => cur_name = txt.to_string(),
                            "getcontentlength" => cur_len = txt.parse().unwrap_or(0),
                            "getcontenttype" if !txt.is_empty() => {
                                cur_type = Some(txt.to_string());
                            }
                            _ => {}
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let qname = e.name();
                let tag = local_name(qname.as_ref());
                if tag == "response" && in_response {
                    in_response = false;
                    let norm_href_path = normalize_dav_path(&cur_href);
                    let href_filename = norm_href_path.rsplit('/').next().unwrap_or("").to_string();
                    let decoded_name = if !cur_name.is_empty() {
                        cur_name.clone()
                    } else {
                        href_filename.clone()
                    };
                    let is_audio = is_audio_filename(&href_filename)
                        || is_audio_filename(&decoded_name)
                        || cur_type
                            .as_deref()
                            .is_some_and(|t| t.to_ascii_lowercase().starts_with("audio/"));
                    if norm_href_path != req_path
                        && (cur_is_dir || is_audio)
                        && !decoded_name.is_empty()
                    {
                        out.push(WebDavEntry {
                            href: cur_href.clone(),
                            name: decoded_name,
                            is_dir: cur_is_dir,
                            content_length: cur_len,
                            content_type: cur_type.clone(),
                        });
                    }
                }
                cur_tag.clear();
            }
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

fn normalize_dav_path(raw: &str) -> String {
    let path_part = if raw.starts_with("http://") || raw.starts_with("https://") {
        reqwest::Url::parse(raw)
            .map(|u| u.path().to_string())
            .unwrap_or_else(|_| raw.to_string())
    } else {
        raw.to_string()
    };
    let decoded = urlencoding::decode(path_part.trim_end_matches('/'))
        .map(|s| s.into_owned())
        .unwrap_or_else(|_| path_part.trim_end_matches('/').to_string());
    decoded
}

pub fn is_audio_filename(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    [
        ".flac", ".alac", ".m4a", ".mp3", ".opus", ".ogg", ".wav", ".aiff", ".aac",
    ]
    .iter()
    .any(|ext| low.ends_with(ext))
}

fn local_name(b: &[u8]) -> &str {
    let s = std::str::from_utf8(b).unwrap_or("");
    s.rsplit(':').next().unwrap_or(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_propfind_entries_filtering_directories_and_audio() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <D:multistatus xmlns:D="DAV:">
          <D:response>
            <D:href>/music/</D:href>
            <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/music/Albums/</D:href>
            <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/music/01%20Track.flac</D:href>
            <D:propstat><D:prop><D:getcontentlength>42000000</D:getcontentlength><D:getcontenttype>audio/flac</D:getcontenttype><D:resourcetype/></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/music/cover.jpg</D:href>
            <D:propstat><D:prop><D:getcontentlength>1024</D:getcontentlength><D:resourcetype/></D:prop></D:propstat>
          </D:response>
        </multistatus>"#;

        let entries = parse_propfind_xml(xml, "https://dav.example.com/music/");
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].name, "Albums");
        assert!(!entries[1].is_dir);
        assert_eq!(entries[1].name, "01 Track.flac");
    }
}
