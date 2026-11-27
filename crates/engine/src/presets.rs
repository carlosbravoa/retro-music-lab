//! New-song templates and per-chip demo songs built from the chip presets.

use chips::presets::templates;
use score::*;

fn instrument(id: u32, name: &str, params: &[(&str, &str)]) -> Instrument {
    Instrument { id, name: name.to_string(), params: params.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }
}

/// Lead, bass and drum instruments for a chip (or GM), with empty tracks.
pub fn new_song(preset: &str) -> Song {
    let mut song = Song { preset: preset.to_string(), key: Some("A minor".into()), ..Default::default() };
    if preset == "gm" {
        song.tracks.push(Track::new("Lead", 0, 80));
        song.tracks.push(Track::new("Bass", 1, 38));
        song.tracks.push(Track::new("Drums", 9, 0));
        return song;
    }
    let t = templates(preset);
    let pick = |needle: &str| t.iter().find(|(n, _)| n.to_lowercase().contains(needle)).map(|(n, p)| (*n, p.clone()));
    let lead = pick("lead").unwrap_or_else(|| t[0].clone());
    let bass = pick("bass").unwrap_or_else(|| lead.clone());
    let kit = pick("kit").unwrap_or_else(|| lead.clone());
    song.instruments.push(instrument(0, "lead", &lead.1));
    song.instruments.push(instrument(1, "bass", &bass.1));
    song.instruments.push(instrument(2, "drums", &kit.1));
    let mut lt = Track::new("Lead", 0, 80);
    lt.instrument = Some(0);
    let mut bt = Track::new("Bass", 1, 38);
    bt.instrument = Some(1);
    let mut dt = Track::new("Drums", 9, 0);
    dt.instrument = Some(2);
    song.tracks.extend([lt, bt, dt]);
    song
}

/// The reverb send a new General MIDI track starts with: (melodic, drums).
pub const START_REVERB: (u32, u32) = (20, 10);

/// Give a General MIDI track (no chip or sample sound) the little room new
/// GM songs start with ([`START_REVERB`]); chip tracks stay dry.
pub fn starting_room(song: &Song, track: &mut Track) {
    let gm = song.instrument_for_track(track).is_none_or(|i| i.chip().is_none() && !i.uses_samples());
    if gm && score::attr(&track.attrs, "reverb").is_none() {
        let v = if track.is_percussion() { START_REVERB.1 } else { START_REVERB.0 };
        score::set_attr(&mut track.attrs, "reverb", v.to_string());
    }
}

/// The song the start page and File > New make: [`new_song`], with a
/// little room on a General MIDI song's tracks (chip songs start dry).
pub fn start_song(preset: &str) -> Song {
    let mut song = new_song(preset);
    if preset == "gm" {
        let mut tracks = std::mem::take(&mut song.tracks);
        for t in &mut tracks {
            starting_room(&song, t);
        }
        song.tracks = tracks;
    }
    song
}

/// An 8-bar A-minor pattern on the chip's lead/bass/kit: enough to hear it.
pub fn demo_song(preset: &str) -> Song {
    let mut song = new_song(preset);
    let key = crate::theory::Key::parse("A minor").unwrap();
    song.title = format!("{} demo", chips::presets::chip_display_name(preset));
    song.tempos[0].bpm = 150.0;
    song.sections.push(Section { name: "A".into(), start_bar: 1, end_bar: 4, repeat: 1, ..Default::default() });
    song.sections.push(Section { name: "B".into(), start_bar: 5, end_bar: 8, repeat: 1, ..Default::default() });
    let q = PPQ as Tick; // one beat
    let e = q / 2;
    // chords: Am F C G, two bars each -> roots A2 F2 C3 G2
    let roots = [45u8, 41, 48, 43];
    let chord_tones: [[i8; 3]; 4] = [[0, 3, 7], [0, 4, 7], [0, 4, 7], [0, 4, 7]];
    let motif: [i8; 8] = [0, 7, 3, 7, 12, 7, 3, 0];
    for bar in 0..8u32 {
        let ci = (bar / 2) as usize % 4;
        let base = song.tick_of_bar(bar + 1);
        // bass: root eighths, octave bounce
        for i in 0..8u64 {
            let pitch = roots[ci] + if i % 2 == 1 { 12 } else { 0 };
            song.tracks[1].notes.push(Note::new(base + i * e, e - 20, pitch, if i % 2 == 0 { 110 } else { 90 }));
        }
        // lead: motif over chord tones, second half varied by bar
        for i in 0..8u64 {
            let deg = motif[i as usize];
            let tone = chord_tones[ci][(i as usize / 2) % 3];
            let raw = (roots[ci] as i32 + 24 + deg as i32 + if bar % 2 == 1 { tone as i32 - chord_tones[ci][0] as i32 } else { 0 }) as u8;
            let pitch = key.snap_scale(raw);
            let mut n = Note::new(base + i * e, if i == 7 { e } else { e * 3 / 4 }, pitch, 100 - (i % 2) as u8 * 15);
            if bar == 7 && i >= 4 {
                n.effects.push(("arp".into(), "0,4,7".into()));
            }
            song.tracks[0].notes.push(n);
        }
        // drums: kick 1 & 3, snare 2 & 4, hats eighths, fill at bar 8
        let d = &mut song.tracks[2].notes;
        for i in 0..8u64 {
            d.push(Note::new(base + i * e, e / 2, 42, if i % 2 == 0 { 80 } else { 55 }));
        }
        d.push(Note::new(base, e, 36, 120));
        d.push(Note::new(base + 2 * q, e, 36, 110));
        d.push(Note::new(base + q, e, 38, 110));
        d.push(Note::new(base + 3 * q, e, 38, 110));
        if bar == 3 || bar == 7 {
            for i in 0..4u64 {
                d.push(Note::new(base + 3 * q + i * (q / 4), q / 4, if i < 2 { 38 } else { 45 + i as u8 }, 100));
            }
        }
        if bar == 0 || bar == 4 {
            d.push(Note::new(base, q, 49, 100));
        }
    }
    song.sort_all();
    song
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_new_gm_song_starts_with_a_little_room_and_chip_songs_and_demos_dry() {
        let gm = start_song("gm");
        let sends: Vec<f32> = gm.tracks.iter().map(|t| t.reverb()).collect();
        assert_eq!(sends, vec![0.2, 0.2, 0.1], "melodic 20, drums 10");
        for chip in chips::presets::CHIPS {
            assert!(start_song(chip).tracks.iter().all(|t| t.attrs.is_empty()), "{chip}");
        }
        assert!(!score::has_sends(&demo_song("gm")), "the demos are unchanged");
    }

    #[test]
    fn demos_roundtrip() {
        for chip in chips::presets::CHIPS.iter().chain(["gm"].iter()) {
            let s = demo_song(chip);
            let text = write_score(&s);
            let back = parse_score(&text).unwrap();
            assert_eq!(back, s, "{chip}");
            assert_eq!(s.length_bars(), 8);
        }
    }
}
