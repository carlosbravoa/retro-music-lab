//! Text `.score` (v1 and v2) -> [`Song`]. Parsing is validation: every bad line
//! reports its number, which is what an LLM needs to fix its own output.

use crate::model::*;
use crate::notes::parse_note_token;

#[derive(Debug, Clone, thiserror::Error)]
#[error("line {line}: {msg}")]
pub struct ParseError {
    pub line: usize,
    pub msg: String,
}

fn err(line: usize, msg: impl Into<String>) -> ParseError {
    ParseError { line, msg: msg.into() }
}

/// Split a line into whitespace-separated tokens, keeping `"quoted strings"` whole
/// (quotes removed; `key="a b"` is the one token `key=a b`). A `#` preceded by
/// whitespace starts a comment.
pub fn tokenize(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut prev_space = true;
    for c in line.chars() {
        if in_quote {
            if c == '"' {
                in_quote = false;
                out.push(std::mem::take(&mut cur));
                prev_space = false;
            } else {
                cur.push(c);
            }
            continue;
        }
        if c == '"' {
            // `key="a value"` stays one token: the quoted part joins the key
            if !cur.is_empty() && !cur.ends_with('=') {
                out.push(std::mem::take(&mut cur));
            }
            in_quote = true;
        } else if c == '#' && prev_space {
            break;
        } else if c.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_space = true;
            continue;
        } else {
            cur.push(c);
        }
        prev_space = false;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A line without its trailing comment, and the comment (from its `#`,
/// trimmed): the `#` that [`tokenize`] stops at, outside quotes and after
/// whitespace.
pub fn split_comment(line: &str) -> (&str, Option<&str>) {
    let mut in_quote = false;
    let mut prev_space = true;
    for (i, c) in line.char_indices() {
        if c == '"' {
            in_quote = !in_quote;
        } else if c == '#' && prev_space && !in_quote {
            return (&line[..i], Some(line[i..].trim()));
        }
        prev_space = c.is_whitespace();
    }
    (line, None)
}

/// A comment line the writer produces itself (`# SCORE v2`, the column
/// legend): not kept, so a save does not repeat it.
fn writer_comment(line: &str) -> bool {
    let l = line.trim();
    l.starts_with("# SCORE v") || l.starts_with("# Columns:") || l.starts_with("# Positions are 1-based")
}

/// A GM program by number (`68`) or name (`Oboe`, `"acoustic grand
/// piano"`: case, spaces and punctuation forgiven).
pub fn parse_program(v: &str) -> Option<u8> {
    if let Ok(n) = v.trim().parse::<u32>() {
        return (n <= 127).then_some(n as u8);
    }
    let norm = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_ascii_lowercase();
    let want = norm(v);
    if want.is_empty() {
        return None;
    }
    crate::notes::GM_PROGRAMS.iter().position(|n| norm(n) == want).map(|i| i as u8)
}

fn split_kv(tok: &str) -> Option<(&str, &str)> {
    let (k, v) = tok.split_once('=')?;
    if k.is_empty() || k.chars().any(|c| !(c.is_alphanumeric() || c == '_' || c == '-')) {
        return None;
    }
    Some((k, v))
}

/// Parse `bar:beat` -> tick.
fn parse_pos(song: &Song, tok: &str, line: usize) -> Result<Tick, ParseError> {
    let (bar, beat) = tok.split_once(':').ok_or_else(|| err(line, format!("bad position '{tok}', want bar:beat")))?;
    let bar: u32 = bar.parse().map_err(|_| err(line, format!("bad bar in '{tok}'")))?;
    let beat: f64 = beat.parse().map_err(|_| err(line, format!("bad beat in '{tok}'")))?;
    if bar == 0 || beat < 1.0 {
        return Err(err(line, format!("position '{tok}' is 1-based (first beat is 001:01.00)")));
    }
    // with TIME lines a beat must be inside its bar (without them a beat
    // past the bar's end runs on, as it always did)
    if song.has_time_changes() {
        let sig = song.sig_at_bar(bar);
        let len = sig.quarters_per_bar();
        if ((beat - 1.0) * PPQ as f64).round() >= (len * PPQ as f64).round() {
            let last = format!("{:05.2}", 1.0 + len);
            return Err(err(line, format!("position '{tok}' is past the end of bar {bar}: the bar is {sig}, its beats (quarter notes) run from 01.00 to before {last}")));
        }
    }
    Ok(song.tick_at(bar, beat))
}

/// A `## TIME <bar> <num>/<den>` line's tokens.
fn parse_time_change(toks: &[String], line: usize) -> Result<TimeChange, ParseError> {
    let want = "TIME needs a bar and a signature, like ## TIME 9 6/8";
    let bar: u32 = toks.first().ok_or_else(|| err(line, want))?.parse().map_err(|_| err(line, format!("bad bar '{}' in TIME, {want}", toks[0])))?;
    if bar == 0 {
        return Err(err(line, "TIME bars are 1-based (bar 1 is the header's time_signature)"));
    }
    let sig_tok = toks.get(1).ok_or_else(|| err(line, want))?;
    let sig = TimeSig::parse(sig_tok).ok_or_else(|| err(line, format!("bad time signature '{sig_tok}' in TIME, want n/d with d 1, 2, 4, 8, 16, 32 or 64")))?;
    let mut attrs: Attrs = Vec::new();
    for t in &toks[2..] {
        let (k, v) = split_kv(t).ok_or_else(|| err(line, format!("unexpected token '{t}' in TIME")))?;
        attrs.push((k.to_string(), v.to_string()));
    }
    Ok(TimeChange { bar, sig, attrs, comments: Comments::default() })
}

/// Every `## TIME` line of a file, read before the notes so a position
/// means the same wherever the TIME lines are written.
fn scan_time_changes(text: &str) -> Result<Vec<TimeChange>, ParseError> {
    let mut out: Vec<TimeChange> = Vec::new();
    for (idx, raw) in text.lines().enumerate() {
        let Some((kind, toks)) = block_tokens(raw.trim_end()) else { continue };
        if kind != "TIME" {
            continue;
        }
        let c = parse_time_change(&toks, idx + 1)?;
        if out.iter().any(|x| x.bar == c.bar) {
            return Err(err(idx + 1, format!("second TIME line for bar {}", c.bar)));
        }
        out.push(c);
    }
    out.sort_by_key(|c| c.bar);
    Ok(out)
}

fn parse_beats(tok: &str, line: usize, what: &str) -> Result<Tick, ParseError> {
    let b: f64 = tok.parse().map_err(|_| err(line, format!("bad {what} '{tok}'")))?;
    if b < 0.0 {
        return Err(err(line, format!("negative {what}")));
    }
    Ok((b * PPQ as f64).round() as Tick)
}

fn parse_header_line(song: &mut Song, key: &str, value: &str, line: usize) -> Result<(), ParseError> {
    let v = value.trim();
    match key {
        "title" => song.title = v.to_string(),
        "source" => song.source = v.to_string(),
        "tempo" => {
            let num = v.split_whitespace().next().unwrap_or("");
            let bpm: f64 = num.parse().map_err(|_| err(line, format!("bad tempo '{v}'")))?;
            if bpm <= 0.0 {
                return Err(err(line, "tempo must be positive"));
            }
            song.tempos = vec![TempoChange { tick: 0, bpm }];
        }
        "time_signature" => {
            let (n, d) = v.split_once('/').ok_or_else(|| err(line, format!("bad time signature '{v}'")))?;
            let num: u8 = n.trim().parse().map_err(|_| err(line, "bad time signature numerator"))?;
            let den: u8 = d.split_whitespace().next().unwrap_or("").parse().map_err(|_| err(line, "bad time signature denominator"))?;
            if num == 0 || den == 0 {
                return Err(err(line, "time signature parts must be positive"));
            }
            song.time_sig = TimeSig { num, den };
        }
        "grid" => {
            // "1/16 note (4 units per beat)" or "1/16" or "4"
            let units = if let Some(open) = v.find('(') {
                v[open + 1..].split_whitespace().next().and_then(|s| s.parse::<u32>().ok())
            } else if let Some((_, d)) = v.split_once('/') {
                d.split_whitespace().next().and_then(|s| s.parse::<u32>().ok()).map(|d| (d / 4).max(1))
            } else {
                v.parse::<u32>().ok()
            };
            song.grid = units.filter(|u| *u > 0).ok_or_else(|| err(line, format!("bad grid '{v}'")))?;
        }
        "key" => song.key = if v.is_empty() { None } else { Some(v.to_string()) },
        "swing" => {
            let n = v.trim_end_matches('%').trim();
            song.swing = n.parse().map_err(|_| err(line, format!("bad swing '{v}'")))?;
        }
        "preset" => song.preset = v.to_string(),
        // derived on write; ignore
        "length_bars" | "tracks" | "tempo_changes" => {}
        _ => song.extra_header.push((key.to_string(), v.to_string())),
    }
    Ok(())
}

/// Parse a `## BLOCK ...` line. Returns the block kind and remaining tokens.
fn block_tokens(line: &str) -> Option<(String, Vec<String>)> {
    let rest = line.trim_start().strip_prefix("##")?;
    let toks = tokenize(rest);
    let (kind, rest) = toks.split_first()?;
    Some((kind.to_ascii_uppercase(), rest.to_vec()))
}

pub fn parse_score(text: &str) -> Result<Song, ParseError> {
    let mut song = Song::default();
    let mut cur: Option<Track> = None;
    let mut tracks: Vec<Track> = Vec::new();
    let mut seen_block = false;
    // full-line comments waiting for the note, point, block or header line they precede
    let mut pending: Vec<String> = Vec::new();
    // the key's spelling, once the header has named one
    let mut key_spelling: Option<crate::notes::KeySpelling> = None;
    // pending comments up to the last blank line (see the first block)
    let mut header_split = 0usize;
    // inside an `## AUTOMATION` block: index into song.automation
    let mut in_auto: Option<usize> = None;
    // inside an unknown `##` block: its text is collected into song.extra_blocks
    let mut in_extra = false;
    // the TIME lines, laid out once the header is read
    let mut time_changes = Some(scan_time_changes(text)?);

    for (idx, raw) in text.lines().enumerate() {
        let line = idx + 1;
        let s = raw.trim_end();
        if s.trim().is_empty() {
            // before the first block, comments a blank line separates from
            // it end the header; those right above it belong to it
            header_split = pending.len();
            continue;
        }
        if s.trim_start().starts_with("##") {
            if let Some(changes) = time_changes.take() {
                // a TIME line on bar 1 is the header's signature
                for c in changes {
                    if c.bar == 1 {
                        song.time_sig = c.sig;
                    } else {
                        song.time_changes.push(c);
                    }
                }
            }
            if !seen_block {
                key_spelling = song.key.as_deref().and_then(crate::notes::KeySpelling::parse);
                let rest = pending.split_off(header_split.min(pending.len()));
                if !pending.is_empty() {
                    song.comments.push((CommentAnchor::HeaderEnd, Comments { before: std::mem::take(&mut pending), trailing: None }));
                }
                pending = rest;
            }
            seen_block = true;
            in_auto = None;
            in_extra = false;
            let Some((kind, toks)) = block_tokens(s) else { continue };
            let trailing = split_comment(s.trim_start().trim_start_matches('#')).1.map(str::to_string);
            let comments = Comments { before: std::mem::take(&mut pending), trailing };
            match kind.as_str() {
                "AUTOMATION" => {
                    if let Some(t) = cur.take() {
                        tracks.push(t);
                    }
                    let mut a = parse_automation_header(&toks, line)?;
                    a.comments = comments;
                    if song.automation.iter().any(|x| x.track == a.track && x.param == a.param) {
                        return Err(err(line, format!("second AUTOMATION block for track={} param={}", a.track, a.param)));
                    }
                    song.automation.push(a);
                    in_auto = Some(song.automation.len() - 1);
                }
                "TRACK" => {
                    if let Some(t) = cur.take() {
                        tracks.push(t);
                    }
                    let mut t = parse_track_header(&toks, tracks.len(), line)?;
                    t.comments = comments;
                    cur = Some(t);
                }
                "INSTRUMENT" => {
                    let inst = parse_instrument(&toks, &song, line)?;
                    if !comments.is_empty() {
                        song.comments.push((CommentAnchor::Instrument(inst.id), comments));
                    }
                    song.instruments.push(inst);
                }
                "PLAY" => {
                    // ## PLAY Intro Verse Chorus+2 x2 "Verse 1"
                    // tokens of our own: a quoted name is never split at a `-2`
                    let body = s.trim_start().trim_start_matches('#').trim_start();
                    let body = body.get(4..).unwrap_or("");
                    song.play.extend(parse_play(&play_tokens(body), line)?);
                    if !comments.is_empty() {
                        if let Some((_, c)) = song.comments.iter_mut().find(|(a, _)| *a == CommentAnchor::Play) {
                            c.before.extend(comments.before);
                            if c.trailing.is_none() {
                                c.trailing = comments.trailing;
                            }
                        } else {
                            song.comments.push((CommentAnchor::Play, comments));
                        }
                    }
                }
                "TIME" => {
                    // read by scan_time_changes; its comments go with it
                    let bar = toks.first().and_then(|b| b.parse::<u32>().ok()).unwrap_or(0);
                    if let Some(c) = song.time_changes.iter_mut().find(|c| c.bar == bar) {
                        c.comments = comments;
                    } else if !comments.is_empty() {
                        song.comments.push((CommentAnchor::HeaderEnd, comments));
                    }
                }
                "SECTION" => {
                    let mut sec = parse_section(&toks, line)?;
                    sec.comments = comments;
                    song.sections.push(sec);
                }
                "TEMPO" => {
                    // ## TEMPO 017:01.00 170 bpm
                    let pos = toks.first().ok_or_else(|| err(line, "TEMPO needs a position"))?;
                    let tick = parse_pos(&song, pos, line)?;
                    let bpm: f64 = toks.get(1).and_then(|b| b.parse().ok()).ok_or_else(|| err(line, "TEMPO needs a bpm value"))?;
                    if bpm <= 0.0 {
                        return Err(err(line, "tempo must be positive"));
                    }
                    let attrs: Attrs = toks[2..].iter().filter_map(|t| split_kv(t)).map(|(k, v)| (k.to_string(), v.to_string())).collect();
                    song.tempo_attrs.retain(|(t, _)| *t != tick);
                    if !attrs.is_empty() {
                        song.tempo_attrs.push((tick, attrs));
                        song.tempo_attrs.sort_by_key(|(t, _)| *t);
                    }
                    song.tempos.retain(|t| t.tick != tick);
                    song.tempos.push(TempoChange { tick, bpm });
                    if !comments.is_empty() {
                        song.comments.retain(|(a, _)| *a != CommentAnchor::Tempo(tick));
                        song.comments.push((CommentAnchor::Tempo(tick), comments));
                    }
                }
                _ => {
                    // Unknown block (from a newer build): keep it and its
                    // body lines verbatim so a round trip does not lose it.
                    if let Some(t) = cur.take() {
                        tracks.push(t);
                    }
                    // comments before it stay before it, as its first lines
                    let mut block = String::new();
                    for c in comments.before {
                        block.push_str(&c);
                        block.push('\n');
                    }
                    block.push_str(s.trim_start());
                    song.extra_blocks.push(block);
                    in_extra = true;
                }
            }
            continue;
        }
        if in_extra {
            let block = song.extra_blocks.last_mut().expect("in_extra implies a block");
            block.push('\n');
            block.push_str(s);
            continue;
        }
        if s.trim_start().starts_with('#') {
            if !writer_comment(s) {
                pending.push(s.trim().to_string());
            }
            continue;
        }
        if !seen_block {
            if let Some((k, v)) = s.split_once(':') {
                let k = k.trim();
                if !k.is_empty() && !k.contains(' ') && !k.chars().next().unwrap().is_ascii_digit() {
                    parse_header_line(&mut song, k, v, line)?;
                    header_split = 0;
                    if !pending.is_empty() {
                        song.comments.push((CommentAnchor::Header(k.to_string()), Comments { before: std::mem::take(&mut pending), trailing: None }));
                    }
                    continue;
                }
            }
        }
        // Note line
        let toks = tokenize(s);
        if toks.is_empty() {
            continue;
        }
        let trailing = split_comment(s).1.map(str::to_string);
        let comments = Comments { before: std::mem::take(&mut pending), trailing };
        if let Some(ai) = in_auto {
            // automation point: bar:beat value
            let (lo, hi) = Automation::range(&song.automation[ai].param);
            if toks.len() != 2 {
                return Err(err(line, format!("automation point needs: bar:beat value ({lo}..{hi})")));
            }
            let tick = parse_pos(&song, &toks[0], line)?;
            let v: f32 = toks[1].parse().map_err(|_| err(line, format!("bad automation value '{}'", toks[1])))?;
            if !(lo..=hi).contains(&v) {
                return Err(err(line, format!("automation value {v} is outside {lo}..{hi}")));
            }
            let a = &mut song.automation[ai];
            a.points.retain(|p| p.0 != tick);
            a.points.push((tick, v));
            if !comments.is_empty() {
                a.point_comments.retain(|p| p.0 != tick);
                a.point_comments.push((tick, comments));
            }
            continue;
        }
        let track = cur.as_mut().ok_or_else(|| err(line, "note before any ## TRACK header"))?;
        if toks.len() < 4 {
            if toks.len() >= 2 && toks[1].eq_ignore_ascii_case("r") {
                return Err(err(line, "'r' is not a note: rests are not written, leave the time empty"));
            }
            return Err(err(line, "note line needs: bar:beat note dur vNN"));
        }
        let start = parse_pos(&song, &toks[0], line)?;
        let pitch = parse_note_token(&toks[1], track.is_percussion()).ok_or_else(|| {
            if toks[1].eq_ignore_ascii_case("r") {
                err(line, "'r' is not a note: rests are not written, leave the time empty")
            } else {
                err(line, format!("bad note name '{}'", toks[1]))
            }
        })?;
        let spelling = if track.is_percussion() {
            None
        } else if song.has_section_keys() {
            crate::notes::written_spelling(&toks[1], pitch, crate::notes::key_at(&song, start).as_ref())
        } else {
            crate::notes::written_spelling(&toks[1], pitch, key_spelling.as_ref())
        };
        let dur = parse_beats(&toks[2], line, "duration")?.max(1);
        let vel_s = toks[3].strip_prefix('v').ok_or_else(|| err(line, format!("bad velocity '{}', want vNN", toks[3])))?;
        let vel: u32 = vel_s.parse().map_err(|_| err(line, format!("bad velocity '{}'", toks[3])))?;
        let vel = vel.clamp(1, 127) as u8;
        let mut effects = Vec::new();
        for t in &toks[4..] {
            let (k, v) = split_kv(t).ok_or_else(|| err(line, format!("bad effect '{t}', want key=value")))?;
            effects.push((k.to_string(), v.to_string()));
        }
        let written = (spelling.is_some() || !comments.is_empty()).then(|| Box::new(Written { spelling, comments }));
        track.notes.push(Note { start, dur, pitch, vel, effects, written });
    }
    if let Some(t) = cur.take() {
        tracks.push(t);
    }
    if !pending.is_empty() {
        if !seen_block {
            song.comments.push((CommentAnchor::HeaderEnd, Comments { before: std::mem::take(&mut pending), trailing: None }));
        } else {
            song.comments.push((CommentAnchor::End, Comments { before: std::mem::take(&mut pending), trailing: None }));
        }
    }
    song.tracks = tracks;
    for a in &mut song.automation {
        a.points.sort_by_key(|p| p.0);
    }
    song.automation.sort_by(|a, b| (a.track, &a.param).cmp(&(b.track, &b.param)));
    if song.tempos.is_empty() {
        song.tempos.push(TempoChange { tick: 0, bpm: 120.0 });
    }
    song.sort_all();
    resolve_play_names(&mut song);
    Ok(song)
}

fn parse_track_header(toks: &[String], index: usize, line: usize) -> Result<Track, ParseError> {
    // [n] ["name"] k=v...   name is the first token that is not a number and not k=v
    let mut name: Option<String> = None;
    let mut attrs: Attrs = Vec::new();
    for (i, t) in toks.iter().enumerate() {
        if let Some((k, v)) = split_kv(t) {
            attrs.push((k.to_string(), v.to_string()));
        } else if i == 0 && t.parse::<u32>().is_ok() {
            continue; // legacy index
        } else if name.is_none() {
            name = Some(t.clone());
        } else if t.eq_ignore_ascii_case("percussion") {
            continue;
        } else {
            return Err(err(line, format!("unexpected token '{t}' in TRACK header")));
        }
    }
    let num = |key: &str| -> Result<Option<u32>, ParseError> {
        match attr(&attrs, key) {
            Some(v) => v.parse::<u32>().map(Some).map_err(|_| err(line, format!("bad {key}='{v}'"))),
            None => Ok(None),
        }
    };
    let channel = num("channel")?.unwrap_or_else(|| {
        // default: spread tracks over channels, skipping the GM drum channel
        let c = index as u32 % 15;
        if c >= 9 { c + 1 } else { c }
    });
    if channel > 15 {
        return Err(err(line, "channel must be 0..15"));
    }
    let program = match attr(&attrs, "program") {
        Some(v) => parse_program(v).ok_or_else(|| err(line, format!("bad program='{v}', want 0..127 or a GM name like Oboe")))? as u32,
        None => 0,
    };
    let instrument = num("instrument")?;
    attrs.retain(|(k, _)| !matches!(k.as_str(), "channel" | "program" | "instrument" | "notes"));
    Ok(Track {
        name: name.unwrap_or_else(|| format!("Track {index}")),
        instrument,
        channel: channel as u8,
        program: program as u8,
        notes: Vec::new(),
        attrs,
        comments: Comments::default(),
    })
}

fn parse_instrument(toks: &[String], song: &Song, line: usize) -> Result<Instrument, ParseError> {
    let mut id: Option<u32> = None;
    let mut name: Option<String> = None;
    let mut params: Attrs = Vec::new();
    for t in toks {
        if let Some((k, v)) = split_kv(t) {
            params.push((k.to_string(), v.to_string()));
        } else if id.is_none() && name.is_none() && t.parse::<u32>().is_ok() {
            id = Some(t.parse().unwrap());
        } else if name.is_none() {
            name = Some(t.clone());
        } else {
            return Err(err(line, format!("unexpected token '{t}' in INSTRUMENT")));
        }
    }
    // a GM program by name is kept as its number
    if let Some(slot) = params.iter_mut().find(|(k, _)| k == "program") {
        if slot.1.trim().parse::<u32>().is_err() {
            let n = parse_program(&slot.1).ok_or_else(|| err(line, format!("bad program='{}', want 0..127 or a GM name like Oboe", slot.1)))?;
            slot.1 = n.to_string();
        }
    }
    let id = id.unwrap_or_else(|| song.next_instrument_id());
    if song.instrument(id).is_some() {
        return Err(err(line, format!("duplicate instrument id {id}")));
    }
    if attr(&params, "chip").is_none() && attr(&params, "sf2").is_none() && attr(&params, "sample").is_none() && attr(&params, "kit") != Some("sample") && attr(&params, "midi") != Some("out") {
        return Err(err(line, "instrument needs chip=..., sf2=..., sample=\"file.wav\", kit=sample or midi=out"));
    }
    Ok(Instrument { id, name: name.unwrap_or_else(|| format!("inst{id}")), params })
}

fn parse_automation_header(toks: &[String], line: usize) -> Result<Automation, ParseError> {
    let mut track = None;
    let mut param = None;
    let mut attrs: Attrs = Vec::new();
    for t in toks {
        match split_kv(t) {
            Some(("track", v)) => track = Some(v.parse::<usize>().map_err(|_| err(line, format!("bad track='{v}'")))?),
            Some(("param", v)) => param = Some(v.to_string()),
            // a newer build's attribute: kept, and the checker says it is ignored
            Some((k, v)) => attrs.push((k.to_string(), v.to_string())),
            _ => return Err(err(line, format!("unexpected token '{t}' in AUTOMATION (want track=N param=volume)"))),
        }
    }
    let track = track.ok_or_else(|| err(line, "AUTOMATION needs track=N"))?;
    let param = param.ok_or_else(|| err(line, "AUTOMATION needs param=volume"))?;
    Ok(Automation { track, param, points: Vec::new(), attrs, comments: Comments::default(), point_comments: Vec::new() })
}

/// A `+n` / `-n` transpose token.
fn play_transpose(t: &str) -> Option<i8> {
    let digits = t.strip_prefix('+').or_else(|| t.strip_prefix('-'))?;
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.parse::<i8>().ok()
}

/// An `xN` token: how many times the entry before it plays.
fn play_times(t: &str) -> Option<&str> {
    let n = t.strip_prefix('x').or_else(|| t.strip_prefix('X'))?;
    (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then_some(n)
}

/// A PLAY line body as tokens, each with whether it was quoted; a `#`
/// after a space starts a comment.
fn play_tokens(line: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut in_quote, mut prev_space) = (false, true);
    for c in line.chars() {
        if in_quote {
            if c == '"' {
                in_quote = false;
                out.push((std::mem::take(&mut cur), true));
            } else {
                cur.push(c);
            }
            prev_space = false;
            continue;
        }
        if c == '"' {
            if !cur.is_empty() {
                out.push((std::mem::take(&mut cur), false));
            }
            in_quote = true;
        } else if c == '#' && prev_space {
            break;
        } else if c.is_whitespace() {
            if !cur.is_empty() {
                out.push((std::mem::take(&mut cur), false));
            }
            prev_space = true;
            continue;
        } else {
            cur.push(c);
        }
        prev_space = false;
    }
    if !cur.is_empty() {
        out.push((cur, false));
    }
    out
}

/// The entries of one `## PLAY` line: names, a `+n` / `-n` glued to a name
/// or on its own after it, `xN` after it. A name glued to a transpose
/// (`Chorus+2`) is split here; [`resolve_play_names`] joins it back when a
/// section is called exactly that.
fn parse_play(toks: &[(String, bool)], line: usize) -> Result<Vec<PlayEntry>, ParseError> {
    let mut out: Vec<PlayEntry> = Vec::new();
    for (t, quoted) in toks {
        if *quoted {
            out.push(PlayEntry::new(t.clone()));
        } else if let Some(n) = play_times(t) {
            let e = out.last_mut().ok_or_else(|| err(line, format!("'{t}' in PLAY needs a section name before it")))?;
            let n: u32 = n.parse().ok().filter(|n| (1..=PlayEntry::MAX_TIMES).contains(n)).ok_or_else(|| err(line, format!("bad '{t}' in PLAY, want x1..x{}", PlayEntry::MAX_TIMES)))?;
            e.times = n;
        } else if let Some(tr) = play_transpose(t) {
            let e = out.last_mut().ok_or_else(|| err(line, format!("'{t}' in PLAY needs a section name before it")))?;
            e.transpose = transpose_in_range(tr as i32, t, line)?;
        } else {
            // a glued transpose: the last + or - followed only by digits
            let split = t.rfind(['+', '-']).filter(|&i| i > 0 && play_transpose(&t[i..]).is_some());
            match split {
                Some(i) => {
                    let tr = transpose_in_range(play_transpose(&t[i..]).unwrap_or(0) as i32, t, line)?;
                    out.push(PlayEntry { name: t[..i].to_string(), transpose: tr, times: 1 });
                }
                None => out.push(PlayEntry::new(t.clone())),
            }
        }
    }
    Ok(out)
}

fn transpose_in_range(v: i32, t: &str, line: usize) -> Result<i8, ParseError> {
    if (-48..=48).contains(&v) {
        Ok(v as i8)
    } else {
        Err(err(line, format!("bad transpose in PLAY '{t}', want -48..+48 semitones")))
    }
}

/// The entries of a `## PLAY` line's body (`Intro Verse Chorus+2 x2`), names
/// glued to a transpose joined back when `song` has a section called that.
pub fn parse_play_text(text: &str, song: &Song) -> Result<Vec<PlayEntry>, String> {
    let mut s = Song { sections: song.sections.clone(), ..Default::default() };
    s.play = parse_play(&play_tokens(text), 1).map_err(|e| e.msg)?;
    resolve_play_names(&mut s);
    Ok(s.play)
}

/// A PLAY entry split as `Verse-2` (Verse, down 2) whose name matches no
/// section while a section is called `Verse-2`: that section, untransposed.
fn resolve_play_names(song: &mut Song) {
    for e in &mut song.play {
        if e.transpose == 0 || song.sections.iter().any(|s| s.name == e.name) {
            continue;
        }
        let whole = format!("{}{:+}", e.name, e.transpose);
        if song.sections.iter().any(|s| s.name == whole) {
            e.name = whole;
            e.transpose = 0;
        }
    }
}

fn parse_section(toks: &[String], line: usize) -> Result<Section, ParseError> {
    let mut name: Option<String> = None;
    let mut bars: Option<(u32, u32)> = None;
    let mut repeat = 1;
    let mut instruments = Vec::new();
    let mut transpose: i8 = 0;
    let mut key: Option<String> = None;
    let mut attrs: Attrs = Vec::new();
    for t in toks {
        if let Some((k, v)) = split_kv(t) {
            match k {
                "bars" => {
                    let (a, b) = v.split_once('-').unwrap_or((v, v));
                    let a: u32 = a.parse().map_err(|_| err(line, format!("bad bars='{v}'")))?;
                    let b: u32 = b.parse().map_err(|_| err(line, format!("bad bars='{v}'")))?;
                    if a == 0 || b < a {
                        return Err(err(line, format!("bad bar range '{v}'")));
                    }
                    bars = Some((a, b));
                }
                "key" => key = (!v.trim().is_empty()).then(|| v.trim().to_string()),
                "repeat" => repeat = v.parse().map_err(|_| err(line, format!("bad repeat='{v}'")))?,
                "transpose" => {
                    transpose = v.parse::<i8>().ok().filter(|n| (-48..=48).contains(n)).ok_or_else(|| err(line, format!("bad transpose='{v}', want semitones -48..48 like +2")))?;
                }
                "inst" => {
                    for pair in v.split(',').filter(|p| !p.is_empty()) {
                        let bad = || err(line, format!("bad inst='{v}', want track:instrument pairs like 0:2,1:3"));
                        let (t, i) = pair.split_once(':').ok_or_else(bad)?;
                        instruments.push((t.trim().parse::<u32>().map_err(|_| bad())?, i.trim().parse::<u32>().map_err(|_| bad())?));
                    }
                }
                // a newer build's attribute: kept for the round trip
                _ => attrs.push((k.to_string(), v.to_string())),
            }
        } else if name.is_none() {
            name = Some(t.clone());
        } else {
            return Err(err(line, format!("unexpected token '{t}' in SECTION")));
        }
    }
    let (start_bar, end_bar) = bars.ok_or_else(|| err(line, "SECTION needs bars=a-b"))?;
    Ok(Section { name: name.unwrap_or_else(|| "section".into()), start_bar, end_bar, repeat: repeat.max(1), instruments, transpose, key, attrs, comments: Comments::default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_out_instrument_parses_and_round_trips() {
        let text = "# SCORE v2\ntitle: m\ntempo: 120 bpm\ntime_signature: 4/4\npreset: gm\n\n## INSTRUMENT 0 \"midi out\" midi=out channel=0 program=80\n\n## TRACK 0 \"Lead\" channel=0 program=80 instrument=0\n001:01.00 C4 1.0 v100\n";
        let song = crate::parse_score(text).expect("midi=out is a valid instrument kind");
        assert_eq!(song.instruments[0].get("midi"), Some("out"));
        let again = crate::parse_score(&crate::write_score(&song)).unwrap();
        assert_eq!(again.instruments[0].get("midi"), Some("out"));
    }

    const V1: &str = r#"# SCORE v1
source: game12.hmp
tempo: 150.0 bpm
time_signature: 4/4
grid: 1/16 note (4 units per beat)
length_bars: 2
tracks: 2

# Columns:  bar:beat  note  dur(beats)  velocity

## TRACK 0  "Lead 2 (sawtooth)"  channel=1  program=81  notes=2
001:01.00  A4     0.50  v100
001:01.50  C5     0.50  v98

## TRACK 9  "Percussion"  channel=9  program=0  notes=2
001:01.00  C2     0.25  v110
001:02.00  D2     0.25  v90
"#;

    #[test]
    fn parses_v1() {
        let s = parse_score(V1).unwrap();
        assert_eq!(s.initial_bpm(), 150.0);
        assert_eq!(s.tracks.len(), 2);
        assert_eq!(s.tracks[0].name, "Lead 2 (sawtooth)");
        assert_eq!(s.tracks[0].program, 81);
        assert_eq!(s.tracks[0].notes[1].pitch, 72);
        assert_eq!(s.tracks[0].notes[1].start, PPQ as Tick / 2);
        assert!(s.tracks[1].is_percussion());
        assert_eq!(s.tracks[1].notes[0].pitch, 36);
    }

    const V2: &str = r#"# SCORE v2
title: Cave
tempo: 150 bpm
key: A minor
preset: nes
swing: 10%

## INSTRUMENT 0 "lead" chip=nes voice=pulse duty=50
## INSTRUMENT 3 "drums" sf2=gm bank=128 program=0
## SECTION intro bars=1-4
## SECTION A bars=5-12 repeat=2
## TEMPO 005:01.00 170 bpm

## TRACK "Lead" instrument=0 channel=0 program=80
005:01.00  E5   0.25  v100
005:01.25  G5   0.25  v96   arp=0,3,7   # comment
005:01.333 A5   0.667 v100  slide=+2 duty=25

## TRACK "Drums" instrument=3 channel=9
005:01.00  Kick    0.25  v110
005:01.50  HiHatC  0.25  v70
"#;

    #[test]
    fn parses_v2() {
        let s = parse_score(V2).unwrap();
        assert_eq!(s.key.as_deref(), Some("A minor"));
        assert_eq!(s.preset, "nes");
        assert_eq!(s.swing, 10.0);
        assert_eq!(s.instruments.len(), 2);
        assert_eq!(s.instruments[0].chip(), Some("nes"));
        assert_eq!(s.sections.len(), 2);
        assert_eq!(s.sections[1].repeat, 2);
        assert_eq!(s.tempos.len(), 2);
        assert_eq!(s.bpm_at(s.tick_at(5, 1.0)), 170.0);
        let lead = &s.tracks[0];
        assert_eq!(lead.instrument, Some(0));
        assert_eq!(lead.notes[1].effects, vec![("arp".to_string(), "0,3,7".to_string())]);
        assert_eq!(lead.notes[2].start, s.tick_at(5, 1.0) + 320);
        assert_eq!(lead.notes[2].dur, 640);
        assert_eq!(lead.notes[2].effects.len(), 2);
        assert_eq!(s.tracks[1].notes[0].pitch, 36);
        assert_eq!(s.tracks[1].notes[1].pitch, 42);
    }

    #[test]
    fn parses_automation_between_tracks() {
        let text = "## TRACK \"a\" channel=0\n001:01.00 C4 1 v100\n## AUTOMATION track=0 param=volume\n001:01.00  100\n005:01.00  60  # dip\n003:01.00 80\n## TRACK \"b\" channel=1\n001:01.00 D4 1 v100\n";
        let s = parse_score(text).unwrap();
        assert_eq!(s.tracks.len(), 2);
        assert_eq!(s.tracks[0].notes.len(), 1);
        assert_eq!(s.tracks[1].notes.len(), 1);
        let pts = s.automation_points(0, "volume");
        assert_eq!(pts, &[(0, 100.0), (s.tick_of_bar(3), 80.0), (s.tick_of_bar(5), 60.0)]);
        let e = parse_score("## AUTOMATION track=0 param=volume\n001:01.00 120\n").unwrap_err();
        assert!(e.msg.contains("outside 0..100"), "{}", e.msg);
        let e = parse_score("## AUTOMATION param=volume\n").unwrap_err();
        assert!(e.msg.contains("track=N"));
    }

    #[test]
    fn unknown_blocks_and_attributes_are_kept() {
        let text = "## INSTRUMENT 0 \"a\" chip=nes future=1\n## SECTION A bars=1-2 colour=red\n## TRACK \"a\" channel=0 instrument=0 shine=3\n001:01.00 C4 1 v100\n## LYRICS lang=en\n# a comment inside\n001:01.00  hello world\n001:02.00  again\n## TRACK \"b\" channel=1\n001:01.00 D4 1 v100\n";
        let s = parse_score(text).unwrap();
        assert_eq!(s.tracks.len(), 2);
        assert_eq!(s.tracks[0].notes.len(), 1, "the block ends the track before it");
        assert_eq!(s.tracks[1].notes.len(), 1, "a known block ends the unknown one");
        assert_eq!(s.extra_blocks, vec!["## LYRICS lang=en\n# a comment inside\n001:01.00  hello world\n001:02.00  again".to_string()]);
        assert_eq!(s.sections[0].attrs, vec![("colour".to_string(), "red".to_string())]);
        assert_eq!(s.tracks[0].attrs, vec![("shine".to_string(), "3".to_string())]);
        assert_eq!(s.instruments[0].get("future"), Some("1"));
        // known attributes still validate
        assert!(parse_score("## SECTION A bars=1-2 repeat=x\n").is_err());
    }

    #[test]
    fn sample_instruments_parse() {
        let text = "## INSTRUMENT 7 \"kick\" sample=\"my kick.wav\" root=C4 loop=0 gain=100\n## INSTRUMENT 8 \"mykit\" kit=sample Kick=\"kick.wav\" Snare=snare.wav n42=hat.wav\n## INSTRUMENT 9 \"dmc\" chip=nes voice=dpcm sample=a.wav rate=15\n";
        let s = parse_score(text).unwrap();
        let (k, kit, dmc) = (s.instrument(7).unwrap(), s.instrument(8).unwrap(), s.instrument(9).unwrap());
        assert_eq!(k.chip(), Some("sampler"));
        assert_eq!(k.sample_refs(), vec![(None, "my kick.wav")]);
        assert_eq!(kit.chip(), Some("sampler"));
        assert_eq!(kit.sample_refs(), vec![(Some(36), "kick.wav"), (Some(38), "snare.wav"), (Some(42), "hat.wav")]);
        assert_eq!(dmc.chip(), Some("nes"));
        let out = crate::write_score(&s);
        assert!(out.contains("sample=\"my kick.wav\""), "{out}");
        assert_eq!(parse_score(&out).unwrap().instruments, s.instruments);
        assert!(parse_score("## INSTRUMENT 1 \"x\" root=C4\n").is_err());
    }

    #[test]
    fn sample_paths_resolve_against_the_score() {
        use std::path::Path;
        assert_eq!(resolve_sample_path(Some(Path::new("/songs")), "a.samples/k.wav"), Path::new("/songs/a.samples/k.wav"));
        assert_eq!(resolve_sample_path(Some(Path::new("/songs")), "/abs/k.wav"), Path::new("/abs/k.wav"));
        assert_eq!(resolve_sample_path(None, "k.wav"), Path::new("k.wav"));
    }

    #[test]
    fn errors_have_lines() {
        let e = parse_score("## TRACK \"x\" channel=0\n001:01.00 H4 1.00 v100\n").unwrap_err();
        assert_eq!(e.line, 2);
        assert!(e.msg.contains("bad note name"));
        let e = parse_score("001:01.00 C4 1.00 v100\n").unwrap_err();
        assert!(e.msg.contains("before any"));
    }

    #[test]
    fn time_lines_place_positions_wherever_they_are_written() {
        // TIME after the track: the notes still count bar 2 in 3/4
        let text = "time_signature: 4/4\n## TRACK 0 \"a\"\n003:01.00 C4 1 v100\n## TIME 2 3/4  # waltz\n";
        let s = crate::parse_score(text).unwrap();
        assert_eq!(s.tracks[0].notes[0].start, 7 * PPQ as Tick);
        assert_eq!(s.time_changes[0].comments.trailing.as_deref(), Some("# waltz"));
        let again = crate::parse_score(&crate::write_score(&s)).unwrap();
        assert_eq!(again, s);
    }

    #[test]
    fn time_line_errors_name_the_bar_and_signature() {
        let e = crate::parse_score("time_signature: 4/4\n## TIME 2 3/4\n## TRACK 0 \"a\"\n002:04.00 C4 1 v100\n").unwrap_err();
        assert_eq!(e.line, 4);
        assert!(e.msg.contains("past the end of bar 2") && e.msg.contains("3/4") && e.msg.contains("before 04.00"), "{}", e.msg);
        assert!(crate::parse_score("time_signature: 4/4\n## TIME 2 3/4\n## TRACK 0 \"a\"\n002:03.99 C4 1 v100\n").is_ok());
        assert!(crate::parse_score("## TIME 2 3/5\n").unwrap_err().msg.contains("bad time signature"));
        assert!(crate::parse_score("## TIME 0 3/4\n").is_err());
        assert!(crate::parse_score("## TIME 2 3/4\n## TIME 2 6/8\n").unwrap_err().msg.contains("second TIME"));
        assert!(crate::parse_score("## TIME 2\n").is_err());
        // without TIME lines a beat past the bar runs on, as before
        let s = crate::parse_score("time_signature: 4/4\n## TRACK 0 \"a\"\n001:05.00 C4 1 v100\n").unwrap();
        assert_eq!(s.tracks[0].notes[0].start, 4 * PPQ as Tick);
        // a newer build's attribute on a TIME line is kept
        let s = crate::parse_score("## TIME 3 7/8 feel=2+2+3\n").unwrap();
        assert!(crate::write_score(&s).contains("## TIME 3  7/8  feel=2+2+3"));
    }
}
