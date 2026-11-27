//! Standard MIDI File import/export via `midly`.

use crate::model::*;
pub use midly;
use midly::num::{u15, u24, u28, u4, u7};
use midly::{Format, Header, MetaMessage, MidiMessage, Smf, Timing, TrackEvent, TrackEventKind};
use std::collections::HashMap;

#[derive(Debug, thiserror::Error)]
pub enum MidiError {
    #[error("not a valid MIDI file: {0}")]
    Parse(String),
    #[error("SMPTE-timed MIDI files are not supported")]
    Smpte,
    #[error("MIDI file contains no notes")]
    Empty,
    #[error("write failed: {0}")]
    Io(#[from] std::io::Error),
}

pub fn import_midi(bytes: &[u8]) -> Result<Song, MidiError> {
    let smf = Smf::parse(bytes).map_err(|e| MidiError::Parse(e.to_string()))?;
    let src_ppq = match smf.header.timing {
        Timing::Metrical(t) => t.as_int() as u64,
        Timing::Timecode(..) => return Err(MidiError::Smpte),
    };
    let scale = |t: u64| -> Tick { ((t as u128 * PPQ as u128 + src_ppq as u128 / 2) / src_ppq as u128) as Tick };

    let mut song = Song::default();
    song.tempos.clear();
    // every time signature event, by tick: they become the bar map
    let mut time_sigs: Vec<(Tick, TimeSig)> = Vec::new();
    let mut key: Option<String> = None;
    let mut tracks: Vec<Track> = Vec::new();

    for (ti, events) in smf.tracks.iter().enumerate() {
        let mut abs: u64 = 0;
        let mut name = String::new();
        // per channel: pending note-ons, collected notes, first program
        let mut pending: HashMap<(u8, u8), (Tick, u8)> = HashMap::new();
        let mut notes: HashMap<u8, Vec<Note>> = HashMap::new();
        let mut programs: HashMap<u8, u8> = HashMap::new();
        // CC 7 / CC 10 a channel gets before its first note: the track's
        // vol= and pan=; CC 91 / CC 93: its reverb= and chorus=
        let mut levels: HashMap<u8, (Option<u8>, Option<u8>)> = HashMap::new();
        let mut sends: HashMap<u8, (Option<u8>, Option<u8>)> = HashMap::new();
        let mut started: Vec<u8> = Vec::new();
        let mut order: Vec<u8> = Vec::new();

        for ev in events {
            abs += ev.delta.as_int() as u64;
            let tick = scale(abs);
            match ev.kind {
                TrackEventKind::Meta(MetaMessage::Tempo(us)) => {
                    let bpm = (60_000_000.0 / us.as_int().max(1) as f64 * 1000.0).round() / 1000.0;
                    song.tempos.retain(|t| t.tick != tick);
                    song.tempos.push(TempoChange { tick, bpm });
                }
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, _, _)) => {
                    time_sigs.retain(|(t, _)| *t != tick);
                    time_sigs.push((tick, TimeSig { num: n.max(1), den: 1u8 << d.min(6) }));
                }
                TrackEventKind::Meta(MetaMessage::KeySignature(sharps, minor)) => {
                    if key.is_none() {
                        key = crate::notes::KeySpelling::from_signature(sharps, minor);
                    }
                }
                TrackEventKind::Meta(MetaMessage::TrackName(b)) => {
                    if name.is_empty() {
                        name = String::from_utf8_lossy(b).trim().to_string();
                    }
                }
                TrackEventKind::Midi { channel, message } => {
                    let ch = channel.as_int();
                    match message {
                        MidiMessage::NoteOn { key, vel } if vel.as_int() > 0 => {
                            let k = key.as_int();
                            if !started.contains(&ch) {
                                started.push(ch);
                            }
                            // retrigger: close the previous one first
                            if let Some((start, v)) = pending.remove(&(ch, k)) {
                                push_note(&mut notes, &mut order, ch, start, tick, k, v);
                            }
                            pending.insert((ch, k), (tick, vel.as_int()));
                        }
                        MidiMessage::NoteOn { key, .. } | MidiMessage::NoteOff { key, .. } => {
                            let k = key.as_int();
                            if let Some((start, v)) = pending.remove(&(ch, k)) {
                                push_note(&mut notes, &mut order, ch, start, tick, k, v);
                            }
                        }
                        MidiMessage::ProgramChange { program } => {
                            programs.entry(ch).or_insert(program.as_int());
                        }
                        MidiMessage::Controller { controller, value } if !started.contains(&ch) && matches!(controller.as_int(), 91 | 93) => {
                            let l = sends.entry(ch).or_default();
                            if controller.as_int() == 91 {
                                l.0 = Some(value.as_int());
                            } else {
                                l.1 = Some(value.as_int());
                            }
                        }
                        MidiMessage::Controller { controller, value } if !started.contains(&ch) && matches!(controller.as_int(), 7 | 10) => {
                            let l = levels.entry(ch).or_default();
                            if controller.as_int() == 7 {
                                l.0 = Some(value.as_int());
                            } else {
                                l.1 = Some(value.as_int());
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        // notes still open at end of track: close them one beat later
        for ((ch, k), (start, v)) in pending.drain() {
            push_note(&mut notes, &mut order, ch, start, start + PPQ as Tick, k, v);
        }
        let multi = order.len() > 1;
        for ch in order {
            let mut ns = notes.remove(&ch).unwrap_or_default();
            if ns.is_empty() {
                continue;
            }
            ns.sort_by_key(|n| (n.start, n.pitch));
            let base = if name.is_empty() { format!("Track {ti}") } else { name.clone() };
            let tname = if multi { format!("{base} ch{}", ch + 1) } else { base };
            let mut t = Track::new(tname, ch, *programs.get(&ch).unwrap_or(&0));
            t.notes = ns;
            let (vol, pan) = levels.get(&ch).copied().unwrap_or_default();
            if let Some(v) = vol.map(vol_from_cc).filter(|v| *v != 100) {
                crate::set_attr(&mut t.attrs, "vol", v.to_string());
            }
            if let Some(p) = pan.map(pan_from_cc).filter(|p| *p != 0) {
                crate::set_attr(&mut t.attrs, "pan", p.to_string());
            }
            let (rev, cho) = sends.get(&ch).copied().unwrap_or_default();
            for (key, v) in [("reverb", rev), ("chorus", cho)] {
                if let Some(v) = v.map(send_from_cc).filter(|v| *v > 0) {
                    crate::set_attr(&mut t.attrs, key, v.to_string());
                }
            }
            tracks.push(t);
        }
    }
    if tracks.is_empty() {
        return Err(MidiError::Empty);
    }
    song.tempos.sort_by_key(|t| t.tick);
    if song.tempos.first().map(|t| t.tick != 0).unwrap_or(true) {
        let bpm = song.tempos.first().map(|t| t.bpm).unwrap_or(120.0);
        song.tempos.insert(0, TempoChange { tick: 0, bpm });
    }
    time_sigs.sort_by_key(|(t, _)| *t);
    let first = time_sigs.first().map(|(_, s)| *s).unwrap_or_default();
    // the first event is bar 1's wherever it is (as before); later ones change it
    let later: Vec<(Tick, TimeSig)> = time_sigs.iter().skip(1).copied().collect();
    song.set_time_map_from_ticks(first, &later);
    song.key = key;
    song.tracks = tracks;
    Ok(song)
}

fn push_note(notes: &mut HashMap<u8, Vec<Note>>, order: &mut Vec<u8>, ch: u8, start: Tick, end: Tick, key: u8, vel: u8) {
    if !order.contains(&ch) {
        order.push(ch);
    }
    let dur = end.saturating_sub(start).max(1);
    notes.entry(ch).or_default().push(Note::new(start, dur, key, vel));
}

/// CC 7 for a level: the track's `vol=` as a factor (1.0 = `vol=100`)
/// times its volume lane (0..1). `vol=100` is CC 7 = 100, General MIDI's
/// default. The MIDI device output and the MIDI file export both use it.
pub fn volume_cc(level: f32) -> u8 {
    (level * 100.0).round().clamp(0.0, 127.0) as u8
}

/// CC 10 for a pan of -1 (left) .. 1 (right); centre is 64.
pub fn pan_cc(pan: f32) -> u8 {
    ((pan.clamp(-1.0, 1.0) + 1.0) * 63.5).round().clamp(0.0, 127.0) as u8
}

/// CC 91 / CC 93 for a send level 0..1 (`reverb=100` is 127).
pub fn send_cc(level: f32) -> u8 {
    (level.clamp(0.0, 1.0) * 127.0).round() as u8
}

/// `reverb=` / `chorus=` (0..100) for a CC 91 / CC 93 read from a file.
pub fn send_from_cc(cc: u8) -> u32 {
    (cc.min(127) as f32 * 100.0 / 127.0).round() as u32
}

/// The CC 91 and CC 93 a track's channel gets in a file and on a MIDI
/// device: the track's sends when any track of the song sends (0 for one
/// without), nothing when none does.
pub fn send_ccs(song: &Song, tr: &Track) -> (Option<u8>, Option<u8>) {
    if crate::has_sends(song) {
        (Some(send_cc(tr.reverb())), Some(send_cc(tr.chorus())))
    } else {
        (None, None)
    }
}

/// `vol=` for a CC 7 read from a file: the inverse of [`volume_cc`].
pub fn vol_from_cc(cc: u8) -> u32 {
    cc as u32
}

/// `pan=` (-100..100) for a CC 10 read from a file: of the values
/// [`pan_cc`] maps to `cc`, the roundest (so `pan=-30` comes back as -30).
pub fn pan_from_cc(cc: u8) -> i32 {
    let all: Vec<i32> = (-100..=100).filter(|p| pan_cc(*p as f32 / 100.0) == cc).collect();
    for step in [100, 50, 25, 10, 5, 2] {
        if let Some(p) = all.iter().copied().filter(|p| p % step == 0).min_by_key(|p| p.abs()) {
            return p;
        }
    }
    all.get(all.len() / 2).copied().unwrap_or(((cc as f32 / 63.5 - 1.0) * 100.0).round() as i32)
}

/// CC 1 (mod wheel) for a note: its `vib=rate/depth` depth (a quarter
/// semitone and more is the full wheel), else `sound` (the sound's own
/// vibrato, 0 without).
pub fn modulation_cc(effects: &[(String, String)], sound: u8) -> u8 {
    let depth = crate::attr(effects, "vib").and_then(|v| v.split('/').nth(1)).and_then(|d| d.trim().parse::<f32>().ok());
    depth.map(|d| (d / 0.25 * 127.0).round().clamp(16.0, 127.0) as u8).unwrap_or(sound)
}

/// A note's `slide=` in semitones (None without, or 0).
pub fn slide_semis(effects: &[(String, String)]) -> Option<f32> {
    crate::attr(effects, "slide").and_then(|v| v.trim_start_matches('+').parse::<f32>().ok()).filter(|s| *s != 0.0 && s.is_finite())
}

/// Seconds a `slide=` takes to reach its interval (the chip rack's glide).
pub const GLIDE_SECONDS: f64 = 0.12;

/// Program number a track should use in a MIDI export without the
/// engine's routing ([`ExportPlan::plain`]). Chip instruments are mapped
/// to a sensible GM equivalent; `program=` on the instrument wins.
pub fn export_program(song: &Song, track: &Track) -> u8 {
    if let Some(inst) = song.instrument_for_track(track) {
        if let Some(p) = inst.get("program").and_then(|p| p.parse::<u8>().ok()) {
            if inst.is_sf2() || inst.get("gm").is_some() {
                return p & 127;
            }
        }
        if let Some(p) = inst.get("gm").and_then(|p| p.parse::<u8>().ok()) {
            return p & 127;
        }
        if let Some(chip) = inst.chip() {
            let voice = inst.get("voice").unwrap_or("");
            return match (chip, voice) {
                (_, "tri") | (_, "triangle") => 38,          // synth bass 1
                (_, "wave") => 81,                            // sawtooth lead
                (_, "noise") => 0,
                ("c64", "saw") => 81,
                _ => 80,                                      // square lead
            };
        }
    }
    track.program
}

/// One note as a MIDI file gets it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanNote {
    pub start: Tick,
    /// The note-off (a `cut=` shortens it).
    pub end: Tick,
    pub key: u8,
    pub vel: u8,
    pub channel: u8,
    /// CC 1 for the note (see [`modulation_cc`]).
    pub modulation: u8,
    /// `slide=` in semitones: pitch bend from the centre over [`GLIDE_SECONDS`].
    pub slide: Option<f32>,
    /// `duty=` as CC 70 (a timbre hint).
    pub duty: Option<u8>,
}

/// A track as a MIDI file gets it: its channel and sound, its volume and
/// pan as CC 7 / CC 10 (empty on a channel an earlier track sets), the
/// program changes of section sound swaps, and its notes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackPlan {
    pub name: String,
    pub channel: u8,
    pub program: u8,
    /// Bank select (CC 0) before the program when not 0; 128 marks percussion (none sent).
    pub bank: u8,
    /// CC 7 values from tick 0 on (the first at tick 0).
    pub volume: Vec<(Tick, u8)>,
    /// CC 10 values from tick 0 on.
    pub pan: Vec<(Tick, u8)>,
    /// CC 91 (reverb send) and CC 93 (chorus send) at tick 0; None: not
    /// sent (a song with no sends at all leaves the player's defaults).
    pub reverb: Option<u8>,
    pub chorus: Option<u8>,
    /// Program changes on the track's channel: (tick, program, bank select
    /// to send before it). A section swap's start and its end.
    pub programs: Vec<(Tick, u8, Option<u8>)>,
    pub notes: Vec<PlanNote>,
}

/// What [`export_midi_with`] writes, one entry per song track. The app
/// builds it from the engine's routing (`engine::export`), so a file
/// plays what the MIDI device output plays.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ExportPlan {
    pub tracks: Vec<TrackPlan>,
}

/// CC values along a lane every sixteenth of a ramp (and at each point),
/// from `value(tick)`, without repeats.
pub fn lane_steps(points: &[(Tick, f32)], value: impl Fn(Tick) -> u8) -> Vec<(Tick, u8)> {
    let mut out: Vec<(Tick, u8)> = Vec::new();
    let mut push = |t: Tick, v: u8| {
        if out.last().map(|l| l.1) != Some(v) {
            out.push((t, v));
        }
    };
    if points.first().map(|p| p.0 > 0).unwrap_or(false) {
        push(0, value(0));
    }
    for (k, &(t, v)) in points.iter().enumerate() {
        push(t, value(t));
        if let Some(&(t2, v2)) = points.get(k + 1) {
            if v2 != v {
                let step = (PPQ / 4) as Tick;
                let mut x = t + step;
                while x < t2 {
                    push(x, value(x));
                    x += step;
                }
            }
        }
    }
    out
}

impl ExportPlan {
    /// The plan from the song alone: each track on its own `channel`, its
    /// program from [`export_program`], `vol=` / `pan=` and the lanes as
    /// CC 7 / CC 10, no section swaps. `engine::export` is the full one.
    pub fn plain(song: &Song) -> ExportPlan {
        let tracks = song
            .tracks
            .iter()
            .enumerate()
            .map(|(ti, tr)| {
                let gain = tr.gain();
                let vlane = song.automation_points(ti, "volume");
                let plane = song.automation_points(ti, "pan");
                let volume = if vlane.is_empty() { vec![(0, volume_cc(gain))] } else { lane_steps(vlane, |t| volume_cc(gain * Automation::value_at(vlane, t).unwrap_or(100.0) / 100.0)) };
                let pan = if plane.is_empty() { vec![(0, pan_cc(tr.pan()))] } else { lane_steps(plane, |t| pan_cc(Automation::value_at(plane, t).unwrap_or(0.0) / 100.0)) };
                let notes = crate::expand::sounding_notes(song, ti)
                    .into_iter()
                    .map(|snd| {
                        let n = snd.note;
                        PlanNote { start: n.start, end: n.end(), key: n.pitch, vel: n.vel, channel: tr.channel & 15, modulation: modulation_cc(&n.effects, 0), slide: slide_semis(&n.effects), duty: duty_cc(&n.effects) }
                    })
                    .collect();
                let (reverb, chorus) = send_ccs(song, tr);
                TrackPlan { name: tr.name.clone(), channel: tr.channel & 15, program: export_program(song, tr), bank: if tr.is_percussion() { 128 } else { 0 }, volume, pan, reverb, chorus, programs: Vec::new(), notes }
            })
            .collect();
        ExportPlan { tracks }
    }
}

/// CC 70 for a note's `duty=` (a timbre hint for GM synths).
pub fn duty_cc(effects: &[(String, String)]) -> Option<u8> {
    crate::attr(effects, "duty").and_then(|d| d.trim_end_matches('%').parse::<u8>().ok()).map(|d| (d as u16 * 127 / 75).min(127) as u8)
}

/// The song as a Standard MIDI File from its own settings
/// ([`ExportPlan::plain`]). The app exports with `engine::export::export_midi`,
/// which follows the MIDI device routing.
pub fn export_midi(song: &Song) -> Result<Vec<u8>, MidiError> {
    export_midi_with(song, &ExportPlan::plain(song))
}

/// Pitch bend value (-8192..8191) for `semis` at a bend range of `range`.
fn bend_value(semis: f64, range: f64) -> i16 {
    (semis / range * 8192.0).round().clamp(-8192.0, 8191.0) as i16
}

/// Write the song's conductor track (title, time and key signature,
/// tempo map) and one MIDI track per entry of `plan`.
pub fn export_midi_with(song: &Song, plan: &ExportPlan) -> Result<Vec<u8>, MidiError> {
    let mut tracks: Vec<Vec<TrackEvent>> = Vec::new();

    // Conductor track: name, time signature, key signature, tempo map.
    let mut meta: Vec<(Tick, TrackEventKind)> = Vec::new();
    let title = song.title.as_bytes();
    if !title.is_empty() {
        meta.push((0, TrackEventKind::Meta(MetaMessage::TrackName(title))));
    }
    let den_pow = (song.time_sig.den as f32).log2().round() as u8;
    meta.push((0, TrackEventKind::Meta(MetaMessage::TimeSignature(song.time_sig.num, den_pow, 24, 8))));
    // and at every change (the played song's: every pass of a repeat)
    for c in &song.time_changes {
        let den_pow = (c.sig.den as f32).log2().round() as u8;
        meta.push((song.tick_of_bar(c.bar), TrackEventKind::Meta(MetaMessage::TimeSignature(c.sig.num, den_pow, 24, 8))));
    }
    let song_sig = song.key.as_deref().and_then(crate::notes::KeySpelling::signature);
    if let Some((sharps, minor)) = song_sig {
        meta.push((0, TrackEventKind::Meta(MetaMessage::KeySignature(sharps, minor))));
    }
    // a section with a key= changes the signature at its start (its
    // sounding key: transposed by its transpose=) and back after it
    if song.has_section_keys() {
        let mut marks: Vec<(Tick, u8, (i8, bool))> = Vec::new();
        for sec in &song.sections {
            let Some(sig) = sec.key.as_deref().and_then(|k| crate::notes::KeySpelling::signature_transposed(k, sec.transpose as i32)) else { continue };
            marks.push((song.tick_of_bar(sec.start_bar.max(1)), 1, sig));
            if let Some(back) = song_sig {
                marks.push((song.tick_of_bar(sec.end_bar.max(sec.start_bar) + 1), 0, back));
            }
        }
        marks.sort_by_key(|m| (m.0, m.1));
        let mut cur = song_sig;
        for (i, &(tick, _, sig)) in marks.iter().enumerate() {
            // at one tick the section starting there wins over the way back
            if marks.get(i + 1).is_some_and(|m| m.0 == tick) {
                continue;
            }
            if cur != Some(sig) {
                if tick == 0 {
                    meta.retain(|(t, k)| !(*t == 0 && matches!(k, TrackEventKind::Meta(MetaMessage::KeySignature(..)))));
                }
                meta.push((tick, TrackEventKind::Meta(MetaMessage::KeySignature(sig.0, sig.1))));
                cur = Some(sig);
            }
        }
    }
    for t in &song.tempos {
        let us = (60_000_000.0 / t.bpm).round().clamp(1.0, 16_777_215.0) as u32;
        meta.push((t.tick, TrackEventKind::Meta(MetaMessage::Tempo(u24::new(us)))));
    }
    tracks.push(to_deltas(meta));

    let cc = |ch: u8, c: u8, v: u8| TrackEventKind::Midi { channel: u4::new(ch & 15), message: MidiMessage::Controller { controller: u7::new(c), value: u7::new(v & 127) } };
    let bend = |ch: u8, v: i16| TrackEventKind::Midi { channel: u4::new(ch & 15), message: MidiMessage::PitchBend { bend: midly::PitchBend::from_int(v) } };
    for tp in &plan.tracks {
        let ch = tp.channel & 15;
        // (tick, order, kind): at one tick, setup first, then note-offs
        // and controllers, then note-ons
        let mut evs: Vec<(Tick, u8, TrackEventKind)> = Vec::new();
        evs.push((0, 0, TrackEventKind::Meta(MetaMessage::TrackName(tp.name.as_bytes()))));
        if tp.bank > 0 && tp.bank < 128 {
            evs.push((0, 0, cc(ch, 0, tp.bank)));
        }
        evs.push((0, 0, TrackEventKind::Midi { channel: u4::new(ch), message: MidiMessage::ProgramChange { program: u7::new(tp.program & 127) } }));
        for &(t, v) in &tp.volume {
            evs.push((t, 0, cc(ch, 7, v)));
        }
        for &(t, v) in &tp.pan {
            evs.push((t, 0, cc(ch, 10, v)));
        }
        if let Some(v) = tp.reverb {
            evs.push((0, 0, cc(ch, 91, v)));
        }
        if let Some(v) = tp.chorus {
            evs.push((0, 0, cc(ch, 93, v)));
        }
        for &(t, p, bank) in &tp.programs {
            if let Some(b) = bank {
                evs.push((t, 0, cc(ch, 0, b)));
            }
            evs.push((t, 0, TrackEventKind::Midi { channel: u4::new(ch), message: MidiMessage::ProgramChange { program: u7::new(p & 127) } }));
        }
        // the bend range each channel needs for its slides (at least 2 semitones, at most 12)
        let mut ranges: Vec<(u8, f64)> = Vec::new();
        for n in &tp.notes {
            if let Some(sl) = n.slide {
                let need = (sl.abs().ceil() as f64).clamp(2.0, 12.0);
                match ranges.iter_mut().find(|r| r.0 == n.channel) {
                    Some(r) => r.1 = r.1.max(need),
                    None => ranges.push((n.channel, need)),
                }
            }
        }
        for &(c, semis) in &ranges {
            // RPN 0 (pitch bend sensitivity), then the null RPN
            for (num, v) in [(101, 0), (100, 0), (6, semis as u8), (38, 0), (101, 127), (100, 127)] {
                evs.push((0, 0, cc(c, num, v)));
            }
        }
        let mut last_cc: HashMap<(u8, u8), u8> = HashMap::new();
        for n in &tp.notes {
            let key = u7::new(n.key & 127);
            let nch = u4::new(n.channel & 15);
            let mut hints: Vec<(u8, u8)> = vec![(1, n.modulation)];
            if let Some(d) = n.duty {
                hints.push((70, d));
            }
            for (c, val) in hints {
                if last_cc.get(&(n.channel, c)).copied() != Some(val) {
                    last_cc.insert((n.channel, c), val);
                    evs.push((n.start, 1, cc(n.channel, c, val)));
                }
            }
            if let Some(semis) = n.slide {
                // a glide from the centre to the interval over the chip's
                // glide time, in eight steps, and the centre at the note-off
                let range = ranges.iter().find(|r| r.0 == n.channel).map(|r| r.1).unwrap_or(2.0);
                let secs = song.tick_to_seconds(n.start);
                let glide_end = seconds_to_tick(song, secs + GLIDE_SECONDS).max(n.start + 1);
                let len = glide_end.min(n.end).saturating_sub(n.start).max(1);
                evs.push((n.start, 1, bend(n.channel, 0)));
                for k in 1..=8u64 {
                    let t = n.start + len * k / 8;
                    let f = if glide_end <= n.end { k as f64 / 8.0 } else { (t - n.start) as f64 / (glide_end - n.start) as f64 };
                    evs.push((t, 1, bend(n.channel, bend_value(semis as f64 * f, range))));
                }
                evs.push((n.end, 1, bend(n.channel, 0)));
            }
            evs.push((n.start, 2, TrackEventKind::Midi { channel: nch, message: MidiMessage::NoteOn { key, vel: u7::new(n.vel.clamp(1, 127)) } }));
            evs.push((n.end, 1, TrackEventKind::Midi { channel: nch, message: MidiMessage::NoteOff { key, vel: u7::new(0) } }));
        }
        evs.sort_by_key(|(t, o, _)| (*t, *o));
        tracks.push(to_deltas(evs.into_iter().map(|(t, _, k)| (t, k)).collect()));
    }

    let smf = Smf { header: Header::new(Format::Parallel, Timing::Metrical(u15::new(PPQ as u16))), tracks };
    let mut out = Vec::new();
    smf.write_std(&mut out)?;
    Ok(out)
}

/// The tick at `secs` seconds from the start, honouring the tempo map.
fn seconds_to_tick(song: &Song, secs: f64) -> Tick {
    let mut pos: Tick = 0;
    let mut at = 0.0;
    let mut bpm = song.initial_bpm();
    for t in &song.tempos {
        if t.tick > pos {
            let span = (t.tick - pos) as f64 / PPQ as f64 * 60.0 / bpm;
            if at + span >= secs {
                break;
            }
            at += span;
            pos = t.tick;
        }
        bpm = t.bpm;
    }
    pos + ((secs - at).max(0.0) * bpm / 60.0 * PPQ as f64).round() as Tick
}

fn to_deltas(mut evs: Vec<(Tick, TrackEventKind)>) -> Vec<TrackEvent> {
    evs.sort_by_key(|(t, _)| *t);
    let mut out = Vec::with_capacity(evs.len() + 1);
    let mut last = 0;
    for (t, kind) in evs {
        out.push(TrackEvent { delta: u28::new((t - last) as u32), kind });
        last = t;
    }
    out.push(TrackEvent { delta: u28::new(0), kind: TrackEventKind::Meta(MetaMessage::EndOfTrack) });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_roundtrip() {
        let mut s = Song { title: "RT".into(), ..Default::default() };
        s.tempos.push(TempoChange { tick: 4 * PPQ as Tick, bpm: 90.0 });
        let mut t = Track::new("Lead", 0, 81);
        t.notes.push(Note::new(0, 480, 60, 100));
        t.notes.push(Note::new(480, 480, 64, 90));
        t.notes.push(Note::new(480, 960, 67, 80));
        s.tracks.push(t);
        let mut d = Track::new("Drums", 9, 0);
        d.notes.push(Note::new(0, 240, 36, 110));
        s.tracks.push(d);
        let bytes = export_midi(&s).unwrap();
        let back = import_midi(&bytes).unwrap();
        assert_eq!(back.tempos, s.tempos);
        assert_eq!(back.tracks.len(), 2);
        assert_eq!(back.tracks[0].name, "Lead");
        assert_eq!(back.tracks[0].program, 81);
        assert_eq!(back.tracks[0].notes, s.tracks[0].notes);
        assert_eq!(back.tracks[1].channel, 9);
        assert_eq!(back.tracks[1].notes[0].pitch, 36);
    }

    #[test]
    fn volume_automation_is_exported_as_cc7() {
        let mut s = Song::default();
        let mut t = Track::new("Lead", 0, 81);
        t.notes.push(Note::new(0, 240, 60, 100));
        s.tracks.push(t);
        s.set_automation(0, "volume", vec![(0, 100.0), (PPQ as Tick, 0.0)]);
        s.set_automation(0, "pan", vec![(0, -100.0), (2 * PPQ as Tick, 100.0)]);
        let bytes = export_midi(&s).unwrap();
        let smf = Smf::parse(&bytes).unwrap();
        let mut tick = 0u64;
        let (mut ccs, mut pans) = (Vec::new(), Vec::new());
        for ev in &smf.tracks[1] {
            tick += ev.delta.as_int() as u64;
            if let TrackEventKind::Midi { message: MidiMessage::Controller { controller, value }, .. } = ev.kind {
                match controller.as_int() {
                    7 => ccs.push((tick, value.as_int())),
                    10 => pans.push((tick, value.as_int())),
                    _ => {}
                }
            }
        }
        assert_eq!(ccs, vec![(0, 100), (240, 75), (480, 50), (720, 25), (960, 0)], "vol=100 times the lane, as the device");
        assert_eq!((pans.first(), pans.last()), (Some(&(0, 0)), Some(&(1920, 127))), "the pan lane as CC 10: {pans:?}");
    }

    fn events(bytes: &[u8], track: usize) -> Vec<(u64, TrackEventKind<'_>)> {
        let smf = Smf::parse(bytes).unwrap();
        let mut tick = 0u64;
        smf.tracks[track].iter().map(|ev| {
            tick += ev.delta.as_int() as u64;
            (tick, ev.kind)
        }).collect()
    }

    fn ccs(bytes: &[u8], track: usize, num: u8) -> Vec<(u64, u8)> {
        events(bytes, track).into_iter().filter_map(|(t, k)| match k {
            TrackEventKind::Midi { message: MidiMessage::Controller { controller, value }, .. } if controller.as_int() == num => Some((t, value.as_int())),
            _ => None,
        }).collect()
    }

    /// Finding 1: `vol=` and `pan=` on a TRACK line reach the file as CC 7
    /// and CC 10 at tick 0, and come back from it.
    #[test]
    fn track_volume_and_pan_are_exported_and_imported() {
        let text = "## TRACK \"Oboe\" channel=0 program=68 vol=80 pan=-30\n001:01.00 G4 1 v90\n## TRACK \"Violin\" channel=1 program=40\n001:01.00 D5 1 v90\n";
        let s = crate::parse_score(text).unwrap();
        let bytes = export_midi(&s).unwrap();
        assert_eq!(ccs(&bytes, 1, 7), vec![(0, 80)]);
        assert_eq!(ccs(&bytes, 1, 10), vec![(0, 44)]);
        assert_eq!(ccs(&bytes, 2, 7), vec![(0, 100)], "the default is GM's 100");
        assert_eq!(ccs(&bytes, 2, 10), vec![(0, 64)]);
        let back = import_midi(&bytes).unwrap();
        assert_eq!(crate::attr(&back.tracks[0].attrs, "vol"), Some("80"));
        assert_eq!(crate::attr(&back.tracks[0].attrs, "pan"), Some("-30"));
        assert!(back.tracks[1].attrs.is_empty(), "defaults are not written: {:?}", back.tracks[1].attrs);
        assert_eq!(export_midi(&back).unwrap(), bytes, "MIDI to score to MIDI keeps the balance");
    }

    /// Wave P: `reverb=` and `chorus=` are CC 91 and CC 93 at tick 0 (0 on a
    /// track without, once any track sends), and come back as the keys.
    #[test]
    fn reverb_and_chorus_sends_are_exported_and_imported() {
        let text = "## TRACK \"Pad\" channel=0 program=89 reverb=40 chorus=25\n001:01.00 C4 1 v90\n## TRACK \"Bass\" channel=1 program=33\n001:01.00 C2 1 v90\n";
        let s = crate::parse_score(text).unwrap();
        let bytes = export_midi(&s).unwrap();
        assert_eq!(ccs(&bytes, 1, 91), vec![(0, 51)]);
        assert_eq!(ccs(&bytes, 1, 93), vec![(0, 32)]);
        assert_eq!(ccs(&bytes, 2, 91), vec![(0, 0)], "a dry track says so once the song sends");
        let back = import_midi(&bytes).unwrap();
        assert_eq!(crate::attr(&back.tracks[0].attrs, "reverb"), Some("40"));
        assert_eq!(crate::attr(&back.tracks[0].attrs, "chorus"), Some("25"));
        assert_eq!(crate::attr(&back.tracks[1].attrs, "reverb"), None);
        assert_eq!(export_midi(&back).unwrap(), bytes);
        // a song without sends writes no CC 91 / CC 93 (the file it always wrote)
        let dry = crate::parse_score("## TRACK \"Bass\" channel=1 program=33\n001:01.00 C2 1 v90\n").unwrap();
        let bytes = export_midi(&dry).unwrap();
        assert!(ccs(&bytes, 1, 91).is_empty() && ccs(&bytes, 1, 93).is_empty());
        for v in 0..=100u32 {
            assert_eq!(send_from_cc(send_cc(v as f32 / 100.0)), v);
        }
    }

    #[test]
    fn pan_inverse_picks_round_values() {
        for p in (-100..=100).step_by(5) {
            assert_eq!(pan_from_cc(pan_cc(p as f32 / 100.0)), p, "pan {p}");
        }
        for cc in 0..=127u8 {
            assert_eq!(pan_cc(pan_from_cc(cc) as f32 / 100.0), cc);
        }
    }

    /// Finding 6: the key becomes a key signature meta event, and comes back.
    #[test]
    fn key_signature_is_exported_and_imported() {
        let mut s = crate::parse_score("key: G minor\n## TRACK \"a\" channel=0\n001:01.00 G4 1 v90\n").unwrap();
        let bytes = export_midi(&s).unwrap();
        let keys: Vec<(i8, bool)> = events(&bytes, 0).into_iter().filter_map(|(_, k)| match k {
            TrackEventKind::Meta(MetaMessage::KeySignature(n, m)) => Some((n, m)),
            _ => None,
        }).collect();
        assert_eq!(keys, vec![(-2, true)]);
        assert_eq!(import_midi(&bytes).unwrap().key.as_deref(), Some("G minor"));
        s.key = Some("D dorian".into());
        let bytes = export_midi(&s).unwrap();
        assert!(events(&bytes, 0).iter().any(|(_, k)| matches!(k, TrackEventKind::Meta(MetaMessage::KeySignature(0, false)))), "a mode: its parent major's signature");
        s.key = Some("D chorale".into());
        let bytes = export_midi(&s).unwrap();
        assert!(!events(&bytes, 0).iter().any(|(_, k)| matches!(k, TrackEventKind::Meta(MetaMessage::KeySignature(..)))), "not a key: none");
    }

    #[test]
    fn a_slide_is_pitch_bend_with_its_range_first() {
        let s = crate::parse_score("tempo: 120 bpm\n## TRACK \"a\" channel=0\n001:01.00 C4 1 v90 slide=+5 vib=5/0.3\n001:02.00 D4 1 v90\n").unwrap();
        let bytes = export_midi(&s).unwrap();
        let evs = events(&bytes, 1);
        let bends: Vec<(u64, i16)> = evs.iter().filter_map(|(t, k)| match k {
            TrackEventKind::Midi { message: MidiMessage::PitchBend { bend }, .. } => Some((*t, bend.as_int())),
            _ => None,
        }).collect();
        assert_eq!(bends.first(), Some(&(0, 0)));
        assert_eq!(bends.iter().map(|b| b.1).max(), Some(8191), "five semitones at a range of five: {bends:?}");
        assert_eq!(bends.last(), Some(&(960, 0)), "centred at the note-off");
        // a glide of 0.12 s at 120 bpm is 230 ticks
        assert!(bends.iter().any(|b| b.0 == 230 && b.1 == 8191), "{bends:?}");
        assert_eq!(ccs(&bytes, 1, 6), vec![(0, 5)], "RPN 0 data entry: five semitones");
        assert_eq!(ccs(&bytes, 1, 101), vec![(0, 0), (0, 127)]);
        assert!(ccs(&bytes, 1, 65).is_empty() && ccs(&bytes, 1, 5).is_empty(), "no portamento controllers");
        assert_eq!(ccs(&bytes, 1, 1), vec![(0, 127), (960, 0)], "vib= is the mod wheel");
    }

    #[test]
    fn echo_is_exported_as_notes() {
        let mut s = Song::default();
        let mut t = Track::new("Lead", 0, 81);
        t.notes.push(Note::new(0, 240, 60, 100));
        t.notes.push(Note::new(4 * PPQ as Tick, 240, 62, 100));
        crate::set_attr(&mut t.attrs, "echo", "0.5");
        s.tracks.push(t);
        let back = import_midi(&export_midi(&s).unwrap()).unwrap();
        let got: Vec<(Tick, u8)> = back.tracks[0].notes.iter().map(|n| (n.start, n.vel)).collect();
        assert_eq!(got, vec![(0, 100), (480, 50), (4 * PPQ as Tick, 100)], "the last note's echo is past the song end");
    }

    /// Wave S: a file in 4/4, 3/4 and 4/4 imports with the same bar lines,
    /// and exports a time signature event at each change.
    #[test]
    fn time_signature_changes_round_trip_with_their_bar_lines() {
        let mut s = Song { time_changes: vec![TimeChange::new(3, TimeSig { num: 3, den: 4 }), TimeChange::new(5, TimeSig::default())], ..Default::default() };
        let mut t = Track::new("a", 0, 0);
        for bar in 1..=6 {
            t.notes.push(Note::new(s.tick_of_bar(bar), 240, 60 + bar as u8, 100));
        }
        s.tracks.push(t);
        let bytes = export_midi(&s).unwrap();
        let smf = Smf::parse(&bytes).unwrap();
        let mut at = 0u32;
        let sigs: Vec<(u32, u8, u8)> = smf.tracks[0].iter().filter_map(|e| {
            at += e.delta.as_int();
            match e.kind {
                TrackEventKind::Meta(MetaMessage::TimeSignature(n, d, _, _)) => Some((at, n, d)),
                _ => None,
            }
        }).collect();
        let q = PPQ;
        assert_eq!(sigs, vec![(0, 4, 2), (8 * q, 3, 2), (14 * q, 4, 2)]);
        let back = import_midi(&bytes).unwrap();
        assert_eq!(back.time_sig, s.time_sig);
        assert_eq!(back.time_changes, s.time_changes);
        let bars: Vec<(u32, f64)> = back.tracks[0].notes.iter().map(|n| back.bar_beat(n.start)).collect();
        assert_eq!(bars, (1..=6).map(|b| (b, 1.0)).collect::<Vec<_>>());
        // a file with one signature imports as before: no TIME lines
        let plain = import_midi(&export_midi(&Song { tracks: s.tracks.clone(), ..Default::default() }).unwrap()).unwrap();
        assert!(plain.time_changes.is_empty());
    }
}
