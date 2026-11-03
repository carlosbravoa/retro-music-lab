//! Standard MIDI File import/export via `midly`.

use crate::model::*;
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
    let mut time_sig: Option<TimeSig> = None;
    let mut tracks: Vec<Track> = Vec::new();

    for (ti, events) in smf.tracks.iter().enumerate() {
        let mut abs: u64 = 0;
        let mut name = String::new();
        // per channel: pending note-ons, collected notes, first program
        let mut pending: HashMap<(u8, u8), (Tick, u8)> = HashMap::new();
        let mut notes: HashMap<u8, Vec<Note>> = HashMap::new();
        let mut programs: HashMap<u8, u8> = HashMap::new();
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
                    if time_sig.is_none() {
                        time_sig = Some(TimeSig { num: n.max(1), den: 1u8 << d.min(6) });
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
    song.time_sig = time_sig.unwrap_or_default();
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

/// Program number a track should use in a MIDI export. Chip instruments are
/// mapped to a sensible GM equivalent; `program=` on the instrument wins.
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

pub fn export_midi(song: &Song) -> Result<Vec<u8>, MidiError> {
    let mut tracks: Vec<Vec<TrackEvent>> = Vec::new();

    // Conductor track: name, time signature, tempo map.
    let mut meta: Vec<(Tick, TrackEventKind)> = Vec::new();
    let title = song.title.as_bytes();
    if !title.is_empty() {
        meta.push((0, TrackEventKind::Meta(MetaMessage::TrackName(title))));
    }
    let den_pow = (song.time_sig.den as f32).log2().round() as u8;
    meta.push((0, TrackEventKind::Meta(MetaMessage::TimeSignature(song.time_sig.num, den_pow, 24, 8))));
    for t in &song.tempos {
        let us = (60_000_000.0 / t.bpm).round().clamp(1.0, 16_777_215.0) as u32;
        meta.push((t.tick, TrackEventKind::Meta(MetaMessage::Tempo(u24::new(us)))));
    }
    tracks.push(to_deltas(meta));

    for (ti, tr) in song.tracks.iter().enumerate() {
        let ch = u4::new(tr.channel & 15);
        let mut evs: Vec<(Tick, u8, TrackEventKind)> = Vec::new(); // (tick, order, kind)
        evs.push((0, 0, TrackEventKind::Meta(MetaMessage::TrackName(tr.name.as_bytes()))));
        evs.push((0, 0, TrackEventKind::Midi { channel: ch, message: MidiMessage::ProgramChange { program: u7::new(export_program(song, tr) & 127) } }));
        let mut last_cc: std::collections::HashMap<u8, u8> = std::collections::HashMap::new();
        // as it sounds: echoes become real notes
        for snd in crate::expand::sounding_notes(song, ti) {
            let n = &snd.note;
            let key = u7::new(n.pitch & 127);
            // chip effects as GM-friendly controller hints, only when they change
            let mut hints: Vec<(u8, u8)> = Vec::new();
            let vib = crate::attr(&n.effects, "vib").map(|_| 64).unwrap_or(0);
            hints.push((1, vib));
            if let Some(d) = crate::attr(&n.effects, "duty").and_then(|d| d.trim_end_matches('%').parse::<u8>().ok()) {
                hints.push((70, (d as u16 * 127 / 75).min(127) as u8));
            }
            let slide = crate::attr(&n.effects, "slide").is_some();
            hints.push((65, if slide { 127 } else { 0 }));
            if slide {
                hints.push((5, 20));
            }
            for (cc, val) in hints {
                if last_cc.get(&cc).copied() != Some(val) {
                    last_cc.insert(cc, val);
                    evs.push((n.start, 1, TrackEventKind::Midi { channel: ch, message: MidiMessage::Controller { controller: u7::new(cc), value: u7::new(val) } }));
                }
            }
            evs.push((n.start, 2, TrackEventKind::Midi { channel: ch, message: MidiMessage::NoteOn { key, vel: u7::new(n.vel.clamp(1, 127)) } }));
            evs.push((n.end(), 1, TrackEventKind::Midi { channel: ch, message: MidiMessage::NoteOff { key, vel: u7::new(0) } }));
        }
        // volume automation as CC 7 and pan automation as CC 10, with a step
        // every sixteenth along ramps
        // (param, controller, lane value -> controller value)
        type Lane = (&'static str, u8, fn(f32) -> u8);
        let lanes: [Lane; 2] = [
            ("volume", 7, |v| ((v.clamp(0.0, 100.0) / 100.0) * 127.0).round() as u8),
            ("pan", 10, |v| ((v.clamp(-100.0, 100.0) / 100.0 + 1.0) * 63.5).round().clamp(0.0, 127.0) as u8),
        ];
        for (param, cc, to_cc) in lanes {
            let pts = song.automation_points(ti, param);
            let msg = |v: f32| TrackEventKind::Midi { channel: ch, message: MidiMessage::Controller { controller: u7::new(cc), value: u7::new(to_cc(v)) } };
            for (k, &(t, v)) in pts.iter().enumerate() {
                evs.push((t, 0, msg(v)));
                if let Some(&(t2, v2)) = pts.get(k + 1) {
                    if v2 != v {
                        let step = (PPQ / 4) as Tick;
                        let mut x = t + step;
                        while x < t2 {
                            evs.push((x, 0, msg(crate::Automation::value_at(pts, x).unwrap_or(v))));
                            x += step;
                        }
                    }
                }
            }
        }
        evs.sort_by_key(|(t, o, _)| (*t, *o));
        tracks.push(to_deltas(evs.into_iter().map(|(t, _, k)| (t, k)).collect()));
    }

    let smf = Smf { header: Header::new(Format::Parallel, Timing::Metrical(u15::new(PPQ as u16))), tracks };
    let mut out = Vec::new();
    smf.write_std(&mut out)?;
    Ok(out)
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
        assert_eq!(ccs, vec![(0, 127), (240, 95), (480, 64), (720, 32), (960, 0)]);
        assert_eq!((pans.first(), pans.last()), (Some(&(0, 0)), Some(&(1920, 127))), "the pan lane as CC 10: {pans:?}");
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
}
