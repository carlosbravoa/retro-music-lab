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
    let name = score::notes::note_text(n, perc, score::notes::key_at(song, n.start).as_ref());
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
    let mut v = json!({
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
            "range": t.pitch_range().map(|(lo, hi)| [score::notes::spell(lo, s.key.as_deref()), score::notes::spell(hi, s.key.as_deref())]),
            "muted": matches!(score::attr(&t.attrs, "mute"), Some("1")),
            "vol": (t.gain() * 100.0).round(), "pan": (t.pan() * 100.0).round(),
            "reverb": (t.reverb() * 100.0).round(), "chorus": (t.chorus() * 100.0).round(),
        })).collect::<Vec<_>>(),
        "master": score::master_percent(s),
        "reverb_type": score::reverb_type(s).name(),
        "reverb_time": score::reverb_time(s),
        "instruments": s.instruments.iter().map(|i| json!({"id": i.id, "name": i.name, "params": i.params})).collect::<Vec<_>>(),
        "sections": s.sections.iter().map(|x| {
            let mut j = json!({"name": x.name, "bars": [x.start_bar, x.end_bar], "repeat": x.repeat});
            if x.transpose != 0 {
                j["transpose"] = json!(x.transpose);
            }
            if let Some(k) = &x.key {
                j["key"] = json!(k);
            }
            j
        }).collect::<Vec<_>>(),
        "tempo_changes": s.tempos.iter().map(|t| json!({"pos": score::write::fmt_pos(s, t.tick), "bpm": t.bpm})).collect::<Vec<_>>(),
    });
    // with repeated sections or a play order the song plays longer (or
    // shorter) than it is written
    if s.sections.iter().any(|x| x.repeat > 1) || !s.play.is_empty() {
        let played = engine::arrange::played_song(s);
        v["played_seconds"] = json!(played.duration_seconds());
        v["played_bars"] = json!(played.length_bars());
    }
    if !s.play.is_empty() {
        v["play"] = json!(s.play.iter().map(score::write::play_entry_text).collect::<Vec<_>>());
    }
    // signature changes (written bars), and a pickup's length in beats
    if s.has_time_changes() {
        v["time_changes"] = json!(s.time_changes.iter().map(|c| json!({"bar": c.bar, "time_signature": c.sig.to_string()})).collect::<Vec<_>>());
        let pickup = engine::arrange::pickup_ticks(s);
        if pickup > 0 {
            v["pickup_beats"] = json!(pickup as f64 / score::PPQ as f64);
        }
    }
    v
}

/// Which pass a transport tool started: `played_bar` (1-based, as the song
/// plays), the `section`, its `pass` and `passes`, and the pass's
/// `transpose`; `played: false` when the written bars are not in the play
/// order (nothing moved).
fn pass_json(app: &App, v: &mut Value, at: Option<Tick>) {
    let song = app.doc.song();
    let map = app.repeats();
    let Some(t) = at else {
        v["played"] = json!(false);
        return;
    };
    // the played song's bar (each pass in its own signatures)
    v["played_bar"] = json!(app.doc.playable().song.bar_at(t));
    if let Some(seg) = map.segment_at(t).filter(|_| !map.is_identity()) {
        if let Some(s) = seg.section.and_then(|i| song.sections.get(i)) {
            v["section"] = json!(s.name);
        }
        v["pass"] = json!(seg.pass + 1);
        v["passes"] = json!(seg.passes);
        if seg.transpose != 0 {
            v["transpose"] = json!(seg.transpose);
        }
    }
}

/// Parse note lines (optionally with a `## TRACK` header) in the context of
/// this song's tempo/time signature; returns the notes of the first track.
fn parse_notes(song: &Song, track: &Track, text: &str) -> Result<Vec<Note>, String> {
    let has_header = text.lines().any(|l| l.trim_start().starts_with("## TRACK") || l.trim_start().starts_with("##TRACK"));
    let mut full = format!("# SCORE v2\ntempo: {} bpm\ntime_signature: {}/{}\n", song.initial_bpm(), song.time_sig.num, song.time_sig.den);
    // positions are bars of this song, with its signature changes
    for c in &song.time_changes {
        full.push_str(&format!("## TIME {} {}\n", c.bar, c.sig));
    }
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
                    // that track's automation, renumbered to the only track left
                    s.automation.retain(|a| a.track == i);
                    for a in &mut s.automation {
                        a.track = 0;
                    }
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
                // the work before the agent's song stays in the slot as well as in undo
                self.autosave_now();
                self.doc.replace("agent: replace song", song);
                self.selected = self.selected.filter(|s| *s < self.doc.song().tracks.len()).or(Some(0));
                Ok(song_info(self))
            }
            Request::SongCheck { text, all } => {
                let out = |r: engine::check::Report| if all { r.to_text_all() } else { r.to_text() };
                let report = match text {
                    Some(t) => match score::parse_score(&t) {
                        Ok(song) => out(engine::check::check_at(&song, self.doc.sample_base().as_deref())),
                        Err(e) => format!("{e}\nFAIL: 1 error(s)"),
                    },
                    None => out(engine::check::check_at(self.doc.song(), self.doc.sample_base().as_deref())),
                };
                Ok(Value::String(report))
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
                // a section that keeps its name keeps its key, transpose and sounds
                let old = self.doc.song().sections.clone();
                let secs: Vec<Section> = sections
                    .into_iter()
                    .map(|(name, a, b, r)| {
                        let base = old.iter().find(|x| x.name == name).cloned().unwrap_or_default();
                        Section { name, start_bar: a.max(1), end_bar: b.max(a), repeat: r.max(1), ..base }
                    })
                    .collect();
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
            Request::MixSet { track, vol, pan, reverb, chorus, master, reverb_type, reverb_time } => {
                let ti = match track {
                    Some(t) => Some(self.track_index(t)?),
                    None if [vol, pan, reverb, chorus].iter().any(Option::is_some) => return Err("vol, pan, reverb and chorus need a track".into()),
                    None => None,
                };
                let room = match reverb_type.as_deref() {
                    Some(t) => Some(score::ReverbType::parse(t).ok_or_else(|| format!("unknown reverb_type '{t}' (room, hall or plate)"))?),
                    None => None,
                };
                for (name, v, lo, hi) in [("vol", vol, 0.0, 150.0), ("pan", pan, -100.0, 100.0), ("reverb", reverb, 0.0, 100.0), ("chorus", chorus, 0.0, 100.0), ("master", master, 0.0, 200.0)] {
                    if let Some(v) = v.filter(|v| !(lo..=hi).contains(v)) {
                        return Err(format!("{name} {v} is out of range ({lo} to {hi})"));
                    }
                }
                self.doc.edit("agent: mix", |s| {
                    if let Some(i) = ti {
                        for (key, v) in [("vol", vol), ("pan", pan), ("reverb", reverb), ("chorus", chorus)] {
                            if let Some(v) = v {
                                s.tracks[i].set_mix(key, v);
                            }
                        }
                    }
                    if let Some(m) = master {
                        score::set_master(s, m);
                    }
                    if let Some(t) = room {
                        score::set_reverb_type(s, t);
                    }
                    if let Some(t) = reverb_time {
                        score::set_reverb_time(s, (t > 0.0).then_some(t));
                    }
                });
                Ok(song_info(self))
            }
            Request::TransportPlay { bars } => {
                let mut v = json!({"playing": true});
                if let Some(b) = bars {
                    let r = bar_range(self.doc.song(), b)?;
                    self.loop_custom = Some(r);
                    self.looping = true;
                    let at = self.loop_played().map(|l| l.0);
                    self.apply_loop();
                    if let Some(t) = at {
                        self.handle.send(Command::Seek(t));
                    }
                    pass_json(self, &mut v, at);
                }
                self.roll.follow = self.roll.follow_pref;
                self.handle.send(Command::Play);
                Ok(v)
            }
            Request::TransportStop => {
                self.stop();
                Ok(json!({"playing": false}))
            }
            Request::TransportLocate { bar } => {
                let t = self.doc.song().tick_of_bar(bar.max(1));
                let at = self.seek_src(t);
                let mut v = json!({"bar": bar});
                pass_json(self, &mut v, at);
                Ok(v)
            }
            Request::PlaySet { order } => {
                let entries = score::parse::parse_play_text(&order, self.doc.song())?;
                if let Some(e) = entries.iter().find(|e| !self.doc.song().sections.iter().any(|s| s.name == e.name)) {
                    return Err(format!("no section is called \"{}\" (sections: {})", e.name, self.doc.song().sections.iter().map(|s| format!("\"{}\"", s.name)).collect::<Vec<_>>().join(", ")));
                }
                self.doc.edit("agent: play order", |s| s.play = entries);
                self.apply_loop();
                Ok(song_info(self))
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
                let mut v = json!({"loop": self.looping, "bars": bars});
                let at = self.loop_sent.map(|l| l.0);
                if self.looping {
                    pass_json(self, &mut v, at);
                }
                Ok(v)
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
                    // the written bars as written: the play order no longer
                    // lines up with them
                    s.play.clear();
                }
                let out = match path {
                    Some(p) => PathBuf::from(p),
                    None => {
                        let dir = std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir()).join("retromusiclab");
                        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                        dir.join("preview.wav")
                    }
                };
                let buf = crate::render::render_song(&s, None, self.doc.path.as_deref()).map_err(|e| e.to_string())?;
                crate::render::write_wav(&out, &buf, crate::render::SAMPLE_RATE).map_err(|e| e.to_string())?;
                let (peak, rms) = crate::render::stats(&buf);
                Ok(json!({"path": out.display().to_string(), "seconds": buf.len() as f64 / 2.0 / crate::render::SAMPLE_RATE as f64, "peak": peak, "rms": rms}))
            }
            Request::ExportMidi { path } => {
                let bytes = engine::export::export_midi(self.doc.song()).map_err(|e| e.to_string())?;
                std::fs::write(&path, bytes).map_err(|e| format!("write {path}: {e}"))?;
                Ok(json!({"path": path}))
            }
            Request::ExportAudio { path, stems, format, normalize, bits, quality } => {
                use crate::encode::{AudioFormat, Quality};
                if path.is_none() && stems.is_none() {
                    return Err("give a path (the whole mix) or stems (a folder), or both".into());
                }
                let bits = match bits {
                    None if self.settings.wav_bits == 24 => 24,
                    None => 16,
                    Some(b @ (16 | 24)) => b,
                    Some(b) => return Err(format!("bits must be 16 or 24, not {b}")),
                };
                let quality = match quality.as_deref() {
                    None => self.settings.export_quality,
                    Some(q) => Quality::parse(q).ok_or_else(|| format!("quality must be low, standard or best, not {q}"))?,
                };
                let normalize = normalize.unwrap_or(self.settings.normalize_exports);
                let set = |f| crate::render::ExportSettings { enc: crate::encode::EncodeOptions { format: f, bits, quality }, normalize };
                let song = self.doc.song().clone();
                let score_path = self.doc.path.clone();
                let mut answer = serde_json::Map::new();
                let file_format = match &path {
                    Some(p) => Some(AudioFormat::for_path(std::path::Path::new(p))?),
                    None => None,
                };
                let stems_format = match &format {
                    Some(f) => AudioFormat::parse(f)?,
                    None => file_format.unwrap_or(AudioFormat::Wav),
                };
                let (done, total) = (std::sync::atomic::AtomicU32::new(0), std::sync::atomic::AtomicU32::new(1000));
                if let (Some(p), Some(f)) = (&path, file_format) {
                    let d = crate::render::export_file(&song, std::path::Path::new(p), score_path.as_deref(), &set(f), &done, &total).map_err(|e| format!("{e:#}"))?;
                    answer.insert("path".into(), json!(p));
                    answer.insert("format".into(), json!(f.name()));
                    answer.insert("seconds".into(), json!(d.seconds));
                    answer.insert("peak".into(), json!(d.peak));
                    answer.insert("normalised_db".into(), json!(d.gain_db));
                    answer.insert("bytes".into(), json!(d.bytes));
                }
                if let Some(dir) = &stems {
                    let d = crate::render::export_stems(&song, std::path::Path::new(dir), score_path.as_deref(), &set(stems_format), &done, &total).map_err(|e| format!("{e:#}"))?;
                    answer.insert("stems".into(), json!({
                        "folder": dir,
                        "format": stems_format.name(),
                        "files": d.files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                        "skipped_muted": d.skipped,
                        "seconds": d.seconds,
                        "mix_peak": d.peak,
                        "normalised_db": d.gain_db,
                        "bytes": d.bytes,
                    }));
                }
                Ok(serde_json::Value::Object(answer))
            }
            Request::FileSave { path } => {
                if let Some(p) = path {
                    self.doc.save_as(&PathBuf::from(&p)).map_err(|e| e.to_string())?;
                } else {
                    self.doc.save().map_err(|e| e.to_string())?;
                }
                self.drop_autosave();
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
                let pos = self.play_pos();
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
            Request::Undo => Ok(json!({"undone": self.doc.undo().map(|(l, _)| l)})),
            Request::Redo => Ok(json!({"redone": self.doc.redo().map(|(l, _)| l)})),
            Request::AssistDrums { style, bars } => {
                bar_range(self.doc.song(), bars)?;
                let notes = engine::assist::drum_pattern(self.doc.song(), &style, bars).ok_or_else(|| format!("unknown style '{style}' (rock, funk, breakbeat, halftime, four, march, shuffle)"))?;
                let n = notes.len();
                let ti = self.role_track("drums", 0, "kit");
                self.replace_range(ti, bars, notes, &format!("agent: drums {style}"));
                let mut v = json!({"track": ti, "notes": n});
                if let Some(note) = engine::assist::drum_fit_note(self.doc.song(), bars) {
                    v["note"] = json!(note);
                }
                Ok(v)
            }
            Request::AssistFill { bar, style, variant } => {
                let bar = bar.max(1);
                let notes = engine::assist::drum_fill(self.doc.song(), style.as_deref().unwrap_or("rock"), bar, variant.unwrap_or(0));
                let n = notes.len();
                let ti = self.role_track("drums", 0, "kit");
                self.replace_range(ti, (bar, bar), notes, &format!("agent: fill bar {bar}"));
                Ok(json!({"track": ti, "bar": bar, "notes": n}))
            }
            Request::AssistAccompany { progression, bars, bass_style, comp_style } => {
                bar_range(self.doc.song(), bars)?;
                let key = self.key();
                let prog = engine::assist::parse_progression(&progression, key.as_ref(), self.doc.song(), bars)?;
                let bs = bass_style.unwrap_or_else(|| "eighths".into());
                let cs = comp_style.unwrap_or_else(|| "arp16".into());
                let acc = engine::assist::accompany(&prog, &bs, &cs);
                let (nb, nc) = (acc.bass.len(), acc.comp.len());
                let bt = self.role_track("bass", 38, "bass");
                let ct = self.role_track("comp", 81, if cs == "pad" { "pad" } else { "arp" });
                self.replace_range(bt, bars, acc.bass, "agent: accompaniment bass");
                self.replace_range(ct, bars, acc.comp, "agent: accompaniment comp");
                Ok(json!({"bass_track": bt, "comp_track": ct, "bass_notes": nb, "comp_notes": nc, "chords": prog.iter().map(|c| c.chord.name.clone()).collect::<Vec<_>>()}))
            }
            Request::AssistTiming { track, bars, strength, swing, humanize_ticks, humanize_vel, strict } => {
                let i = self.track_index(track)?;
                let range = match bars {
                    Some(b) => Some(bar_range(self.doc.song(), b)?),
                    None => None,
                };
                let grid = self.quant.ticks();
                let seed = self.doc.revision;
                let before = self.doc.song().tracks[i].notes.len();
                self.doc.edit("agent: timing", |s| {
                    let t = &mut s.tracks[i];
                    let mut target: Vec<Note> = Vec::new();
                    t.notes.retain(|n| {
                        let hit = range.map(|(lo, hi)| n.start >= lo && n.start < hi).unwrap_or(true);
                        if hit {
                            target.push(n.clone());
                        }
                        !hit
                    });
                    if strict.unwrap_or(false) {
                        engine::assist::strictify(&mut target, grid);
                    } else {
                        if let Some(st) = strength {
                            engine::assist::quantize(&mut target, grid, st.clamp(0.0, 1.0), swing.unwrap_or(0.0));
                        }
                        if humanize_ticks.is_some() || humanize_vel.is_some() {
                            engine::assist::humanize(&mut target, humanize_ticks.unwrap_or(0) as Tick, humanize_vel.unwrap_or(0), seed);
                        }
                    }
                    t.notes.extend(target);
                });
                Ok(json!({"track": i, "notes_before": before, "notes_after": self.doc.song().tracks[i].notes.len()}))
            }
            Request::AssistHarmony { track } => {
                let song = self.doc.song();
                let detected = engine::assist::detect_key(song);
                let key = self.key().or(detected.map(|(k, _)| k)).ok_or("no notes to analyse")?;
                let chords = engine::assist::chords_per_bar(song, &key);
                let ti = track.or(self.selected);
                let (ook, clashes): (Vec<Value>, Vec<Value>) = match ti.and_then(|t| song.tracks.get(t)) {
                    Some(t) => (
                        if song.has_section_keys() { engine::assist::out_of_key_in(song, t) } else { engine::assist::out_of_key(t, &key) }.into_iter().map(|i| note_json(song, &t.notes[i], t.is_percussion())).collect(),
                        engine::assist::strong_beat_clashes(song, t, &chords).into_iter().map(|(i, p)| json!({"note": note_json(song, &t.notes[i], false), "suggest": score::notes::spell(p, song.key.as_deref())})).collect(),
                    ),
                    None => (vec![], vec![]),
                };
                Ok(json!({
                    "song_key": song.key,
                    "detected_key": detected.map(|(k, c)| json!({"name": k.name(), "confidence": c})),
                    "scale": key.mode.intervals().iter().map(|i| key.spell_pc((key.tonic + i) % 12)).collect::<Vec<_>>(),
                    "also_in_key": key.mode.also_in_key().iter().map(|i| key.spell_pc((key.tonic + i) % 12)).collect::<Vec<_>>(),
                    "section_keys": song.sections.iter().filter(|x| x.key.is_some()).map(|x| json!({"section": x.name, "bars": [x.start_bar, x.end_bar], "key": x.key})).collect::<Vec<_>>(),
                    "chords": chords.iter().map(|c| json!({"bar": c.bar, "chord": c.chord.name, "roman": c.roman, "confidence": c.confidence})).collect::<Vec<_>>(),
                    "track": ti,
                    "out_of_key": ook,
                    "strong_beat_clashes": clashes,
                }))
            }
            Request::AssistSnapStrongBeats { track } => {
                let i = self.track_index(track)?;
                let song = self.doc.song();
                let key = self.key().or(engine::assist::detect_key(song).map(|(k, _)| k)).ok_or("no key")?;
                let chords = engine::assist::chords_per_bar(song, &key);
                let clashes = engine::assist::strong_beat_clashes(song, &song.tracks[i], &chords);
                let n = clashes.len();
                self.doc.edit("agent: snap strong beats", |s| {
                    for (idx, p) in clashes {
                        s.tracks[i].notes[idx].pitch = p;
                    }
                });
                Ok(json!({"moved": n}))
            }
            Request::ArrangeVary { track, bars, variation } => {
                let i = self.track_index(track)?;
                bar_range(self.doc.song(), bars)?;
                use engine::arrange::Variation;
                let (name, arg) = variation.split_once(':').unwrap_or((variation.as_str(), ""));
                let num = || arg.trim_start_matches('+').parse::<i32>().map_err(|_| format!("'{variation}' needs a number, e.g. diatonic:+2"));
                let v = match name {
                    "diatonic" => Variation::Diatonic(num()?),
                    "octave" => Variation::Octave(num()?),
                    "transpose" => Variation::Transpose(num()?),
                    "invert" => Variation::Invert,
                    "thin" => Variation::Thin,
                    "retrograde" => Variation::Retrograde,
                    "accent" => Variation::Accent,
                    _ => return Err(format!("unknown variation '{variation}'")),
                };
                let key = self.key();
                self.doc.edit(format!("agent: {variation}"), |s| engine::arrange::vary(s, i, bars, v, key.as_ref()));
                Ok(json!({"track": i, "bars": bars, "variation": variation}))
            }
            Request::ArrangeCounterLine { track, bars } => {
                let i = self.track_index(track)?;
                bar_range(self.doc.song(), bars)?;
                let key = self.key().or(engine::assist::detect_key(self.doc.song()).map(|(k, _)| k)).ok_or("no key")?;
                let notes = engine::arrange::counter_line(self.doc.song(), i, bars, &key);
                let src = self.doc.song().tracks[i].clone();
                let n = self.doc.song().tracks.len();
                let count = notes.len();
                self.doc.edit("agent: counter-line", |s| {
                    let mut t = Track::new(format!("{} counter", src.name), (n % 15) as u8 + if n % 15 >= 9 { 1 } else { 0 }, src.program);
                    t.instrument = src.instrument;
                    t.notes = notes;
                    s.tracks.push(t);
                });
                Ok(json!({"track": n, "notes": count}))
            }
            Request::ArrangeDuplicateBars { bars, to_bar } => {
                bar_range(self.doc.song(), bars)?;
                self.doc.edit("agent: duplicate bars", |s| engine::arrange::duplicate_bars(s, bars, to_bar.max(1)));
                Ok(json!({"length_bars": self.doc.song().length_bars()}))
            }
            Request::ArrangeInsertBars { at_bar, count } => {
                self.doc.edit("agent: insert bars", |s| engine::arrange::insert_bars(s, at_bar.max(1), count));
                Ok(json!({"length_bars": self.doc.song().length_bars()}))
            }
            Request::ArrangeDeleteBars { bars } => {
                bar_range(self.doc.song(), bars)?;
                self.doc.edit("agent: delete bars", |s| engine::arrange::delete_bars(s, bars));
                Ok(json!({"length_bars": self.doc.song().length_bars()}))
            }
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
                self.set_status(format!("agent: {label}... failed: {e}"));
            } else if label.starts_with("Song") || label.starts_with("Track") || label.starts_with("Notes") || label.starts_with("Instrument") {
                self.set_status(format!("agent: {label}"));
            }
            let _ = c.reply.send(res);
        }
    }
}
