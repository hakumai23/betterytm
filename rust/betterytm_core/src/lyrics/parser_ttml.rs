use super::model::{LineAlignment, LyricLine, LyricSpan, LyricsDocument, SyncGranularity};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentType {
    Person,
    Group,
    Other,
}

/// Parses Apple Music / BitChord TTML documents into `LyricsDocument`.
/// Matches BitChord rules:
/// - Skips `ttm:role="x-translation"` and `"x-roman"`
/// - Splits `ttm:role="x-bg"` into `background_text` / `background_spans`
/// - Recurses nested timed spans to innermost timed leaves (`LyricSpan`)
/// - Maps `<ttm:agent>` (`v1000` -> Group, `v2000` -> Other) with turn-flipping and >=0.85 inversion
pub fn parse_ttml(
    xml: &str,
    track_key: &str,
    provider_id: &str,
    provider_name: &str,
) -> Option<LyricsDocument> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut agent_types: HashMap<String, AgentType> = HashMap::new();
    agent_types.insert("v1000".into(), AgentType::Group);
    agent_types.insert("v2000".into(), AgentType::Other);

    let mut lines: Vec<LyricLine> = Vec::new();
    let mut in_p = false;
    let mut p_start = 0u64;
    let mut p_end = 0u64;
    let mut p_agent: Option<String> = None;
    let mut skip_depth = 0usize;
    let mut bg_depth = 0usize;
    let mut span_stack: Vec<(u64, u64, bool, bool)> = Vec::new(); // (start, end, is_bg, skip)

    let mut main_text = String::new();
    let mut main_spans: Vec<LyricSpan> = Vec::new();
    let mut bg_text = String::new();
    let mut bg_spans: Vec<LyricSpan> = Vec::new();

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(Event::Start(ref e)) => {
                let qname = e.name();
                let name = local_name(qname.as_ref());
                if name == "agent" {
                    record_agent(e, &mut agent_types);
                } else if name == "p" {
                    let role = attr_val(e, "role").unwrap_or_default();
                    if role == "x-translation" || role == "x-roman" {
                        skip_depth += 1;
                    } else {
                        in_p = true;
                        span_stack.clear();
                        bg_depth = 0;
                        skip_depth = 0;
                        p_start = attr_val(e, "begin")
                            .and_then(|s| parse_ttml_time(&s))
                            .unwrap_or(0);
                        p_end = attr_val(e, "end")
                            .and_then(|s| parse_ttml_time(&s))
                            .unwrap_or(p_start + 3000);
                        p_agent = attr_val(e, "agent");
                        main_text.clear();
                        main_spans.clear();
                        bg_text.clear();
                        bg_spans.clear();
                    }
                } else if in_p && skip_depth == 0 && name == "span" {
                    let role = attr_val(e, "role").unwrap_or_default();
                    let is_skip = role == "x-translation" || role == "x-roman";
                    let started_bg = role == "x-bg";
                    if is_skip {
                        skip_depth += 1;
                    }
                    if started_bg {
                        bg_depth += 1;
                    }
                    let sb = attr_val(e, "begin")
                        .and_then(|s| parse_ttml_time(&s))
                        .unwrap_or_else(|| span_stack.last().map(|x| x.0).unwrap_or(p_start));
                    let se = attr_val(e, "end")
                        .and_then(|s| parse_ttml_time(&s))
                        .unwrap_or_else(|| span_stack.last().map(|x| x.1).unwrap_or(p_end));
                    // Track strictly whether this span opened x-bg so nested syllables keep bg_depth.
                    span_stack.push((sb, se, started_bg, is_skip));
                } else if skip_depth > 0 {
                    skip_depth += 1;
                }
            }
            Ok(Event::Empty(ref e)) => {
                let qname = e.name();
                let name = local_name(qname.as_ref());
                if name == "agent" {
                    record_agent(e, &mut agent_types);
                }
            }
            Ok(Event::Text(ref t)) => {
                if in_p && skip_depth == 0 {
                    let raw = t.unescape().ok()?.into_owned();
                    let norm = collapse_xml_ws(&raw);
                    if !norm.is_empty() {
                        if let Some(&(sb, se, started_bg, is_skip)) = span_stack.last() {
                            if !is_skip {
                                if started_bg || bg_depth > 0 {
                                    push_text_and_span(
                                        &mut bg_text,
                                        &mut bg_spans,
                                        &norm,
                                        sb,
                                        se,
                                        true,
                                    );
                                } else {
                                    push_text_and_span(
                                        &mut main_text,
                                        &mut main_spans,
                                        &norm,
                                        sb,
                                        se,
                                        false,
                                    );
                                }
                            }
                        } else if !norm.trim().is_empty() {
                            if bg_depth > 0 {
                                bg_text.push_str(&norm);
                            } else {
                                main_text.push_str(&norm);
                            }
                        }
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let qname = e.name();
                let name = local_name(qname.as_ref());
                if skip_depth > 0 {
                    skip_depth -= 1;
                    if skip_depth == 0 && name == "span" {
                        if let Some((_, _, started_bg, started_skip)) = span_stack.last().copied() {
                            if started_skip {
                                span_stack.pop();
                                if started_bg && bg_depth > 0 {
                                    bg_depth -= 1;
                                }
                            }
                        }
                    }
                } else if in_p && name == "span" {
                    if let Some((_, _, started_bg, _)) = span_stack.pop() {
                        if started_bg && bg_depth > 0 {
                            bg_depth -= 1;
                        }
                    }
                } else if in_p && name == "p" {
                    in_p = false;
                    span_stack.clear();
                    bg_depth = 0;
                    let trimmed = main_text.trim().to_string();
                    let trimmed_bg = bg_text.trim().to_string();
                    if !trimmed.is_empty() || !trimmed_bg.is_empty() {
                        lines.push(LyricLine {
                            id: lines.len(),
                            start_ms: p_start,
                            end_ms: p_end.max(p_start),
                            text: trimmed,
                            spans: std::mem::take(&mut main_spans),
                            background_text: (!trimmed_bg.is_empty()).then_some(trimmed_bg),
                            background_spans: std::mem::take(&mut bg_spans),
                            background_translation: None,
                            agent: p_agent.take(),
                            alignment: LineAlignment::Start,
                            transliteration: None,
                            translation: None,
                            is_instrumental: false,
                        });
                    }
                }
            }
            Err(_) => return None,
            _ => {}
        }
        buf.clear();
    }

    if lines.is_empty() {
        return None;
    }

    assign_line_alignments(&mut lines, &agent_types);
    let has_words = lines.iter().any(|l| l.spans.len() > 1);
    insert_instrumental_gaps(&mut lines);

    Some(LyricsDocument {
        track_key: track_key.to_string(),
        provider_id: provider_id.to_string(),
        provider_name: provider_name.to_string(),
        granularity: if has_words {
            SyncGranularity::WordSyllable
        } else {
            SyncGranularity::Line
        },
        lines,
        raw_content: xml.to_string(),
    })
}

fn collapse_xml_ws(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut last_ws = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            if !last_ws {
                out.push(' ');
                last_ws = true;
            }
        } else {
            out.push(ch);
            last_ws = false;
        }
    }
    out
}

fn push_text_and_span(
    text_acc: &mut String,
    spans: &mut Vec<LyricSpan>,
    raw: &str,
    start_ms: u64,
    end_ms: u64,
    is_background: bool,
) {
    let starts_with_ws = raw.chars().next().is_some_and(|c| c.is_whitespace());
    let word_start = text_acc.is_empty()
        || text_acc.chars().last().is_some_and(|c| c.is_whitespace())
        || starts_with_ws;

    text_acc.push_str(raw);
    if !raw.trim().is_empty() {
        spans.push(LyricSpan {
            text: raw.to_string(),
            start_ms,
            end_ms: end_ms.max(start_ms),
            is_word_start: word_start,
            is_background,
        });
    }
}

fn assign_line_alignments(lines: &mut [LyricLine], agent_types: &HashMap<String, AgentType>) {
    let mut left = true;
    let mut last_voice: Option<String> = None;
    let mut placed = 0usize;
    let mut rightward = 0usize;

    // Seed initial side from first non-group voice
    if let Some(first_agent) = lines.iter().find_map(|l| l.agent.as_ref()) {
        if agent_types.get(first_agent).copied() == Some(AgentType::Other) {
            left = false;
        }
    }

    for line in lines.iter_mut() {
        let Some(agent) = line.agent.as_ref() else {
            line.alignment = LineAlignment::Start;
            continue;
        };
        let kind = agent_types.get(agent).copied().unwrap_or(AgentType::Person);
        if kind == AgentType::Group {
            line.alignment = LineAlignment::Center;
            continue;
        }
        if last_voice.as_deref() != Some(agent.as_str()) {
            if last_voice.is_some() {
                left = !left;
            }
            last_voice = Some(agent.clone());
        }
        placed += 1;
        if left {
            line.alignment = LineAlignment::Start;
        } else {
            line.alignment = LineAlignment::End;
            rightward += 1;
        }
    }

    if placed > 0 && (rightward as f32 / placed as f32) >= 0.85 {
        for line in lines.iter_mut() {
            line.alignment = match line.alignment {
                LineAlignment::Start => LineAlignment::End,
                LineAlignment::End => LineAlignment::Start,
                LineAlignment::Center => LineAlignment::Center,
            };
        }
    }
}

pub fn insert_instrumental_gaps(lines: &mut Vec<LyricLine>) {
    if lines.is_empty() {
        return;
    }
    let mut out = Vec::with_capacity(lines.len() + 4);
    if lines[0].start_ms >= 5000 {
        out.push(LyricLine {
            id: 0,
            start_ms: 0,
            end_ms: lines[0].start_ms,
            text: String::new(),
            spans: Vec::new(),
            background_text: None,
            background_spans: Vec::new(),
            background_translation: None,
            agent: None,
            alignment: LineAlignment::Center,
            transliteration: None,
            translation: None,
            is_instrumental: true,
        });
    }
    for (idx, line) in lines.iter().enumerate() {
        let mut cloned = line.clone();
        cloned.id = out.len();
        out.push(cloned);
        if let Some(next) = lines.get(idx + 1) {
            let gap = next.start_ms.saturating_sub(line.end_ms);
            if gap >= 5500 {
                out.push(LyricLine {
                    id: out.len(),
                    start_ms: line.end_ms,
                    end_ms: next.start_ms,
                    text: String::new(),
                    spans: Vec::new(),
                    background_text: None,
                    background_spans: Vec::new(),
                    background_translation: None,
                    agent: None,
                    alignment: LineAlignment::Center,
                    transliteration: None,
                    translation: None,
                    is_instrumental: true,
                });
            }
        }
    }
    *lines = out;
}

fn record_agent(e: &BytesStart<'_>, map: &mut HashMap<String, AgentType>) {
    if let Some(id) = attr_val(e, "id") {
        let kind = match attr_val(e, "type").as_deref() {
            Some("group") => AgentType::Group,
            Some("other") => AgentType::Other,
            _ => AgentType::Person,
        };
        map.insert(id, kind);
    }
}

fn local_name(bytes: &[u8]) -> &str {
    let s = std::str::from_utf8(bytes).unwrap_or("");
    s.rsplit(':').next().unwrap_or(s)
}

fn attr_val(e: &BytesStart<'_>, target_local: &str) -> Option<String> {
    for a in e.attributes().flatten() {
        if local_name(a.key.as_ref()) == target_local {
            return a.unescape_value().ok().map(|v| v.into_owned());
        }
    }
    None
}

pub fn parse_ttml_time(raw: &str) -> Option<u64> {
    let s = raw.trim();
    if let Some(ms_str) = s.strip_suffix("ms") {
        return ms_str.trim().parse::<f64>().ok().map(|v| v.round() as u64);
    }
    let clean = s.strip_suffix('s').unwrap_or(s).trim();
    let parts: Vec<&str> = clean.split(':').collect();
    let secs: f64 = match parts.len() {
        1 => parts[0].parse().ok()?,
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let sec: f64 = parts[1].parse().ok()?;
            m * 60.0 + sec
        }
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let sec: f64 = parts[2].parse().ok()?;
            h * 3600.0 + m * 60.0 + sec
        }
        _ => return None,
    };
    Some((secs * 1000.0).round() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ttml_syllables_background_and_agents() {
        let xml = r#"
        <tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata">
          <head>
            <metadata>
              <ttm:agent xml:id="v1" type="person"/>
              <ttm:agent xml:id="v2" type="person"/>
            </metadata>
          </head>
          <body><div>
            <p begin="0:06.000" end="0:10.000" ttm:agent="v1">
              <span begin="6.0s" end="7.0s">Hel</span><span begin="7.0s" end="8.0s">lo </span>
              <span begin="8.0s" end="9.5s">world</span>
              <span ttm:role="x-bg" begin="8.5s" end="9.8s">(yeah)</span>
              <span ttm:role="x-translation" begin="6.0s" end="9.5s">ignored</span>
            </p>
            <p begin="0:10.500" end="0:13.000" ttm:agent="v2">
              <span begin="10500ms" end="13000ms">Answer me</span>
            </p>
          </div></body>
        </tt>"#;

        let doc = parse_ttml(xml, "t1", "bini", "BiniLyrics").expect("valid ttml");
        assert_eq!(doc.granularity, SyncGranularity::WordSyllable);
        // Should insert opening 6s instrumental slot + 2 lyric lines
        assert_eq!(doc.lines.len(), 3);
        assert!(doc.lines[0].is_instrumental);
        assert_eq!(doc.lines[1].text, "Hello world");
        assert_eq!(doc.lines[1].spans.len(), 3);
        assert!(!doc.lines[1].spans[1].is_word_start); // "lo " continues "Hel"
        assert!(doc.lines[1].spans[2].is_word_start); // "world" after trailing space
        assert_eq!(doc.lines[1].background_text.as_deref(), Some("(yeah)"));
        assert_eq!(doc.lines[1].alignment, LineAlignment::Start);
        assert_eq!(doc.lines[2].alignment, LineAlignment::End);
    }

    #[test]
    fn parses_nested_bg_syllables_and_nested_translation_spans() {
        let xml = r#"
        <tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttm="http://www.w3.org/ns/ttml#metadata">
          <body><div>
            <p begin="1.0s" end="5.0s">
              <span begin="1.0s" end="2.5s">Main line</span>
              <span ttm:role="x-bg"><span begin="2.5s" end="3.0s">oooh </span><span begin="3.0s" end="4.0s">yeah</span></span>
              <span ttm:role="x-translation"><span>翻訳</span>テキスト</span>
            </p>
          </div></body>
        </tt>"#;

        let doc = parse_ttml(xml, "t2", "bini", "BiniLyrics").expect("valid ttml");
        let line = doc.lines.iter().find(|l| !l.is_instrumental).unwrap();
        assert_eq!(line.text, "Main line");
        assert_eq!(line.background_text.as_deref(), Some("oooh yeah"));
        assert_eq!(line.background_spans.len(), 2);
    }
}
