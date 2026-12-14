use super::model::{LineAlignment, LyricLine, LyricSpan, LyricsDocument, SyncGranularity};
use super::parser_ttml::insert_instrumental_gaps;
use regex::Regex;

/// Parses standard LRC (`[mm:ss.xx]line`), Enhanced A2 LRC (`[mm:ss.xx]<mm:ss.xx>word`),
/// QQ QRC (`[startMs,durMs]word(wordStart,wordDur)`), or plain lyrics.
pub fn parse_lrc_or_plain(
    raw: &str,
    track_key: &str,
    provider_id: &str,
    provider_name: &str,
) -> Option<LyricsDocument> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(doc) = try_parse_qrc(trimmed, track_key, provider_id, provider_name) {
        return Some(doc);
    }

    let line_re = Regex::new(r"^((?:\[\d{1,3}:\d{2}(?:[.:]\d{1,3})?\])+)\s*(.*)$").unwrap();
    let tag_re = Regex::new(r"\[(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?\]").unwrap();
    let word_re = Regex::new(r"<(\d{1,3}):(\d{2})(?:[.:](\d{1,3}))?>([^<]*)").unwrap();

    let mut entries: Vec<(u64, String, Vec<LyricSpan>)> = Vec::new();
    for raw_line in trimmed.lines() {
        let l = raw_line.trim();
        if let Some(cap) = line_re.captures(l) {
            let stamps = cap.get(1).map(|m| m.as_str()).unwrap_or("");
            let body = cap.get(2).map(|m| m.as_str()).unwrap_or("").trim();
            if body.is_empty() {
                continue;
            }
            for tcap in tag_re.captures_iter(stamps) {
                if let Some(ms) = parse_mm_ss_frac(
                    tcap.get(1).unwrap().as_str(),
                    tcap.get(2).unwrap().as_str(),
                    tcap.get(3).map(|m| m.as_str()),
                ) {
                    let mut spans = Vec::new();
                    let mut plain = String::new();
                    if word_re.is_match(body) {
                        for wcap in word_re.captures_iter(body) {
                            let wms = parse_mm_ss_frac(
                                wcap.get(1).unwrap().as_str(),
                                wcap.get(2).unwrap().as_str(),
                                wcap.get(3).map(|m| m.as_str()),
                            )
                            .unwrap_or(ms);
                            let wtxt = wcap.get(4).map(|m| m.as_str()).unwrap_or("");
                            plain.push_str(wtxt);
                            if !wtxt.trim().is_empty() {
                                spans.push(LyricSpan {
                                    text: wtxt.to_string(),
                                    start_ms: wms,
                                    end_ms: wms + 400,
                                    is_word_start: true,
                                    is_background: false,
                                });
                            }
                        }
                        for i in 0..spans.len().saturating_sub(1) {
                            spans[i].end_ms = spans[i + 1].start_ms.max(spans[i].start_ms);
                        }
                    } else {
                        plain = body.to_string();
                    }
                    entries.push((ms, plain.trim().to_string(), spans));
                }
            }
        }
    }

    if !entries.is_empty() {
        entries.sort_by_key(|(ms, _, _)| *ms);
        let mut lines: Vec<LyricLine> = Vec::with_capacity(entries.len());
        for i in 0..entries.len() {
            let (start_ms, ref text, ref spans) = entries[i];
            let end_ms = entries
                .get(i + 1)
                .map(|(n, _, _)| *n)
                .unwrap_or(start_ms + 4000);
            let (main_t, bg_t) = split_trailing_bg_parens(text);
            let mut fixed_spans = spans.clone();
            if let Some(last) = fixed_spans.last_mut() {
                last.end_ms = end_ms.max(last.start_ms);
            }
            lines.push(LyricLine {
                id: i,
                start_ms,
                end_ms,
                text: main_t,
                spans: fixed_spans,
                background_text: bg_t,
                background_spans: Vec::new(),
                background_translation: None,
                agent: None,
                alignment: LineAlignment::Start,
                transliteration: None,
                translation: None,
                is_instrumental: false,
            });
        }
        let has_words = lines.iter().any(|l| l.spans.len() > 1);
        insert_instrumental_gaps(&mut lines);
        return Some(LyricsDocument {
            track_key: track_key.to_string(),
            provider_id: provider_id.to_string(),
            provider_name: provider_name.to_string(),
            granularity: if has_words {
                SyncGranularity::WordSyllable
            } else {
                SyncGranularity::Line
            },
            lines,
            raw_content: trimmed.to_string(),
        });
    }

    // Plain text fallback
    let lines: Vec<LyricLine> = trimmed
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .enumerate()
        .map(|(idx, t)| LyricLine {
            id: idx,
            start_ms: 0,
            end_ms: 0,
            text: t.to_string(),
            spans: Vec::new(),
            background_text: None,
            background_spans: Vec::new(),
            background_translation: None,
            agent: None,
            alignment: LineAlignment::Start,
            transliteration: None,
            translation: None,
            is_instrumental: false,
        })
        .collect();

    (!lines.is_empty()).then(|| LyricsDocument {
        track_key: track_key.to_string(),
        provider_id: provider_id.to_string(),
        provider_name: provider_name.to_string(),
        granularity: SyncGranularity::None,
        lines,
        raw_content: trimmed.to_string(),
    })
}

fn try_parse_qrc(
    raw: &str,
    track_key: &str,
    provider_id: &str,
    provider_name: &str,
) -> Option<LyricsDocument> {
    let qrc_line_re = Regex::new(r"^\[(\d+),(\d+)\](.+)$").unwrap();
    let qrc_word_re = Regex::new(r"([^\(\[]+)\((\d+),(\d+)\)").unwrap();
    let mut lines = Vec::new();

    for l in raw.lines() {
        let lt = l.trim();
        let Some(cap) = qrc_line_re.captures(lt) else {
            continue;
        };
        let start_ms: u64 = cap.get(1)?.as_str().parse().ok()?;
        let dur_ms: u64 = cap.get(2)?.as_str().parse().ok()?;
        let body = cap.get(3)?.as_str();
        let mut text = String::new();
        let mut spans = Vec::new();
        for w in qrc_word_re.captures_iter(body) {
            let wt = w.get(1).unwrap().as_str();
            let ws: u64 = w.get(2).unwrap().as_str().parse().unwrap_or(start_ms);
            let wd: u64 = w.get(3).unwrap().as_str().parse().unwrap_or(200);
            text.push_str(wt);
            if !wt.trim().is_empty() {
                spans.push(LyricSpan {
                    text: wt.to_string(),
                    start_ms: ws,
                    end_ms: ws + wd,
                    is_word_start: true,
                    is_background: false,
                });
            }
        }
        if !text.trim().is_empty() {
            lines.push(LyricLine {
                id: lines.len(),
                start_ms,
                end_ms: start_ms + dur_ms,
                text: text.trim().to_string(),
                spans,
                background_text: None,
                background_spans: Vec::new(),
                background_translation: None,
                agent: None,
                alignment: LineAlignment::Start,
                transliteration: None,
                translation: None,
                is_instrumental: false,
            });
        }
    }

    if lines.is_empty() {
        return None;
    }
    insert_instrumental_gaps(&mut lines);
    Some(LyricsDocument {
        track_key: track_key.to_string(),
        provider_id: provider_id.to_string(),
        provider_name: provider_name.to_string(),
        granularity: SyncGranularity::WordSyllable,
        lines,
        raw_content: raw.to_string(),
    })
}

fn split_trailing_bg_parens(line: &str) -> (String, Option<String>) {
    let trimmed = line.trim();
    if trimmed.ends_with(')') {
        if let Some(open) = trimmed.rfind('(') {
            if open > 2 {
                let main_part = trimmed[..open].trim().to_string();
                let bg_part = trimmed[open..].trim().to_string();
                if !main_part.is_empty() {
                    return (main_part, Some(bg_part));
                }
            }
        }
    }
    (trimmed.to_string(), None)
}

fn parse_mm_ss_frac(m_str: &str, s_str: &str, frac_str: Option<&str>) -> Option<u64> {
    let m: u64 = m_str.parse().ok()?;
    let s: u64 = s_str.parse().ok()?;
    let ms: u64 = match frac_str {
        Some(f) if f.len() == 1 => f.parse::<u64>().ok()? * 100,
        Some(f) if f.len() == 2 => f.parse::<u64>().ok()? * 10,
        Some(f) if f.len() >= 3 => f[..3].parse::<u64>().ok()?,
        _ => 0,
    };
    Some((m * 60 + s) * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_enhanced_lrc_and_background_parens() {
        let lrc = "[00:01.00]<00:01.00>Hello <00:01.50>world\n[00:04.00]Sing along (yeah yeah)\n";
        let doc = parse_lrc_or_plain(lrc, "k1", "lrclib", "LRCLIB").unwrap();
        assert_eq!(doc.granularity, SyncGranularity::WordSyllable);
        assert_eq!(doc.lines[0].spans.len(), 2);
        assert_eq!(doc.lines[1].text, "Sing along");
        assert_eq!(doc.lines[1].background_text.as_deref(), Some("(yeah yeah)"));
    }

    #[test]
    fn parses_qrc_format() {
        let qrc = "[1000,2000]Hel(1000,500)lo(1500,500) world(2000,1000)\n";
        let doc = parse_lrc_or_plain(qrc, "k2", "better_lyrics", "BetterLyrics").unwrap();
        assert_eq!(doc.granularity, SyncGranularity::WordSyllable);
        assert_eq!(doc.lines[0].spans.len(), 3);
    }
}
