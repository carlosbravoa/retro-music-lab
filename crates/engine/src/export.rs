//! The song as a Standard MIDI File, as the MIDI device output plays it:
//! repeats written out, every track on the channel, program and bank the
//! device gets ([`crate::playable`]'s routes), `vol=` / `pan=` and the
//! lanes as CC 7 / CC 10 through the same mapping, `reverb=` / `chorus=`
//! as CC 91 / CC 93, section sound swaps as
//! program changes (a percussion sound's notes on channel 10), `slide=` as
//! pitch bend and `vib=` as CC 1. `score::midi` writes the file.

use crate::playable::{swap_route, Playable};
use score::midi::{lane_steps, modulation_cc, pan_cc, slide_semis, duty_cc, ExportPlan, MidiError, PlanNote, TrackPlan};
use score::{Song, Tick};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// What [`export_midi`] writes: the played song (repeats written out) and its plan.
pub fn plan(song: &Song) -> (Arc<Song>, ExportPlan) {
    let p = Playable::new(Arc::new(crate::arrange::played_song(song)));
    let song = p.song.clone();
    let mut tracks = Vec::with_capacity(song.tracks.len());
    // note-ons waiting for their note-off, per (track, note, key)
    let mut open: HashMap<(u16, u32, u8), VecDeque<PlanNote>> = HashMap::new();
    let mut notes: Vec<Vec<PlanNote>> = vec![Vec::new(); song.tracks.len()];
    for e in &p.events {
        let ti = e.track as usize;
        let (Some(r), Some(tr)) = (p.routes.get(ti), song.tracks.get(ti)) else { continue };
        match e.kind {
            crate::playable::EventKind::NoteOn { key, vel } => {
                let effects: &[(String, String)] = tr.notes.get(e.note as usize).map(|n| &n.effects[..]).unwrap_or(&[]);
                // on another track's channel (or channel 10 for a swapped-in
                // drum) the track's volume goes into the velocity, as on the device
                let folded = r.shares_channel || e.dev_channel != r.channel;
                let gain = r.gain * p.volume_at(ti, e.tick);
                let vel = if folded { ((vel as f32 * gain).round() as i32).clamp(1, 127) as u8 } else { vel };
                let n = PlanNote { start: e.tick, end: e.tick, key: e.dev_key, vel, channel: e.dev_channel & 15, modulation: modulation_cc(effects, r.modulation), slide: slide_semis(effects), duty: duty_cc(effects) };
                open.entry((e.track, e.note, key)).or_default().push_back(n);
            }
            crate::playable::EventKind::NoteOff { key } => {
                if let Some(mut n) = open.get_mut(&(e.track, e.note, key)).and_then(|q| q.pop_front()) {
                    n.end = e.tick.max(n.start + 1);
                    notes[ti].push(n);
                }
            }
        }
    }
    for (ti, (r, tr)) in p.routes.iter().zip(&song.tracks).enumerate() {
        let (has_vol, has_pan) = p.has_lanes(ti);
        let (volume, pan) = if r.shares_channel {
            // the channel's volume and pan are its first track's
            (Vec::new(), Vec::new())
        } else {
            let volume = if has_vol { lane_steps(song.automation_points(ti, "volume"), |t| p.device_volume(ti, t)) } else { vec![(0, p.device_volume(ti, 0))] };
            let pan = if has_pan { lane_steps(song.automation_points(ti, "pan"), |t| pan_cc(p.pan_at(ti, t))) } else { vec![(0, pan_cc(r.pan))] };
            (volume, pan)
        };
        // section sound swaps: the swapped program at the section's start,
        // the track's own again at its end (a played song's section covers
        // all its repeat passes)
        let mut programs: Vec<(Tick, bool, u8, Option<u8>)> = Vec::new();
        for sec in &song.sections {
            for &(t, inst) in &sec.instruments {
                if t as usize != ti {
                    continue;
                }
                let (_, prog) = swap_route(&song, &p.defs, r, Some(inst));
                let Some(prog) = prog else { continue };
                // a SoundFont sound from another bank selects it, and the track's bank after
                let bank = song.instrument(inst).filter(|i| i.is_sf2()).and_then(|i| i.get("bank")).and_then(|b| b.parse::<u8>().ok()).filter(|b| *b < 128 && *b != r.bank);
                if prog == r.program && bank.is_none() {
                    continue;
                }
                let (lo, hi) = (song.tick_of_bar(sec.start_bar), song.tick_of_bar(sec.end_bar + 1));
                programs.push((lo, true, prog, bank));
                programs.push((hi, false, r.program, bank.map(|_| r.bank)));
            }
        }
        programs.sort_by_key(|p| (p.0, p.1));
        // one change per tick (the last: a section's start after the one
        // before it ends), and only when it changes the sound
        let mut merged: Vec<(Tick, u8, Option<u8>)> = Vec::new();
        let (mut cur_prog, mut cur_bank) = (r.program, r.bank);
        for (i, &(t, _, prog, bank)) in programs.iter().enumerate() {
            if programs.get(i + 1).is_some_and(|n| n.0 == t) {
                continue;
            }
            let bank_now = bank.unwrap_or(cur_bank);
            if prog == cur_prog && bank_now == cur_bank {
                continue;
            }
            merged.push((t, prog, (bank_now != cur_bank).then_some(bank_now)));
            (cur_prog, cur_bank) = (prog, bank_now);
        }
        let mut ns = std::mem::take(&mut notes[ti]);
        ns.sort_by_key(|n| (n.start, n.key));
        // the channel's sends are its first track's, as on the device
        let (reverb, chorus) = if r.shares_channel { (None, None) } else { score::midi::send_ccs(&song, tr) };
        tracks.push(TrackPlan {
            name: tr.name.clone(),
            channel: r.channel & 15,
            program: r.program,
            bank: r.bank,
            volume,
            pan,
            reverb,
            chorus,
            programs: merged,
            notes: ns,
        });
    }
    (song, ExportPlan { tracks })
}

/// The song as a Standard MIDI File, as the MIDI device output plays it.
pub fn export_midi(song: &Song) -> Result<Vec<u8>, MidiError> {
    let (played, plan) = plan(song);
    score::midi::export_midi_with(&played, &plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use score::midi::midly::{MetaMessage, MidiMessage, Smf, TrackEventKind};

    /// (tick, channel, status, data1, data2) of every channel message of a track.
    fn msgs(bytes: &[u8], track: usize) -> Vec<(u64, u8, u8, u8, u8)> {
        let smf = Smf::parse(bytes).unwrap();
        let mut tick = 0u64;
        let mut out = Vec::new();
        for ev in &smf.tracks[track] {
            tick += ev.delta.as_int() as u64;
            if let TrackEventKind::Midi { channel, message } = ev.kind {
                let ch = channel.as_int();
                let m = match message {
                    MidiMessage::NoteOn { key, vel } => (0x90, key.as_int(), vel.as_int()),
                    MidiMessage::NoteOff { key, .. } => (0x80, key.as_int(), 0),
                    MidiMessage::Controller { controller, value } => (0xB0, controller.as_int(), value.as_int()),
                    MidiMessage::ProgramChange { program } => (0xC0, program.as_int(), 0),
                    MidiMessage::PitchBend { bend } => (0xE0, 0, (bend.as_int() >> 7).clamp(-64, 63) as u8),
                    _ => continue,
                };
                out.push((tick, ch, m.0, m.1, m.2));
            }
        }
        out
    }

    const SWAP: &str = "# SCORE v2\ntempo: 120 bpm\nkey: G minor\n\n## INSTRUMENT 0 \"oboe\" sf2=gm program=68\n## INSTRUMENT 1 \"square\" chip=nes voice=pulse gm=80\n## INSTRUMENT 2 \"noise\" chip=nes voice=noise\n## INSTRUMENT 3 \"organ\" sf2=gm bank=8 program=19\n## SECTION A bars=2-2 repeat=2 inst=0:1\n## SECTION B bars=4-4 inst=0:2\n## SECTION C bars=5-5 inst=0:3\n\n## TRACK \"Lead\" channel=0 instrument=0 vol=80 pan=-30\n001:01.00 G4 1 v100\n002:01.00 A4 1 v100\n003:01.00 Bb4 1 v100\n004:01.00 C5 1 v100\n005:01.00 D5 1 v100 slide=+2\n006:01.00 G4 1 v100\n\n## TRACK \"Drums\" channel=9 vol=50\n001:01.00 Kick 1 v100\n## TRACK \"Drums 2\" channel=9 vol=50\n001:02.00 Snare 1 v100\n";

    #[test]
    fn the_sends_are_cc_91_and_93_on_the_tracks_channels() {
        let text = "# SCORE v2\ntempo: 120 bpm\n## INSTRUMENT 0 \"sq\" chip=nes voice=pulse\n## TRACK \"Lead\" channel=0 instrument=0 reverb=60 chorus=10\n001:01.00 C4 1 v100\n## TRACK \"Pad\" channel=1 program=89 reverb=30\n001:01.00 C4 1 v100\n";
        let bytes = export_midi(&score::parse_score(text).unwrap()).unwrap();
        let lead = msgs(&bytes, 1);
        assert!(lead.contains(&(0, 0, 0xB0, 91, 76)) && lead.contains(&(0, 0, 0xB0, 93, 13)), "{lead:?}");
        let pad = msgs(&bytes, 2);
        assert!(pad.contains(&(0, 1, 0xB0, 91, 38)) && pad.contains(&(0, 1, 0xB0, 93, 0)), "{pad:?}");
    }

    /// The export test of the brief: CC 7, CC 10, the key signature, a
    /// program change at a swapped section's start and end, and a pitch
    /// bend for a slide.
    #[test]
    fn the_export_plays_what_the_device_plays() {
        let song = score::parse_score(SWAP).unwrap();
        let bytes = export_midi(&song).unwrap();
        let smf = Smf::parse(&bytes).unwrap();
        assert!(smf.tracks[0].iter().any(|e| matches!(e.kind, TrackEventKind::Meta(MetaMessage::KeySignature(-2, true)))));
        let lead = msgs(&bytes, 1);
        let bar = |b: u64| (b - 1) * 4 * 960;
        assert!(lead.contains(&(0, 0, 0xB0, 7, 80)) && lead.contains(&(0, 0, 0xB0, 10, 44)), "{lead:?}");
        let progs: Vec<(u64, u8)> = lead.iter().filter(|m| m.2 == 0xC0).map(|m| (m.0, m.3)).collect();
        // bar 2 plays twice (bars 2-3 played), so the track's sound is back at bar 4;
        // the noise swap (played bar 5) keeps the channel's program; the organ swap at played bar 6
        assert_eq!(progs, vec![(0, 68), (bar(2), 80), (bar(4), 68), (bar(6), 19), (bar(7), 68)]);
        let banks: Vec<(u64, u8)> = lead.iter().filter(|m| m.2 == 0xB0 && m.3 == 0).map(|m| (m.0, m.4)).collect();
        assert_eq!(banks, vec![(bar(6), 8), (bar(7), 0)], "bank select for the organ and back");
        // the noise sound's note (written bar 4, played bar 5) goes to channel 10 with its volume in the velocity
        let on5: Vec<_> = lead.iter().filter(|m| m.2 == 0x90 && m.0 == bar(5)).collect();
        assert_eq!(on5.len(), 1);
        assert_eq!((on5[0].1, on5[0].4), (9, 80), "{on5:?}");
        assert!(lead.iter().any(|m| m.2 == 0xE0 && m.4 > 0), "the slide bends up");
        // the second drum track shares channel 10: no CC 7, its volume folded into velocity
        let d1 = msgs(&bytes, 2);
        let d2 = msgs(&bytes, 3);
        assert!(d1.contains(&(0, 9, 0xB0, 7, 50)), "{d1:?}");
        assert!(!d2.iter().any(|m| m.2 == 0xB0 && (m.3 == 7 || m.3 == 10)), "{d2:?}");
        assert!(d1.iter().any(|m| m.2 == 0x90 && m.4 == 100) && d2.iter().any(|m| m.2 == 0x90 && m.4 == 50));
    }

    /// A lane with a point at tick 0 sets the start level (times `vol=`, as on the device).
    #[test]
    fn a_lane_at_tick_zero_sets_the_start_level() {
        let text = "## TRACK \"a\" channel=0 vol=100 pan=50\n001:01.00 C4 1 v90\n## AUTOMATION track=0 param=volume\n001:01.00 60\n## AUTOMATION track=0 param=pan\n001:01.00 -100\n";
        let bytes = export_midi(&score::parse_score(text).unwrap()).unwrap();
        let m = msgs(&bytes, 1);
        let cc = |n: u8| m.iter().filter(|x| x.2 == 0xB0 && x.3 == n).map(|x| (x.0, x.4)).collect::<Vec<_>>();
        assert_eq!(cc(7), vec![(0, 60)]);
        assert_eq!(cc(10), vec![(0, 0)], "the lane wins over pan=");
    }
}
