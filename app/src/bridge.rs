//! App side of the MCP bridge: every tool request is answered here, on the UI
//! thread, against the live Document and transport. Each edit is one undo step
//! labelled "agent: ...".

use crate::App;
use engine::Command;
use mcp::{NoteSpec, Request};
use score::{Instrument, Note, Section, Song, Tick, Track};
use serde_json::{json, Value};
use std::path::PathBuf;

type R = Result<Value, String>;

fn bar_range(song: &Song, bars: (u32, u32)) -> Result<(Tick, Tick), String> {
    if bars.0 == 0 || bars.1 < bars.0 {
        return Err(format!("bad bar range {}-{} (1-based, inclusive)", bars.0, bars.1));
    }
    Ok((song.tick_of_bar(bars.0), song.tick_of_bar(bars.1 + 1)))
}

fn note_json(song: &Song, n: &Note, perc: bool) -> Value {
    let name = if perc { score::notes::drum_name(n.pitch).map(str::to_string).unwrap_or_else(|| score::notes::note_name(n.pitch)) } else { score::notes::note_name(n.pitch) };
    json!({
        "pos": score::write::fmt_pos(song, n.start),
        "note": name,
        "dur": n.dur as f64 / score::PPQ as f64,
        "vel": n.vel,
        "effects": n.effects,
    })
}

pub fn song_info(app: &App) -> Value {
    let s = app.doc.song();
    json!({
        "title": s.title,
        "key": s.key,
        "tempo": s.initial_bpm(),
        "time_signature": format!("{}/{}", s.time_sig.num, s.time_sig.den),
        "length_bars": s.length_bars(),
        "duration_seconds": s.duration_seconds(),
        "preset": s.preset,
        "swing": s.swing,
        "path": app.doc.path.as_ref().map(|p| p.display().to_string()),
        "dirty": app.doc.dirty,
        "tracks": s.tracks.iter().enumerate().map(|(i, t)| json!({
            "index": i, "name": t.name, "instrument": t.instrument, "channel": t.channel,
            "program": t.program, "percussion": t.is_percussion(), "notes": t.notes.len(),
            "range": t.pitch_range().map(|(lo, hi)| [score::notes::note_name(lo), score::notes::note_name(hi)]),
            "muted": matches!(score::attr(&t.attrs, "mute"), Some("1")),
        })).collect::<Vec<_>>(),
        "instruments": s.instruments.iter().map(|i| json!({"id": i.id, "name": i.name, "params": i.params})).collect::<Vec<_>>(),
        "sections": s.sections.iter().map(|x| json!({"name": x.name, "bars": [x.start_bar, x.end_bar], "repeat": x.repeat})).collect::<Vec<_>>(),
        "tempo_changes": s.tempos.iter().map(|t| json!({"pos": score::write::fmt_pos(s, t.tick), "bpm": t.bpm})).collect::<Vec<_>>(),
    })
}

/// Parse note lines (optionally with a `## TRACK` header) in the context of
/// this song's tempo/time signature; returns the notes of the first track.
fn parse_notes(song: &Song, track: &Track, text: &str) -> Result<Vec<Note>, String> {
    let has_header = text.lines().any(|l| l.trim_start().starts_with("## TRACK") || l.trim_start().starts_with("##TRACK"));
    let mut full = format!("# SCORE v2\ntempo: {} bpm\ntime_signature: {}/{}\n", song.initial_bpm(), song.time_sig.num, song.time_sig.den);
    if !has_header {
        full.push_str(&format!("## TRACK \"{}\" channel={} program={}\n", track.name.replace('"', "'"), track.channel, track.program));
    }
    full.push_str(text);
    full.push('\n');
    let parsed = score::parse_score(&full).map_err(|e| {
        // report the line number relative to the agent's text
        let offset = if has_header { 3 } else { 4 };
        format!("line {}: {}", e.line.saturating_sub(offset), e.msg)
    })?;
    Ok(parsed.tracks.into_iter().next().map(|t| t.notes).unwrap_or_default())
}

fn specs_to_text(specs: &[NoteSpec]) -> String {
    specs
        .iter()
        .map(|n| {
            let mut line = format!("{}  {}  {}  v{}", n.pos, n.note, n.dur, n.vel.unwrap_or(100));
            for (k, v) in &n.effects {
                line.push_str(&format!("  {k}={v}"));
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

impl App {
    fn track_index(&self, i: usize) -> Result<usize, String> {
        if i < self.doc.song().tracks.len() {
            Ok(i)
        } else {
            Err(format!("no track {i} (song has {})", self.doc.song().tracks.len()))
        }
    }

    pub fn handle_mcp(&mut self, req: Request) -> R {
        match req {
            Request::SongInfo => Ok(song_info(self)),
            Request::SongGet { track, bars } => {
                let mut s = self.doc.song().clone();
                if let Some(t) = track {
                    let i = self.track_index(t)?;
                    let keep = s.tracks.remove(i);
                    s.tracks = vec![keep];
                }
                if let Some(b) = bars {
                    let (lo, hi) = bar_range(&s, b)?;
                    for t in &mut s.tracks {
                        t.notes.retain(|n| n.start >= lo && n.start < hi);
                    }
                }
                Ok(Value::String(score::write_score(&s)))
            }
            Request::SongReplace { text } => {
                let song = score::parse_score(&text).map_err(|e| e.to_string())?;
                self.doc.replace("agent: replace song", song);
                self.selected = self.selected.filter(|s| *s < self.doc.song().tracks.len()).or(Some(0));
                Ok(song_info(self))
            }
            Request::TrackReplace { track, text } => {
                let i = self.track_index(track)?;
                let notes = parse_notes(self.doc.song(), &self.doc.song().tracks[i], &text)?;
                let n = notes.len();
                self.doc.edit(format!("agent: replace track {i}"), |s| s.tracks[i].notes = notes);
                Ok(json!({"track": i, "notes": n}))
            }
            Request::NotesAdd { track, notes } => {
                let i = self.track_index(track)?;
                let parsed = parse_notes(self.doc.song(), &self.doc.song().tracks[i], &specs_to_text(&notes))?;
                let n = parsed.len();
                self.doc.edit(format!("agent: add {n} notes"), |s| s.tracks[i].notes.extend(parsed));
                Ok(json!({"track": i, "added": n, "total": self.doc.song().tracks[i].notes.len()}))
            }
            Request::NotesRemove { track, bars, pitches } => {
                let i = self.track_index(track)?;
                let (lo, hi) = bar_range(self.doc.song(), bars)?;
                let perc = self.doc.song().tracks[i].is_percussion();
                let pitch_set: Option<Vec<u8>> = match pitches {
                    Some(ps) => Some(ps.iter().map(|p| score::notes::parse_note_token(p, perc).ok_or_else(|| format!("bad note '{p}'"))).collect::<Result<Vec<_>, _>>()?),
                    None => None,
                };
                let before = self.doc.song().tracks[i].notes.len();
                self.doc.edit("agent: remove notes", |s| {
                    s.tracks[i].notes.retain(|n| !(n.start >= lo && n.start < hi && pitch_set.as_ref().map(|ps| ps.contains(&n.pitch)).unwrap_or(true)))
                });
                Ok(json!({"removed": before - self.doc.song().tracks[i].notes.len()}))
            }
            Request::TrackAdd { name, instrument, channel, program } => {
                if let Some(id) = instrument {
                    if self.doc.song().instrument(id).is_none() {
                        return Err(format!("no instrument {id}"));
                    }
                }
                let n = self.doc.song().tracks.len();
                let ch = channel.unwrap_or_else(|| (n % 15) as u8 + if n % 15 >= 9 { 1 } else { 0 });
                self.doc.edit(format!("agent: add track {name}"), |s| {
                    let mut t = Track::new(name, ch & 15, program.unwrap_or(80) & 127);
                    t.instrument = instrument;
                    s.tracks.push(t);
                });
                self.selected = Some(n);
                Ok(json!({"track": n}))
            }
            Request::TrackSetInstrument { track, instrument } => {
                let i = self.track_index(track)?;
                if let Some(id) = instrument {
                    if self.doc.song().instrument(id).is_none() {
                        return Err(format!("no instrument {id}"));
                    }
                }
                self.doc.edit("agent: set track sound", |s| s.tracks[i].instrument = instrument);
                Ok(json!({"track": i, "instrument": instrument}))
            }
            Request::InstrumentList => {
                let s = self.doc.song();
                let templates: Value = chips::presets::CHIPS
                    .iter()
                    .map(|c| (c.to_string(), json!(chips::presets::templates(c).iter().map(|(n, p)| json!({"name": n, "params": p})).collect::<Vec<_>>())))
                    .collect::<serde_json::Map<_, _>>()
                    .into();
                Ok(json!({
                    "instruments": s.instruments.iter().map(|i| json!({"id": i.id, "name": i.name, "params": i.params})).collect::<Vec<_>>(),
                    "templates": templates,
                    "param_help": "chip=nes|gameboy|c64|atari voice=pulse|tri|wave|noise duty=12|25|50|75 env=a,d,s,r|lead|pluck|bass|organ|pad|short vib=rate/depth/delay arp=0,4,7 dutyseq=50,25,12 kit=basic; c64: wave=tri|saw|pulse|noise pw=0..1 adsr=a,d,s,r(0-15) filter=1 fmode=lp|bp|hp cutoff=0..1 res=0..1 sync=1 ring=1; atari: dist=pure|poly4|poly5|poly17 clock=64k|15k|1.79m pair=1; sf2=gm bank=0|128 program=0..127",
                }))
            }
            Request::InstrumentAdd { name, params, template } => {
                let params: Vec<(String, String)> = match template {
                    Some((chip, tname)) => chips::presets::templates(&chip)
                        .into_iter()
                        .find(|(n, _)| n.eq_ignore_ascii_case(&tname))
                        .map(|(_, p)| p.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
                        .ok_or_else(|| format!("no template '{tname}' for chip '{chip}'"))?,
                    None => params,
                };
                if score::attr(&params, "chip").is_none() && score::attr(&params, "sf2").is_none() {
                    return Err("instrument needs chip=... or sf2=gm".into());
                }
                let id = self.doc.song().next_instrument_id();
                let inst = Instrument { id, name: name.clone(), params };
                self.doc.edit(format!("agent: add instrument {name}"), |s| s.instruments.push(inst));
                Ok(json!({"id": id}))
            }
            Request::InstrumentSet { id, name, params } => {
                if self.doc.song().instrument(id).is_none() {
                    return Err(format!("no instrument {id}"));
                }
                self.doc.edit("agent: edit instrument", |s| {
                    let i = s.instruments.iter_mut().find(|i| i.id == id).unwrap();
                    if let Some(n) = name {
                        i.name = n;
                    }
                    for (k, v) in params {
                        if v.is_empty() {
                            i.params.retain(|(pk, _)| *pk != k);
                        } else {
                            score::set_attr(&mut i.params, &k, v);
                        }
                    }
                });
                let i = self.doc.song().instrument(id).unwrap();
                Ok(json!({"id": id, "name": i.name, "params": i.params}))
            }
            Request::SectionsSet { sections } => {
                let secs: Vec<Section> = sections.into_iter().map(|(name, a, b, r)| Section { name, start_bar: a.max(1), end_bar: b.max(a), repeat: r.max(1) }).collect();
                self.doc.edit("agent: set sections", |s| s.sections = secs);
                Ok(json!({"sections": self.doc.song().sections.len()}))
            }
            Request::SetTempo { bpm } => {
                if !(20.0..=400.0).contains(&bpm) {
                    return Err("tempo must be 20..400 bpm".into());
                }
                self.doc.edit("agent: set tempo", |s| s.tempos[0].bpm = bpm);
                Ok(json!({"tempo": bpm}))
            }
            Request::SetKey { key } => {
                let parsed = engine::theory::Key::parse(&key).ok_or_else(|| format!("cannot parse key '{key}' (try 'A minor', 'F# major', 'D dorian')"))?;
                self.doc.edit("agent: set key", |s| s.key = Some(key.clone()));
                Ok(json!({"key": key, "name": parsed.name()}))
            }
            Request::TransportPlay { bars } => {
                if let Some(b) = bars {
                    let r = bar_range(self.doc.song(), b)?;
                    self.loop_custom = Some(r);
                    self.looping = true;
                    self.apply_loop();
                    self.handle.send(Command::Seek(r.0));
                }
                self.handle.send(Command::Play);
                Ok(json!({"playing": true}))
            }
            Request::TransportStop => {
                self.stop();
                Ok(json!({"playing": false}))
            }
            Request::TransportLocate { bar } => {
                let t = self.doc.song().tick_of_bar(bar.max(1));
                self.handle.send(Command::Seek(t));
                Ok(json!({"bar": bar}))
            }
            Request::TransportLoop { bars } => {
                match bars {
                    Some(b) => {
                        self.loop_custom = Some(bar_range(self.doc.song(), b)?);
                        self.looping = true;
                    }
                    None => {
                        self.loop_custom = None;
                        self.looping = false;
                    }
                }
                self.apply_loop();
                Ok(json!({"loop": self.looping, "bars": bars}))
            }
            Request::RenderPreview { bars, path } => {
                let mut s = self.doc.song().clone();
                if let Some(b) = bars {
                    let (lo, hi) = bar_range(&s, b)?;
                    for t in &mut s.tracks {
                        t.notes.retain(|n| n.start >= lo && n.start < hi);
                        for n in &mut t.notes {
                            n.start -= lo;
                        }
                    }
                    s.tempos = vec![score::TempoChange { tick: 0, bpm: s.bpm_at(lo) }];
                }
                let out = match path {
                    Some(p) => PathBuf::from(p),
                    None => {
                        let dir = std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir()).join("chipsmith");
                        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                        dir.join("preview.wav")
                    }
                };
                let buf = crate::render::render_song(&s, None).map_err(|e| e.to_string())?;
                crate::render::write_wav(&out, &buf, crate::render::SAMPLE_RATE).map_err(|e| e.to_string())?;
                let (peak, rms) = crate::render::stats(&buf);
                Ok(json!({"path": out.display().to_string(), "seconds": buf.len() as f64 / 2.0 / crate::render::SAMPLE_RATE as f64, "peak": peak, "rms": rms}))
            }
            Request::ExportMidi { path } => {
                let bytes = score::midi::export_midi(self.doc.song()).map_err(|e| e.to_string())?;
                std::fs::write(&path, bytes).map_err(|e| format!("write {path}: {e}"))?;
                Ok(json!({"path": path}))
            }
            Request::FileSave { path } => {
                if let Some(p) = path {
                    self.doc.save_as(&PathBuf::from(&p)).map_err(|e| e.to_string())?;
                } else {
                    self.doc.save().map_err(|e| e.to_string())?;
                }
                self.path_field = self.doc.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                Ok(json!({"path": self.doc.path.as_ref().map(|p| p.display().to_string())}))
            }
            Request::FileOpen { path } => {
                let p = PathBuf::from(&path);
                let song = score::load_path(&p).map_err(|e| e.to_string())?;
                self.load_song(song, Some(p), format!("Agent opened {path}"));
                Ok(song_info(self))
            }
            Request::UiSelection => {
                let s = self.doc.song();
                let pos = self.handle.status.position();
                let (bar, beat) = s.bar_beat(pos);
                let selected_notes: Vec<Value> = match self.selected {
                    Some(ti) => {
                        let t = &s.tracks[ti];
                        let mut idx: Vec<usize> = self.roll.selection.iter().copied().collect();
                        idx.sort();
                        idx.iter().filter_map(|i| t.notes.get(*i)).map(|n| note_json(s, n, t.is_percussion())).collect()
                    }
                    None => vec![],
                };
                Ok(json!({
                    "track": self.selected,
                    "track_name": self.selected.map(|i| s.tracks[i].name.clone()),
                    "selected_notes": selected_notes,
                    "position": format!("{bar:03}:{beat:05.2}"),
                    "bar": bar,
                    "playing": self.handle.status.is_playing(),
                    "recording": self.recording,
                    "view": if self.view == crate::View::Grid { "grid" } else { "roll" },
                    "loop": self.looping,
                    "grid_cursor": {"row": self.grid.row, "track": self.grid.col},
                }))
            }
            Request::Undo => Ok(json!({"undone": self.doc.undo()})),
            Request::Redo => Ok(json!({"redone": self.doc.redo()})),
        }
    }

    /// Answer pending tool calls. Called once per frame on the UI thread.
    pub fn poll_mcp(&mut self) {
        let Some(rx) = self.mcp_rx.as_ref() else { return };
        let mut calls = Vec::new();
        while let Ok(c) = rx.try_recv() {
            calls.push(c);
        }
        for c in calls {
            let label = format!("{:?}", c.req).chars().take(40).collect::<String>();
            let res = self.handle_mcp(c.req);
            if let Err(e) = &res {
                self.status_line = format!("agent: {label}... failed: {e}");
            } else if label.starts_with("Song") || label.starts_with("Track") || label.starts_with("Notes") || label.starts_with("Instrument") {
                self.status_line = format!("agent: {label}");
            }
            let _ = c.reply.send(res);
        }
    }
}
