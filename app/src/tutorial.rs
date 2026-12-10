//! Interactive tutorials: a small window that walks the user through one
//! feature at a time. Every step has a `done` check against the live app
//! state, so the step ticks itself off when the user actually did it.

use crate::theme::{self, ACCENT, OK, TEXT_DIM};
use crate::ui::RightTab;
use crate::App;
use egui::{Align2, RichText, Vec2};
use engine::theory::Key;
use score::{Note, Tick, Track, PPQ};

pub struct Step {
    pub title: &'static str,
    pub text: &'static str,
    /// Guide notes for this step: suggested notes on one track, drawn as
    /// dashed outlines in the roll and the grid until a real note matches
    /// each. Worked out from the song when the step starts.
    pub guide: Option<fn(&App) -> Option<Guide>>,
    /// A button the step offers (a new song, a demo) for when the open song
    /// does not suit it.
    pub offer: Option<Offer>,
    /// Runs once when the step becomes current (select a tab, note a baseline).
    pub prepare: fn(&mut App),
    pub done: fn(&App) -> bool,
}

/// Where a tutorial sits in the Learn list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Start,
    Write,
    Sound,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Start, Level::Write, Level::Sound];
    pub fn title(self) -> &'static str {
        match self {
            Level::Start => "Start here",
            Level::Write => "Write and arrange",
            Level::Sound => "Sound and mix",
        }
    }
}

/// Suggested notes on one track ("put these here"). View state only: never
/// in the song, the undo history, a save, an export or the audio.
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    pub track: usize,
    /// Written ticks, pitch (or drum) and length of each suggested note.
    pub notes: Vec<Note>,
}

/// A button a step shows next to its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    /// A new song for this chip (the start page's card), when there is no song.
    NewSong(&'static str),
    /// The demo song of this chip; `bare` drops its section marks so the
    /// tutorial can have them made by hand.
    Demo { chip: &'static str, bare: bool },
}

pub struct Tutorial {
    pub id: &'static str,
    pub title: &'static str,
    pub blurb: &'static str,
    pub minutes: u8,
    pub level: Level,
    /// Anchor of the matching section of `docs/manual.md`, linked from the
    /// last step.
    pub manual: &'static str,
    pub steps: Vec<Step>,
}

/// Where the manual lives online (the tutorials' last step links to it).
pub const MANUAL_URL: &str = "https://github.com/carlosbravoa/retro-music-lab/blob/main/docs/manual.md";

#[derive(Default)]
pub struct TutorialState {
    /// (tutorial index, step index)
    pub active: Option<(usize, usize)>,
    /// Numbers captured by `prepare` so `done` can detect a change.
    pub baseline: usize,
    pub baseline_str: String,
    /// The transport ran since the step started.
    pub played: bool,
    /// A piano key was pressed since the step started.
    pub keys_played: bool,
    /// An export dialog completed since the step started.
    pub exported: bool,
    pub completed: Vec<String>,
    /// The current step's guide notes (cleared when the step or the
    /// tutorial ends).
    pub guide: Option<Guide>,
}

// ------------------------------------------------------------------ helpers

fn drums(app: &App) -> Option<&Track> {
    app.doc.song().tracks.iter().find(|t| t.is_percussion())
}

fn selected(app: &App) -> Option<&Track> {
    app.selected.and_then(|i| app.doc.song().tracks.get(i))
}

fn drum_notes(app: &App) -> usize {
    drums(app).map(|t| t.notes.len()).unwrap_or(0)
}

fn selected_notes(app: &App) -> usize {
    selected(app).map(|t| t.notes.len()).unwrap_or(0)
}

fn undo_depth(app: &App) -> usize {
    app.doc.undo_labels().count()
}

/// Parameters of the selected track's instrument, as one string.
fn inst_sig(app: &App) -> String {
    let song = app.doc.song();
    selected(app)
        .and_then(|t| song.instrument_for_track(t))
        .map(|i| i.params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn nop(_: &mut App) {}
fn always(_: &App) -> bool {
    true
}
fn note_drums(app: &mut App) {
    app.tut.baseline = drum_notes(app);
}
fn note_selected(app: &mut App) {
    app.tut.baseline = selected_notes(app);
}
fn note_undo(app: &mut App) {
    app.tut.baseline = undo_depth(app);
}
fn note_inst(app: &mut App) {
    app.tut.baseline_str = inst_sig(app);
    app.uist.tab = Some(RightTab::Sound);
}
fn assist_tab(app: &mut App) {
    app.uist.tab = Some(RightTab::Assist);
}

fn drum_track(app: &App) -> Option<usize> {
    app.doc.song().tracks.iter().position(|t| t.is_percussion())
}

/// The melodic tracks in order.
fn melodic(app: &App) -> Vec<usize> {
    let song = app.doc.song();
    (0..song.tracks.len()).filter(|t| !song.track_is_drums(*t)).collect()
}

/// The bass: a melodic track named so, else the second melodic track.
fn bass_track(app: &App) -> Option<usize> {
    let song = app.doc.song();
    let m = melodic(app);
    m.iter().copied().find(|t| song.tracks[*t].name.to_lowercase().contains("bass")).or_else(|| m.get(1).copied())
}

/// The lead: a melodic track named so, else the first melodic track that is not the bass.
fn lead_track(app: &App) -> Option<usize> {
    let song = app.doc.song();
    let m = melodic(app);
    let bass = bass_track(app);
    m.iter().copied().find(|t| song.tracks[*t].name.to_lowercase().contains("lead")).or_else(|| m.iter().copied().find(|t| Some(*t) != bass))
}

/// A third melodic track (neither lead nor bass) for chords, if the song has one.
fn chord_track(app: &App) -> Option<usize> {
    let (lead, bass) = (lead_track(app), bass_track(app));
    melodic(app).into_iter().find(|t| Some(*t) != lead && Some(*t) != bass)
}

fn notes_of(app: &App, ti: Option<usize>) -> usize {
    ti.and_then(|t| app.doc.song().tracks.get(t)).map(|t| t.notes.len()).unwrap_or(0)
}

fn select(app: &mut App, ti: Option<usize>) {
    if let Some(t) = ti {
        if app.selected != Some(t) {
            app.selected = Some(t);
            app.roll.selection.clear();
            app.tracks_ui.scroll_to_selected = true;
        }
    }
}

/// The song's key, or A minor for a song without one.
fn song_key(app: &App) -> Key {
    app.key().unwrap_or(Key::parse("A minor").expect("A minor parses"))
}

/// Guide notes on track `ti` from (bar, beats into the bar, pitch, beats
/// long); positions go through the song's bar map.
fn guide_of(app: &App, ti: usize, spec: &[(u32, f32, u8, f32)]) -> Guide {
    let song = app.doc.song();
    let q = PPQ as f32;
    let notes = spec.iter().map(|&(bar, at, pitch, len)| Note::new(song.tick_of_bar(bar) + (at * q) as Tick, (len * q) as Tick, pitch, if song.track_is_drums(ti) { 100 } else { 96 })).collect();
    Guide { track: ti, notes }
}

/// Kick on beats 1 and 3, snare on 2 and 4, in `bars`.
fn kick_snare(app: &App, bars: std::ops::RangeInclusive<u32>) -> Option<Guide> {
    let ti = drum_track(app)?;
    let spec: Vec<(u32, f32, u8, f32)> = bars.flat_map(|b| [(b, 0.0, 36, 0.5), (b, 1.0, 38, 0.5), (b, 2.0, 36, 0.5), (b, 3.0, 38, 0.5)]).collect();
    Some(guide_of(app, ti, &spec))
}

/// The roots of i i VI VII (minor keys and modes with a minor third) or
/// I I IV V (the others), one per bar for bars 1 to 4, in the bass range
/// E2..D#3 (MIDI 40..51).
pub fn bass_roots(key: &Key) -> [u8; 4] {
    let minor = key.mode.is_minor();
    let degrees: [u8; 4] = if minor { [0, 0, 8, 10] } else { [0, 0, 5, 7] };
    degrees.map(|d| 40 + (key.tonic + d + 12 - 4) % 12)
}

fn bass_guide(app: &App) -> Option<Guide> {
    let ti = bass_track(app)?;
    let roots = bass_roots(&song_key(app));
    let song = app.doc.song();
    let spec: Vec<(u32, f32, u8, f32)> = (0..4u32)
        .map(|i| {
            let bar = i + 1;
            let beats = (song.tick_of_bar(bar + 1) - song.tick_of_bar(bar)) as f32 / PPQ as f32;
            (bar, 0.0, roots[i as usize], beats)
        })
        .collect();
    Some(guide_of(app, ti, &spec))
}

/// The four bars the jam loops.
fn loop_four_bars(app: &mut App) {
    if app.doc.song().tracks.is_empty() {
        return;
    }
    let hi = app.doc.song().tick_of_bar(5);
    app.loop_custom = Some((0, hi));
    app.apply_loop();
}

/// The current guide notes that a real note on their track matches, of how many.
fn guide_count(app: &App) -> (usize, usize) {
    match app.guide_marks() {
        Some((_, marks)) => (marks.iter().filter(|(_, m)| *m).count(), marks.len()),
        None => (0, 0),
    }
}

/// At least `n` of the guide notes are matched (and there are guide notes).
fn matched_at_least(app: &App, n: usize) -> bool {
    let (m, total) = guide_count(app);
    total > 0 && m >= n.min(total)
}

fn all_matched(app: &App) -> bool {
    let (m, total) = guide_count(app);
    total > 0 && m == total
}

/// Each track's value of a mixer control, as a list.
fn mix_values(app: &App, ctl: crate::mixer_ui::Ctl) -> Vec<f32> {
    app.doc.song().tracks.iter().map(|t| ctl.value(t).round()).collect()
}

fn mix_sig(app: &App, ctl: crate::mixer_ui::Ctl) -> String {
    mix_values(app, ctl).iter().map(|v| format!("{v}")).collect::<Vec<_>>().join(",")
}

/// How many tracks' `ctl` differs from the values noted in `baseline_str`.
fn mix_changed(app: &App, ctl: crate::mixer_ui::Ctl) -> usize {
    let before: Vec<f32> = app.tut.baseline_str.split(',').filter_map(|v| v.parse().ok()).collect();
    mix_values(app, ctl).iter().enumerate().filter(|(i, v)| before.get(*i).map(|b| (*b - **v).abs() >= 1.0).unwrap_or(true)).count()
}

fn room_sig(app: &App) -> String {
    let s = app.doc.song();
    format!("{}/{:.2}", score::reverb_type(s).name(), score::reverb_time(s))
}

// ---------------------------------------------------------------- content

pub fn tutorials() -> Vec<Tutorial> {
    vec![
        Tutorial {
            id: "first-beat",
            title: "Your first beat",
            blurb: "Drums from a pattern, by hand and live; loop, fill, save.",
            minutes: 5,
            level: Level::Start,
            manual: "writing-drums-and-notes",
            steps: vec![
                Step {
                    title: "Start a song",
                    text: "Pick a chip on the start page (NES is a good first choice). Every new song comes with three tracks: Lead, Bass and Drums, each with a sound that fits the chip.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| !a.doc.song().tracks.is_empty(),
                },
                Step {
                    title: "Select the Drums track",
                    text: "In the Tracks list on the left, click Drums. The selected track is the one you play with the keyboard and record into; the button under its name shows its kit and opens the sound picker. The keyboard at the bottom now plays drums: tap Z for the kick, X for the snare.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| selected(a).map(|t| t.is_percussion()).unwrap_or(false),
                },
                Step {
                    title: "Hear the tempo",
                    text: "Turn on Click in the transport bar, then press Space to play. The metronome ticks at the song tempo; drag the bpm box to change it. Press Space again to stop.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.metronome && a.tut.played,
                },
                Step {
                    title: "Write a drum pattern",
                    text: "Open the Assist tab on the right. Under Drums pick a style (rock to start), make sure Bars says 1 to 4, and click Write pattern. Kick, snare and hi-hats appear in the roll; the names are on the left edge.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        assist_tab(a);
                        a.assist.bars = (1, 4);
                        note_drums(a);
                    },
                    done: |a| drum_notes(a) >= a.tut.baseline + 12,
                },
                Step {
                    title: "Loop it",
                    text: "Turn on Loop (Ctrl+L) and press Space. The four bars repeat so you can listen while you change things. Leave it looping if you like.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.looping && a.tut.played,
                },
                Step {
                    title: "Add a hit by hand",
                    text: "Click an empty spot in the roll to add a note on the grid: the row is the drum, the column the time. Add an open hi-hat (HiHatO) on the last eighth of bar 4: the dashed outline is a guide note, click inside it. Drag a note to move it, drag its right edge to stretch it, Delete removes it.",
                    guide: Some(|a| Some(guide_of(a, drum_track(a)?, &[(4, 3.5, 46, 0.5)]))),
                    offer: None,
                    prepare: note_drums,
                    done: |a| drum_notes(a) > a.tut.baseline,
                },
                Step {
                    title: "Fill before the repeat",
                    text: "Press End to put the playhead in the last bar, then in the Assist tab click Fill in: it writes a one-bar drum fill in the playhead's bar so the loop leads back into itself. Click again to try the next variant; Ctrl+Z undoes any of them.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        assist_tab(a);
                        note_undo(a);
                    },
                    // the fill goes in the playhead's bar, wherever that is
                    done: |a| undo_depth(a) > a.tut.baseline && a.doc.undo_labels().next().map(|l| l.starts_with("fill in")).unwrap_or(false),
                },
                Step {
                    title: "Play hi-hats live",
                    text: "With Loop on, press the red ● (Ctrl+R). After one bar of count-in, tap G (closed hat) on every eighth, or J for the open hat; Z is the kick and X the snare. Each key on the keyboard at the bottom shows its drum; grey keys have no sound in this kit. Every pass over the loop adds what you played. Press ● again to stop.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        a.keymap.octave = 0;
                        note_drums(a);
                    },
                    done: |a| !a.recording && drum_notes(a) > a.tut.baseline,
                },
                Step {
                    title: "Save",
                    text: "Press Ctrl+S and choose a name. Songs are .score files: plain text you can read, edit by hand or hand to a coding agent. That is a beat; next, record a melody over it.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.doc.path.is_some() && !a.doc.dirty,
                },
            ],
        },
        Tutorial {
            id: "melody",
            title: "Record a melody",
            blurb: "Play in key, record, quantize, edit notes.",
            minutes: 5,
            level: Level::Start,
            manual: "recording",
            steps: vec![
                Step {
                    title: "Select the Lead track",
                    text: "Open or start a song and click Lead in the Tracks list. A melodic track is what you need for this tutorial.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| selected(a).map(|t| !t.is_percussion()).unwrap_or(false),
                },
                Step {
                    title: "Play the keys",
                    text: "The computer keyboard is a piano: Z to M is one octave, Q to P the octave above, sharps on the row above each. The strip at the bottom shows which key is which. Press a few keys to hear the lead sound.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.keymap.octave = 0,
                    done: |a| a.tut.keys_played,
                },
                Step {
                    title: "Stay in key",
                    text: "Turn on Snap key in the transport bar (Ctrl+K). The song key is shown next to it. What you hear is always the key you press; Snap key acts on what is written: a note you click in the roll or step in lands on the nearest note of the key, and a recording moves into the key when you stop it, the moved notes outlined for a few seconds (Ctrl+Z gives back what you played). Snap time, on by default, does the same for timing. Chord (Ctrl+H) goes further: one key plays a whole chord.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.snap_key,
                },
                Step {
                    title: "Record",
                    text: "Turn Loop off (Ctrl+L) so the song can grow, press ● and play a short melody after the count-in. Press ● again to stop; the notes land in the Lead track, moved onto the grid (and into the key with Snap key on) right after you stop.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        a.looping = false;
                        a.apply_loop();
                        note_selected(a);
                    },
                    done: |a| !a.recording && selected_notes(a) > a.tut.baseline,
                },
                Step {
                    title: "Tidy the timing",
                    text: "Open the Assist tab and click Quantize under Timing. Every note of the selected track moves onto the grid chosen in the transport bar (Grid 1/16), the same as Snap time does to a recording, for notes written with it off or before. Humanize does the opposite, Strict makes it sound like a real game soundtrack. Ctrl+Z if it was better before.",
                    guide: None,
                    offer: None,
                    prepare: assist_tab,
                    done: |a| {
                        let q = a.quant.ticks().max(1);
                        selected(a).map(|t| !t.notes.is_empty() && t.notes.iter().all(|n| n.start % q == 0)).unwrap_or(false)
                    },
                },
                Step {
                    title: "Edit in the roll",
                    text: "Drag a note up or down to change its pitch, its right edge to change its length. Drag a box on empty space (or Ctrl+click) to select several, then drag one of them to move them all; Ctrl+C and Ctrl+V copy and paste, Ctrl+D duplicates, Delete removes. Right-click a note for chip effects. Change at least one note.",
                    guide: None,
                    offer: None,
                    prepare: note_undo,
                    done: |a| undo_depth(a) > a.tut.baseline,
                },
                Step {
                    title: "Done",
                    text: "You can also enter notes without playing: Step (Ctrl+E) writes a note at the playhead for each key you press and advances by the grid. Next: Bass and chords with Assist.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: always,
                },
            ],
        },
        Tutorial {
            id: "jam",
            title: "Build a jam loop",
            blurb: "Drums, then bass, by hand from guide notes; then play leads over the loop.",
            minutes: 10,
            level: Level::Start,
            manual: "recording",
            steps: vec![
                Step {
                    title: "Set the stage",
                    text: "You need a song with Lead, Bass and Drums: every new song has them (pick a chip on the start page, or use the button below). The tutorial loops bars 1 to 4. Turn on Loop (Ctrl+L) and Click (Ctrl+M) in the transport bar. A song you already have works too: the suggestions follow its key.",
                    guide: None,
                    offer: Some(Offer::NewSong("nes")),
                    prepare: loop_four_bars,
                    done: |a| drum_track(a).is_some() && bass_track(a).is_some() && a.looping && a.metronome,
                },
                Step {
                    title: "Kick and snare by hand",
                    text: "The Drums track is selected. The dashed outlines in bar 1 are guide notes: a kick (Kick row) on beats 1 and 3, a snare on 2 and 4. Click inside each to add it; press Space to hear the loop while you work. Clicking anywhere else adds a note there as usual. \"Fill it in for me\" adds them all.",
                    guide: Some(|a| kick_snare(a, 1..=1)),
                    offer: None,
                    prepare: |a| {
                        loop_four_bars(a);
                        select(a, drum_track(a));
                    },
                    done: all_matched,
                },
                Step {
                    title: "Copy the bar",
                    text: "Right-click an empty spot in bar 1 and choose Select all in this bar, then press Ctrl+D three times: each press copies the selection one bar later, so bars 2, 3 and 4 get the beat. (Ctrl+C, then right-click in bar 2 and Paste here, does the same one bar at a time.)",
                    guide: Some(|a| kick_snare(a, 2..=4)),
                    offer: None,
                    prepare: |a| select(a, drum_track(a)),
                    done: all_matched,
                },
                Step {
                    title: "Hats live",
                    text: "Now play instead of clicking. With Loop on, press the red ● (Ctrl+R); after a bar of count-in tap G (closed hat) on every eighth, as the outlines show. Every pass over the loop adds what you played. Press ● again to stop: the hits move onto the grid. About half of the eighths is plenty.",
                    guide: Some(|a| {
                        let ti = drum_track(a)?;
                        let spec: Vec<(u32, f32, u8, f32)> = (1..=4u32).flat_map(|b| (0..8).map(move |k| (b, k as f32 * 0.5, 42, 0.5))).collect();
                        Some(guide_of(a, ti, &spec))
                    }),
                    offer: None,
                    prepare: |a| {
                        a.keymap.octave = 0;
                        select(a, drum_track(a));
                        loop_four_bars(a);
                    },
                    done: |a| !a.recording && matched_at_least(a, 16),
                },
                Step {
                    title: "Fix a pass",
                    text: "A pass you do not like: Ctrl+Z takes it back (each pass is one undo step), so record again. What stays can be tightened: in the Assist tab click Quantize (every note of the selected track onto the Grid) or Strict (quantized, four velocity levels, the chip way).",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        select(a, drum_track(a));
                        assist_tab(a);
                        a.tut.baseline = a.doc.revision as usize;
                    },
                    done: |a| a.doc.revision as usize > a.tut.baseline && a.doc.undo_labels().next().map(|l| l.starts_with("quantize") || l.starts_with("strict")).unwrap_or(false),
                },
                Step {
                    title: "Bass",
                    text: "The Bass track is selected. Its guide notes are one long root per bar, the chords i, i, VI, VII of the song's key (I, I, IV, V in a major key): A, A, F, G in A minor. Click inside each outline: the note gets the outline's length, a whole bar. Then add notes of your own between them: octave jumps and passing notes make a bass line.",
                    guide: Some(bass_guide),
                    offer: None,
                    prepare: |a| {
                        select(a, bass_track(a));
                        loop_four_bars(a);
                    },
                    done: all_matched,
                },
                Step {
                    title: "Chords (optional)",
                    text: "Turn on Chord (Ctrl+H): one key plays a triad of the key. Play one chord per bar over the loop, following the bass: the root key of each bar. New songs have no spare melodic track, so this plays on the Lead without recording; a song with a third melodic track has it selected here, and ● would record the chords. Skip this step if you like.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        let t = chord_track(a).or_else(|| lead_track(a));
                        select(a, t);
                        a.keymap.octave = 0;
                    },
                    done: |a| a.chord_mode && a.tut.keys_played,
                },
                Step {
                    title: "Jam",
                    text: "The Lead is selected. Turn Chord off and Snap key on (Ctrl+K), press Space and play over the loop: Z to M and Q to P are the keys, every key sounds as itself. Nothing is recorded; just find a few notes you like.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        select(a, lead_track(a));
                        a.keymap.octave = 0;
                    },
                    done: |a| a.tut.played && a.tut.keys_played,
                },
                Step {
                    title: "Keep a take",
                    text: "Press ● (Ctrl+R) and play a lead over the loop; each pass adds to the take. Press ● again to stop. A bad pass? Ctrl+Z takes back the last one.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        select(a, lead_track(a));
                        a.tut.baseline = notes_of(a, lead_track(a));
                    },
                    done: |a| !a.recording && notes_of(a, lead_track(a)) > a.tut.baseline,
                },
                Step {
                    title: "Save it",
                    text: "Press Ctrl+S and choose a name. That is a jam loop built by hand. Next: Arrange and export turns a loop into a song, and Mix and space balances it and adds reverb.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.doc.path.is_some() && !a.doc.dirty,
                },
            ],
        },
        Tutorial {
            id: "accompany",
            title: "Bass and chords with Assist",
            blurb: "A chord progression becomes bass and comp tracks; harmony checks.",
            minutes: 4,
            level: Level::Write,
            manual: "assist",
            steps: vec![
                Step {
                    title: "Write a progression",
                    text: "Open the Assist tab. In the Accompaniment box type chords such as Am F C G, or roman numerals in the song key such as i VI III VII (use | to put two chords in one bar). Set Bars 1 to 8 and click Generate bass + comp.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        assist_tab(a);
                        a.assist.bars = (1, 8);
                    },
                    done: |a| a.doc.song().tracks.iter().any(|t| t.name.to_lowercase().contains("comp") && !t.notes.is_empty()),
                },
                Step {
                    title: "Listen",
                    text: "Turn on Loop and press Space. Bass follows the chord roots, Comp plays the chords in the chip's way (an arpeggio on a chip with few voices).",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.tut.played,
                },
                Step {
                    title: "Change the feel",
                    text: "Pick another bass style (walking, octaves) or comp style (arp16, stabs, pad) and click Generate bass + comp again; the two tracks are rewritten for the same bars.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline_str = format!("{}/{}", a.assist.bass_style, a.assist.comp_style),
                    done: |a| format!("{}/{}", a.assist.bass_style, a.assist.comp_style) != a.tut.baseline_str,
                },
                Step {
                    title: "Check the harmony",
                    text: "Under Harmony click Detect key. Retro Music Lab names the key (a song that has one keeps it unless you click Use), labels the chord of every bar above the roll and outlines notes that are outside the key. Snap strong beats moves notes on beats 1 and 3 of the selected track onto chord tones.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.assist.harmony.is_some(),
                },
                Step {
                    title: "Done",
                    text: "The Vary menu in the Sections strip makes variations of any track or section: transpose, diatonic steps, octave, invert, thin, retrograde, accents. Counter-line writes a second melody that answers the first.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: always,
                },
            ],
        },
        Tutorial {
            id: "arrange",
            title: "Arrange and export",
            blurb: "Sections, copies, variations, MIDI and WAV export.",
            minutes: 4,
            level: Level::Write,
            manual: "arranging",
            steps: vec![
                Step {
                    title: "Mark a section",
                    text: "In the Sections strip above the roll, type a name such as A and click + section. It covers the bar range shown in the Assist tab (set Bars 1 to 4 first if you want a shorter one). Sections label the roll and can be looped, moved and varied as a block.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline = a.doc.song().sections.len(),
                    done: |a| a.doc.song().sections.len() > a.tut.baseline,
                },
                Step {
                    title: "Duplicate it",
                    text: "Click the section name, then Dup. The bars of every track are copied right after the section and later material moves to the right. The < > after bars move a section's bars earlier or later. To hear a section again later without copying it, use Play again: the Order row under the sections lists what plays when.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline = a.doc.song().length_bars() as usize,
                    done: |a| a.doc.song().length_bars() as usize > a.tut.baseline,
                },
                Step {
                    title: "Make the copy different",
                    text: "Select the new section, select the Lead track, open Vary and pick a variation, for example an octave up or thin. Ctrl+Z undoes it if it does not work.",
                    guide: None,
                    offer: None,
                    prepare: note_undo,
                    done: |a| undo_depth(a) > a.tut.baseline,
                },
                Step {
                    title: "Export",
                    text: "File > Export > MIDI file… writes a standard MIDI file for other programs or a hardware synth; File > Export > Audio renders the sound (FLAC, WAV and, on the desktop, MP3 and OGG). The .score file stays the master copy.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.tut.exported,
                },
                Step {
                    title: "Done",
                    text: "With the app running, a coding agent can edit the same song through its MCP server (Help > About shows the address). Have fun.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: always,
                },
            ],
        },
        Tutorial {
            id: "form",
            title: "Song form",
            blurb: "Verse and chorus, a play order, a lifted last chorus, a key per section.",
            minutes: 8,
            level: Level::Write,
            manual: "the-play-order",
            steps: vec![
                Step {
                    title: "Eight bars to work with",
                    text: "Song form works on a song of at least 8 bars. Use yours, or open the NES demo below (8 bars, without its section marks, so you can make them).",
                    guide: None,
                    offer: Some(Offer::Demo { chip: "nes", bare: true }),
                    prepare: nop,
                    done: |a| a.doc.song().length_bars() >= 8,
                },
                Step {
                    title: "Verse and chorus",
                    text: "In the Sections strip above the roll, type Verse in the name box and click + section: it covers the Bars of the Assist tab, 1 to 4. Then set Bars to 5 to 8, type Chorus and click + section again.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        assist_tab(a);
                        a.assist.bars = (1, 4);
                    },
                    done: |a| a.doc.song().sections.len() >= 2,
                },
                Step {
                    title: "A play order",
                    text: "Click the Verse chip in the Sections strip and then Play again: an Order row appears under the strip, Verse Chorus Verse. The notes do not move; the order only says what plays when. Click Chorus, then Play again: Verse Chorus Verse Chorus.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.doc.song().play.len() >= 4,
                },
                Step {
                    title: "The last chorus twice",
                    text: "Click the last Chorus in the Order row: its menu opens. Click + next to Times so it reads x2. Ending on a repeated chorus is the oldest trick in pop.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.doc.song().play.last().map(|e| e.times >= 2).unwrap_or(false),
                },
                Step {
                    title: "Lift it",
                    text: "In the same menu click +1 next to Transpose twice: the last chorus plays two semitones up (the written notes stay as they are; the roll draws that pass transposed). Drum tracks are never transposed.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.doc.song().play.last().map(|e| e.transpose > 0).unwrap_or(false),
                },
                Step {
                    title: "A key of its own",
                    text: "Click the Chorus chip in the Sections strip, then Key…: pick a key for the chorus, for example C major (the relative major of A minor). The shaded rows of the roll change in the chorus bars and the chip shows the key. This names the key its notes are written in, for Snap key, the checker and the pads; Modulate in the same menu rewrites the notes into another key.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.doc.song().sections.iter().any(|s| s.key.is_some()),
                },
                Step {
                    title: "Play it through",
                    text: "Click a section chip again to drop its loop, press Home and Space. The transport shows which section plays and which pass: Verse, Chorus, Verse, then Chorus 1/2 +2 and Chorus 2/2 +2. The roll's bar ruler is the song as it plays.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.tut.played,
                },
                Step {
                    title: "Unroll, if you need it",
                    text: "Unroll (Sections strip, with a section selected) writes the song out as it plays: the order and the repeats become real bars you can change one by one. It is optional: a play order exports to MIDI and audio as it plays without it, and it keeps the song short to edit.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: always,
                },
            ],
        },
        Tutorial {
            id: "sound",
            title: "Shape a sound",
            blurb: "Templates, envelope, waveform, vibrato, your preset library.",
            minutes: 4,
            level: Level::Sound,
            manual: "sounds",
            steps: vec![
                Step {
                    title: "Pick a melodic track",
                    text: "Click Lead (or any non-drum track) in the Tracks list, then open the Sound tab on the right. Everything on it changes the sound of the selected track.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.uist.tab = Some(RightTab::Sound),
                    done: |a| a.tab() == RightTab::Sound && selected(a).map(|t| !t.is_percussion()).unwrap_or(false),
                },
                Step {
                    title: "Try a template",
                    text: "Click the sound button under the track's name (or Change sound… at the top of the Sound tab). Under Chips, click a template for the chip, for example Pluck or Arp chord, then Audition to hear it and Use to put it on the track; play a few keys.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline = a.doc.song().instruments.len(),
                    done: |a| a.doc.song().instruments.len() > a.tut.baseline,
                },
                Step {
                    title: "Envelope",
                    text: "Drag the Attack, Decay, Sustain and Release sliders and watch the curve. Attack is how fast the note starts, Decay how fast it falls to the Sustain level, Release how long it rings after the key is up. Audition plays a note with the current settings.",
                    guide: None,
                    offer: None,
                    prepare: note_inst,
                    done: |a| inst_sig(a) != a.tut.baseline_str,
                },
                Step {
                    title: "Timbre",
                    text: "Change what the chip is actually doing: Duty on NES and Game Boy (12 is thin, 50 is hollow), the waveform and pulse width on the C64, the distortion on POKEY. Vibrato with rate 5 to 6 Hz and a small depth makes a lead sing.",
                    guide: None,
                    offer: None,
                    prepare: note_inst,
                    done: |a| inst_sig(a) != a.tut.baseline_str,
                },
                Step {
                    title: "Save it as a preset",
                    text: "Give the instrument a name in the name box and click Save preset. It goes to your library and appears in the sound picker under My presets in every song. File > Save as template keeps a whole set of instruments and tracks.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline = crate::library::list_presets().len(),
                    done: |a| crate::library::list_presets().len() > a.tut.baseline,
                },
            ],
        },
        Tutorial {
            id: "mix",
            title: "Mix and space",
            blurb: "Faders, pan, reverb, the master level; export the mix.",
            minutes: 6,
            level: Level::Sound,
            manual: "the-mixer",
            steps: vec![
                Step {
                    title: "A song to mix",
                    text: "Any song with two or more tracks will do. Reverb shows best on SoundFont (General MIDI) sounds: the button opens the General MIDI demo (a song with unsaved changes is kept as an autosave, as with any demo). Chip tracks take reverb too.",
                    guide: None,
                    offer: Some(Offer::Demo { chip: "gm", bare: false }),
                    prepare: nop,
                    done: |a| a.doc.song().tracks.len() >= 2,
                },
                Step {
                    title: "Open the mixer",
                    text: "View > Mixer opens the Mixer tab above the piano (or click Mixer in the tab row there). Each track has a strip: its meter and volume fader, pan, Reverb and Chorus sends, M (mute) and S (solo). The master strip is at the right.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.uist.dock_showing(crate::dock::Tab::Mixer),
                },
                Step {
                    title: "Balance",
                    text: "Press Space (with Loop on, Ctrl+L, it keeps going) and move two tracks' faders: bring the lead forward, push the drums back a little. Watch the meters. A double-click puts a fader back to 100.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline_str = mix_sig(a, crate::mixer_ui::Ctl::Vol),
                    done: |a| a.tut.played && mix_changed(a, crate::mixer_ui::Ctl::Vol) >= 2,
                },
                Step {
                    title: "Pan them apart",
                    text: "Drag one track's pan to the left and another's to the right: two parts that sat on top of each other now have room. Keep the bass and the kick in the middle.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline_str = mix_sig(a, crate::mixer_ui::Ctl::Pan),
                    done: |a| {
                        let p = mix_values(a, crate::mixer_ui::Ctl::Pan);
                        mix_changed(a, crate::mixer_ui::Ctl::Pan) >= 2 && p.iter().any(|v| *v < 0.0) && p.iter().any(|v| *v > 0.0)
                    },
                },
                Step {
                    title: "Some space",
                    text: "Raise one track's Reverb send (30 to 50 suits a lead or a pad) and listen to the notes ring on after they stop. Every track sends to the song's one reverb, chip tracks too; Chorus widens a sound the same way.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline_str = mix_sig(a, crate::mixer_ui::Ctl::Reverb),
                    done: |a| {
                        let before: Vec<f32> = a.tut.baseline_str.split(',').filter_map(|v| v.parse().ok()).collect();
                        mix_values(a, crate::mixer_ui::Ctl::Reverb).iter().enumerate().any(|(i, v)| *v > before.get(i).copied().unwrap_or(0.0))
                    },
                },
                Step {
                    title: "Pick the room",
                    text: "The Song tab on the right has the reverb: Reverb room (room, hall or plate) and its decay in seconds. A hall suits slow music; a short room keeps fast music clear.",
                    guide: None,
                    offer: None,
                    prepare: |a| {
                        a.uist.tab = Some(RightTab::Song);
                        a.tut.baseline_str = room_sig(a);
                    },
                    done: |a| room_sig(a) != a.tut.baseline_str,
                },
                Step {
                    title: "The master",
                    text: "The master strip (and master % in the Song tab) sets the whole song's level; its meter shows the output, and a limiter catches the peaks. File > Export > Normalise audio exports (on by default) scales an export so its loudest moment is at -1 dB, so a quiet mix still exports at full level. Move the master once.",
                    guide: None,
                    offer: None,
                    prepare: |a| a.tut.baseline_str = format!("{}", score::master_percent(a.doc.song()).round()),
                    done: |a| format!("{}", score::master_percent(a.doc.song()).round()) != a.tut.baseline_str,
                },
                Step {
                    title: "Export the mix",
                    text: "File > Export > Audio… renders the song with its mix and reverb tail: the file name's extension picks FLAC (lossless), MP3, OGG or WAV. The status line says the length, the peak and how much Normalise added.",
                    guide: None,
                    offer: None,
                    prepare: nop,
                    done: |a| a.tut.exported,
                },
            ],
        },
    ]
}

/// A step's text on a touch screen, where it differs: the pads and the
/// on-screen piano instead of the PC keyboard, buttons instead of shortcuts.
pub fn touch_text(tutorial: &str, step: usize) -> Option<&'static str> {
    Some(match (tutorial, step) {
        ("first-beat", 1) => "In the Tracks list on the left, tap Drums. The selected track is the one you play and record into; the button under its name shows its kit (tap it to pick another). The pads above the piano play drums (Kick, Snare and the hats are on the bottom rows); the piano plays them too.",
        ("first-beat", 2) => "Turn on Click in the transport bar, then tap ▶. The metronome ticks at the song tempo; drag the bpm box to change it. Tap ■ to stop.",
        ("first-beat", 4) => "Turn on Loop and tap ▶. The four bars repeat so you can listen while you change things. Leave it looping if you like.",
        ("first-beat", 5) => "Tap an empty spot in the roll to add a note on the grid: the row is the drum, the column the time. Add an open hi-hat (HiHatO) on the last eighth of bar 4: the dashed outline is a guide note, tap inside it. Drag a note to move it, drag its right edge to stretch it; long-press it for Delete.",
        ("first-beat", 7) => "With Loop on, tap the red ●. After one bar of count-in, tap the closed hat pad on every eighth, with the Kick and Snare pads if you like; several fingers work at once. Every pass over the loop adds what you played. Tap ● again to stop.",
        ("first-beat", 8) => "Tap File > Save and choose a name. Songs are .score files: plain text you can read, edit by hand or hand to a coding agent. That is a beat; next, record a melody over it.",
        ("sound", 1) => "Tap the sound button under the track's name (or Change sound… at the top of the Sound tab). Under Chips, tap a template for the chip, for example Pluck or Arp chord: it plays at once. Tap Use to put it on the track, then play a few keys.",
        ("melody", 1) => "The strip at the bottom is a piano: tap keys to hear the lead sound, slide to glide, use several fingers for chords. ◀ ▶ at its ends move an octave.",
        ("melody", 2) => "Turn on Snap key in the transport bar. The song key is shown next to it; a note you tap in the roll or step in lands on the nearest note of the key, and a recording moves into the key when you stop it. The pads' Scale bank plays only notes of that key. Chord goes further: one key plays a whole chord.",
        ("melody", 3) => "Turn Loop off so the song can grow, tap ● and play a short melody on the piano after the count-in. Tap ● again to stop; the notes land in the Lead track.",
        ("jam", 0) => "You need a song with Lead, Bass and Drums: every new song has them (pick a chip on the start page, or use the button below). The tutorial loops bars 1 to 4. Turn on Loop and Click in the transport bar. A song you already have works too: the suggestions follow its key.",
        ("jam", 1) => "The Drums track is selected. The dashed outlines in bar 1 are guide notes: a kick (Kick row) on beats 1 and 3, a snare on 2 and 4. Tap inside each to add it; tap ▶ to hear the loop while you work. Tapping anywhere else adds a note there as usual. \"Fill it in for me\" adds them all.",
        ("jam", 2) => "Long-press an empty spot in bar 1 and choose Select all in this bar; long-press one of the notes and choose Copy; then long-press an empty spot in bar 2 and choose Paste here. Do the same for bars 3 and 4 (the copy stays on the clipboard).",
        ("jam", 3) => "Now play instead of tapping. With Loop on, tap the red ●; after a bar of count-in tap the closed hat pad (or its key on the piano) on every eighth, as the outlines show. Every pass over the loop adds what you played. Tap ● again to stop: the hits move onto the grid. About half of the eighths is plenty.",
        ("jam", 4) => "A pass you do not like: ↶ takes it back (each pass is one undo step), so record again. What stays can be tightened: in the Assist tab tap Quantize (every note of the selected track onto the Grid) or Strict (quantized, four velocity levels, the chip way).",
        ("jam", 6) => "Turn on Chord in the transport bar: one key plays a triad of the key. Play one chord per bar over the loop, following the bass: the root key of each bar. New songs have no spare melodic track, so this plays on the Lead without recording; a song with a third melodic track has it selected here, and ● would record the chords. Skip this step if you like.",
        ("jam", 7) => "The Lead is selected. Turn Chord off and Snap key on, tap ▶ and play the piano over the loop; the pads' Scale bank plays only notes of the key. Nothing is recorded; just find a few notes you like.",
        ("jam", 8) => "Tap ● and play a lead over the loop; each pass adds to the take. Tap ● again to stop. A bad pass? ↶ takes back the last one.",
        ("jam", 9) => "Tap File > Save and choose a name. That is a jam loop built by hand. Next: Arrange and export turns a loop into a song, and Mix and space balances it and adds reverb.",
        ("form", 3) => "Tap the last Chorus in the Order row: its menu opens. Tap + next to Times so it reads x2. Ending on a repeated chorus is the oldest trick in pop.",
        ("form", 6) => "Tap a section chip again to drop its loop, tap ◀◀ and ▶. The transport shows which section plays and which pass: Verse, Chorus, Verse, then Chorus 1/2 +2 and Chorus 2/2 +2. The roll's bar ruler is the song as it plays.",
        ("mix", 1) => "View > Mixer opens the Mixer tab above the piano (or tap Mixer in the tab row there). Each track has a strip: its meter and volume fader, pan, Reverb and Chorus sends, M (mute) and S (solo). The master strip is at the right.",
        ("mix", 2) => "Tap ▶ (with Loop on it keeps going) and move two tracks' faders: bring the lead forward, push the drums back a little. Watch the meters. A double-tap puts a fader back to 100.",
        ("mix", 7) => "File > Export > Audio… renders the song with its mix and reverb tail; the file browser has a button per format, FLAC (lossless) or WAV. The status line says the length, the peak and how much Normalise added.",
        _ => return None,
    })
}

/// The text a step shows on this device.
fn step_text(tutorial: &str, step: usize, s: &Step) -> &'static str {
    if crate::platform::touch_first() {
        touch_text(tutorial, step).unwrap_or(s.text)
    } else {
        s.text
    }
}

// ------------------------------------------------------------ guide notes

/// A real note `n` matches guide note `g`: the same pitch, its start within
/// half a grid step of the guide's.
pub fn guide_matches(n: &Note, g: &Note, grid: Tick) -> bool {
    n.pitch == g.pitch && n.start.abs_diff(g.start) * 2 <= grid.max(1)
}

// ------------------------------------------------------------- the list

/// Indices of the tutorials in list order: by level, then as written.
pub fn list_order() -> Vec<usize> {
    let tuts = tutorials();
    Level::ALL.iter().flat_map(|l| tuts.iter().enumerate().filter(move |(_, t)| t.level == *l).map(|(i, _)| i).collect::<Vec<_>>()).collect()
}

/// The tutorial to suggest: the first unfinished one in list order.
pub fn suggested(completed: &[String]) -> Option<usize> {
    let tuts = tutorials();
    list_order().into_iter().find(|i| !completed.iter().any(|c| c == tuts[*i].id))
}

/// What to offer after tutorial `index`: the next unfinished one in its
/// group, else the first unfinished one in list order.
pub fn next_after(completed: &[String], index: usize) -> Option<usize> {
    let tuts = tutorials();
    let level = tuts.get(index)?.level;
    let order = list_order();
    let pos = order.iter().position(|i| *i == index)?;
    let open = |i: &usize| *i != index && !completed.iter().any(|c| c == tuts[*i].id);
    order[pos + 1..].iter().copied().find(|i| tuts[*i].level == level && open(i)).or_else(|| order.iter().copied().find(open))
}

// ----------------------------------------------------------------- driver

impl App {
    pub fn start_tutorial(&mut self, index: usize) {
        if index >= tutorials().len() {
            return;
        }
        self.tut.active = Some((index, 0));
        self.begin_step();
        self.uist.show_help = false;
    }

    pub fn start_tutorial_by_id(&mut self, id: &str) {
        if let Some(i) = tutorials().iter().position(|t| t.id == id) {
            self.start_tutorial(i);
        }
    }

    /// Go to step `step` (from 0) of the running tutorial, running the
    /// `prepare` of every step on the way (`RML_TUTORIAL_STEP`, screenshots).
    pub fn tutorial_jump(&mut self, step: usize) {
        let Some((ti, si)) = self.tut.active else { return };
        let last = tutorials()[ti].steps.len() - 1;
        for k in si + 1..=step.min(last) {
            self.tut.active = Some((ti, k));
            self.begin_step();
        }
    }

    fn begin_step(&mut self) {
        let Some((ti, si)) = self.tut.active else { return };
        self.tut.played = false;
        self.tut.keys_played = false;
        self.tut.exported = false;
        let (prepare, guide) = {
            let tuts = tutorials();
            let s = &tuts[ti].steps[si];
            (s.prepare, s.guide)
        };
        prepare(self);
        self.tut.guide = guide.and_then(|g| g(self)).filter(|g| !g.notes.is_empty() && g.track < self.doc.song().tracks.len());
        self.reveal_guide();
    }

    /// Scroll the roll and the grid to the guide notes; the roll keeps
    /// them in view while its size changes (its first layout, a smaller
    /// window) until the user scrolls.
    pub fn reveal_guide(&mut self) {
        let Some(g) = &self.tut.guide else {
            self.roll.stop_keep();
            return;
        };
        let first = g.notes.iter().map(|n| n.start).min().unwrap_or(0);
        let hi = g.notes.iter().map(|n| n.end()).max().unwrap_or(first + 1);
        // from the bar before the first one, for context (the bar to copy, the fill's lead-in)
        let song = self.doc.song();
        let lo = song.tick_of_bar(song.bar_at(first).saturating_sub(1).max(1));
        let plo = g.notes.iter().map(|n| n.pitch).min().unwrap_or(60);
        let phi = g.notes.iter().map(|n| n.pitch).max().unwrap_or(60);
        let track = g.track;
        self.roll.reveal_keep(lo, hi, plo, phi);
        self.roll.follow = false;
        self.grid.row = (first / self.quant.ticks().max(1)) as usize;
        self.grid.col = track;
        self.grid.scroll_to_cursor = true;
    }

    /// The guide notes of the current step with whether a real note matches
    /// each, and their track; None without a step with guide notes.
    pub fn guide_marks(&self) -> Option<(usize, Vec<(Note, bool)>)> {
        self.tut.active?;
        let g = self.tut.guide.as_ref()?;
        let tr = self.doc.song().tracks.get(g.track)?;
        let grid = self.quant.ticks();
        Some((g.track, g.notes.iter().map(|n| (n.clone(), tr.notes.iter().any(|r| guide_matches(r, n, grid)))).collect()))
    }

    /// The guide notes still open (no real note matches them) on track `ti`.
    pub fn open_guide(&self, ti: Option<usize>) -> Vec<Note> {
        match self.guide_marks() {
            Some((t, marks)) if Some(t) == ti => marks.into_iter().filter(|(_, m)| !m).map(|(n, _)| n).collect(),
            _ => Vec::new(),
        }
    }

    /// A click inside a guide note's outline: exactly that note (pitch,
    /// start, length) on track `ti`, the way a click on empty roll space
    /// adds one (one undo step, auditioned).
    pub fn add_guide_note(&mut self, ti: usize, n: &Note) {
        self.add_note_on(ti, n.start, n.pitch, n.dur);
    }

    /// "Fill it in for me": every guide note still open, as one undo step.
    pub fn fill_guide(&mut self) {
        let Some(ti) = self.tut.guide.as_ref().map(|g| g.track) else { return };
        let missing = self.open_guide(Some(ti));
        if missing.is_empty() {
            return;
        }
        let vel = self.keymap.velocity;
        let n = missing.len();
        self.doc.edit(format!("fill in {n} guide note{}", if n == 1 { "" } else { "s" }), |s| {
            if let Some(t) = s.tracks.get_mut(ti) {
                t.notes.extend(missing.into_iter().map(|g| Note { vel, ..g }));
            }
        });
        self.set_status(format!("Added the {n} missing guide note{} (Ctrl+Z takes them back)", if n == 1 { "" } else { "s" }));
    }

    /// Load the song a step offers.
    pub fn take_offer(&mut self, offer: Offer) {
        match offer {
            Offer::NewSong(chip) => {
                let how = if crate::platform::touch_first() { "Tap the piano at the bottom, press ● to record." } else { "Play the keys (Z-M, Q-P), press ● or Ctrl+R to record." };
                self.load_song(engine::presets::start_song(chip), None, format!("New {} song: track 1 is selected. {how}", chips::presets::chip_display_name(chip)));
            }
            Offer::Demo { chip, bare } => {
                let mut song = engine::presets::demo_song(chip);
                if bare {
                    song.sections.clear();
                    song.play.clear();
                }
                self.load_song(song, None, format!("Demo song for {}", chips::presets::chip_display_name(chip)));
            }
        }
        // the new song: the step starts over on it
        self.begin_step();
    }

    /// Whether the step's offer button shows: while the step is not done,
    /// and for the General MIDI demo also while the song has no General MIDI track.
    fn offer_shown(&self, offer: Offer, done: bool) -> bool {
        let song = self.doc.song();
        match offer {
            Offer::NewSong(_) => song.tracks.is_empty(),
            Offer::Demo { chip: "gm", .. } => !done || !(song.preset == "gm" || song.tracks.iter().any(|t| !t.is_percussion() && song.instrument_for_track(t).is_none())),
            Offer::Demo { .. } => !done,
        }
    }

    /// Called every frame.
    pub fn poll_tutorial(&mut self) {
        if self.tut.active.is_none() {
            return;
        }
        if self.handle.status.is_playing() {
            self.tut.played = true;
        }
    }

    /// The current step's check passes.
    pub fn tutorial_done(&self) -> bool {
        let Some((ti, si)) = self.tut.active else { return false };
        (tutorials()[ti].steps[si].done)(self)
    }

    /// Next (or Finish on the last step); also what skip does.
    pub fn tutorial_next(&mut self) {
        let Some((ti, si)) = self.tut.active else { return };
        let tuts = tutorials();
        if si + 1 < tuts[ti].steps.len() {
            self.tut.active = Some((ti, si + 1));
            self.begin_step();
        } else {
            self.finish_tutorial(ti);
        }
    }

    /// The tutorial is closed (✕, or finished): no step, no guide notes.
    pub fn close_tutorial(&mut self) {
        self.tut.active = None;
        self.tut.guide = None;
        self.roll.stop_keep();
    }

    /// A click on a guide note's cell in the grid (row `r`, track `c`):
    /// the cursor goes there, the track is selected, the note is added.
    pub fn grid_add_guide(&mut self, r: usize, c: usize, n: &Note) {
        self.grid.row = r;
        self.grid.col = c;
        self.selected = Some(c);
        self.add_guide_note(c, n);
    }

    fn finish_tutorial(&mut self, index: usize) {
        let id = tutorials()[index].id;
        if !self.tut.completed.iter().any(|c| c == id) {
            self.tut.completed.push(id.to_string());
            self.settings.tutorials_done = self.tut.completed.clone();
            self.settings.save();
        }
        self.close_tutorial();
        match next_after(&self.tut.completed, index) {
            Some(n) => {
                let where_ = if crate::platform::touch_first() { "the start page or Help > Tutorials" } else { "Help > Tutorials" };
                self.set_status(format!("Tutorial complete. Next: {} ({where_})", tutorials()[n].title));
            }
            None => self.set_status("Tutorial complete: that was the last one. Help > Tutorials has them all to repeat."),
        }
    }

    pub fn tutorial_window(&mut self, ctx: &egui::Context) {
        let Some((ti, si)) = self.tut.active else { return };
        let tuts = tutorials();
        let t = &tuts[ti];
        let step = &t.steps[si];
        let n = t.steps.len();
        let done = (step.done)(self);
        let guide = self.guide_marks();
        let guide_track = guide.as_ref().and_then(|(g, _)| self.doc.song().tracks.get(*g)).map(|tr| tr.name.clone());
        let offer = step.offer.filter(|o| self.offer_shown(*o, done));
        let next_tut = if si + 1 == n { next_after(&self.tut.completed, ti) } else { None };
        let right = self.tutorial_on_right(ctx, step, guide.is_some());
        let mut open = true;
        let mut next = false;
        let mut back = false;
        let mut skip = false;
        let mut fill = false;
        let mut take = None;
        let mut select_guide = false;
        let mut go_next = None;
        egui::Window::new(RichText::new(format!("Tutorial: {}", t.title)).strong())
            .id(egui::Id::new("tutorial"))
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            .default_width(330.0)
            .anchor(if right { Align2::RIGHT_BOTTOM } else { Align2::LEFT_BOTTOM }, Vec2::new(if right { -12.0 } else { 12.0 }, if self.uist.show_keys && !self.doc.song().tracks.is_empty() { -(46.0 + crate::keyboard_strip::height(self)) } else { -36.0 }))
            .show(ctx, |ui| {
                ui.set_width(330.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Step {} of {n}", si + 1)).small().color(TEXT_DIM));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (r, p) = ui.allocate_painter(Vec2::new(120.0, 6.0), egui::Sense::hover());
                        p.rect_filled(r.rect, 3, theme::BORDER);
                        let w = r.rect.width() * (si as f32 + if done { 1.0 } else { 0.0 }) / n as f32;
                        p.rect_filled(egui::Rect::from_min_size(r.rect.min, Vec2::new(w, r.rect.height())), 3, ACCENT);
                    });
                });
                ui.add_space(6.0);
                ui.label(RichText::new(step.title).size(16.0).strong());
                ui.add_space(4.0);
                ui.label(RichText::new(step_text(t.id, si, step)).color(theme::TEXT));
                if let Some(o) = offer {
                    ui.add_space(4.0);
                    let label = match o {
                        Offer::NewSong(chip) => format!("New {} song", chips::presets::chip_display_name(chip)),
                        Offer::Demo { chip, .. } => format!("Open the {} demo", chips::presets::chip_display_name(chip)),
                    };
                    if ui.add(egui::Button::new(RichText::new(label).strong().color(egui::Color32::BLACK)).fill(ACCENT)).clicked() {
                        take = Some(o);
                    }
                }
                if let Some((g, marks)) = &guide {
                    let matched = marks.iter().filter(|(_, m)| *m).count();
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let (r, p) = ui.allocate_painter(Vec2::new(18.0, 12.0), egui::Sense::hover());
                        let rr = r.rect.shrink2(Vec2::new(1.0, 1.0));
                        p.extend(egui::Shape::dashed_line(&[rr.left_top(), rr.right_top(), rr.right_bottom(), rr.left_bottom(), rr.left_top()], egui::Stroke::new(1.5_f32, ACCENT), 3.0, 2.0));
                        ui.label(RichText::new(format!("Guide notes: {matched} of {}", marks.len())).color(if matched == marks.len() { OK } else { theme::TEXT }));
                        if matched < marks.len() && ui.button("Fill it in for me").on_hover_text("Add the missing guide notes (one undo step)").clicked() {
                            fill = true;
                        }
                    });
                    if self.selected != Some(*g) {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("They are on {}.", guide_track.clone().unwrap_or_default())).small().color(TEXT_DIM));
                            if ui.small_button(format!("Select {}", guide_track.clone().unwrap_or_default())).clicked() {
                                select_guide = true;
                            }
                        });
                    }
                }
                if si + 1 == n {
                    // the last step: where to read more (opens the browser)
                    ui.add_space(4.0);
                    let section = t.manual.replace('-', " ");
                    ui.hyperlink_to(RichText::new(format!("Manual: {section}")).small(), format!("{MANUAL_URL}#{}", t.manual)).on_hover_text("docs/manual.md in the source; opens in the browser");
                }
                ui.add_space(10.0);
                if done {
                    ui.label(RichText::new("✓ Done").color(OK).strong());
                } else {
                    ui.label(RichText::new("○ Waiting for you...").color(TEXT_DIM));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(si > 0, egui::Button::new("Back")).clicked() {
                        back = true;
                    }
                    let last = si + 1 == n;
                    let label = if last { "Finish" } else { "Next" };
                    if ui.add_enabled(done, egui::Button::new(RichText::new(label).strong()).fill(if done { theme::faint(ACCENT, 90) } else { theme::PANEL_2 })).clicked() {
                        next = true;
                    }
                    if !done && !last && ui.small_button("skip").on_hover_text("Go on without doing this step").clicked() {
                        skip = true;
                    }
                });
                if let Some(nt) = next_tut {
                    ui.add_space(4.0);
                    if ui.add_enabled(done, egui::Button::new(format!("Finish and start {} ▸", tuts[nt].title))).on_hover_text(tuts[nt].blurb).clicked() {
                        go_next = Some(nt);
                    }
                }
            });
        drop(tuts);
        if let Some(o) = take {
            self.take_offer(o);
            return;
        }
        if fill {
            self.fill_guide();
        }
        if select_guide {
            if let Some((g, _)) = guide {
                self.selected = Some(g);
                self.roll.selection.clear();
                self.tracks_ui.scroll_to_selected = true;
                self.reveal_guide();
            }
        }
        if !open {
            self.close_tutorial();
            self.set_status("Tutorial closed (Help > Tutorials to resume)");
            return;
        }
        if let Some(nt) = go_next {
            self.finish_tutorial(ti);
            self.start_tutorial(nt);
            return;
        }
        if back && si > 0 {
            self.tut.active = Some((ti, si - 1));
            self.begin_step();
        } else if next || skip {
            self.tutorial_next();
        }
    }

    /// Where the tutorial window goes: bottom left, unless it would cover
    /// what the step is about there. On a guide step, the side that covers
    /// less of the guide notes on screen (the roll's outlines, the grid's
    /// column), the right on a tie (the first bars are on the left); on a
    /// step that says to pick a track in the Tracks list, the right.
    fn tutorial_on_right(&self, ctx: &egui::Context, step: &Step, guide: bool) -> bool {
        let screen = ctx.content_rect();
        let span = if guide {
            match self.view {
                crate::View::Roll => self.roll.guide_span,
                crate::View::Grid => self.grid.guide_span,
            }
        } else if step.text.contains("Tracks list") && !self.doc.song().tracks.is_empty() {
            Some((screen.min.x, screen.min.x + 250.0))
        } else {
            None
        };
        let Some((x0, x1)) = span else { return guide };
        let w = ctx.memory(|m| m.area_rect(egui::Id::new("tutorial"))).map(|r| r.width()).unwrap_or(354.0);
        let overlap = |a: f32, b: f32| (x1.min(b) - x0.max(a)).max(0.0);
        let left = overlap(screen.min.x + 12.0, screen.min.x + 12.0 + w);
        let right = overlap(screen.max.x - 12.0 - w, screen.max.x - 12.0);
        right < left || (right == left && guide)
    }

    /// Help > Tutorials: the groups with their headings and counts, the
    /// suggested one marked.
    pub fn tutorial_menu(&mut self, ui: &mut egui::Ui) {
        let tuts = tutorials();
        let suggest = suggested(&self.tut.completed);
        let mut start = None;
        for (k, level) in Level::ALL.iter().enumerate() {
            let idx: Vec<usize> = list_order().into_iter().filter(|i| tuts[*i].level == *level).collect();
            let finished = idx.iter().filter(|i| self.tut.completed.iter().any(|c| c == tuts[**i].id)).count();
            if k > 0 {
                ui.separator();
            }
            ui.label(RichText::new(format!("{} · {finished} of {}", level.title(), idx.len())).small().color(TEXT_DIM));
            for i in idx {
                let t = &tuts[i];
                let done = self.tut.completed.iter().any(|c| c == t.id);
                let mark = if done { "✓ " } else if suggest == Some(i) { "▶ " } else { "" };
                let text = RichText::new(format!("{mark}{}   ({} min)", t.title, t.minutes));
                let text = if suggest == Some(i) { text.color(ACCENT) } else { text };
                let tip = if suggest == Some(i) { format!("Suggested next. {}", t.blurb) } else { t.blurb.to_string() };
                if ui.button(text).on_hover_text(tip).clicked() {
                    start = Some(i);
                    ui.close();
                }
            }
        }
        if let Some(i) = start {
            self.start_tutorial(i);
        }
    }

    /// The start page's LEARN block: the three groups side by side, one
    /// line per tutorial (the blurb on hover), each group's count, and the
    /// suggested one marked with its blurb under the groups. `col_w` is a
    /// group's width.
    pub fn learn_block(&mut self, ui: &mut egui::Ui, col_w: f32) {
        let tuts = tutorials();
        let suggest = suggested(&self.tut.completed);
        let mut start = None;
        let gap = 14.0;
        let total = Level::ALL.len() as f32 * col_w + (Level::ALL.len() - 1) as f32 * gap;
        let side = ui.available_width() >= total;
        let groups: Vec<(Level, Vec<usize>)> = Level::ALL.iter().map(|l| (*l, list_order().into_iter().filter(|i| tuts[*i].level == *l).collect())).collect();
        let mut column = |ui: &mut egui::Ui, level: Level, idx: &[usize]| {
            // rows a finger can hit on a touch screen, tighter with a mouse
            if !crate::platform::touch_first() {
                ui.spacing_mut().interact_size.y = 22.0;
                ui.spacing_mut().item_spacing.y = 2.0;
            }
            let finished = idx.iter().filter(|i| self.tut.completed.iter().any(|c| c == tuts[**i].id)).count();
            ui.label(RichText::new(format!("{} · {finished} of {}", level.title().to_uppercase(), idx.len())).small().color(TEXT_DIM));
            for &i in idx {
                let t = &tuts[i];
                let done = self.tut.completed.iter().any(|c| c == t.id);
                let sug = suggest == Some(i);
                ui.horizontal(|ui| {
                    let mark = if done { "✓ " } else if sug { "▶ " } else { "" };
                    let color = if done { OK } else if sug { ACCENT } else { theme::ACCENT_2 };
                    if ui.link(RichText::new(format!("{mark}{}", t.title)).size(13.5).color(color)).on_hover_text(t.blurb).clicked() {
                        start = Some(i);
                    }
                    ui.label(RichText::new(format!("{} min", t.minutes)).small().color(TEXT_DIM));
                });
            }
        };
        if side {
            ui.horizontal_top(|ui| {
                ui.add_space((ui.available_width() - total).max(0.0) / 2.0);
                for (k, (level, idx)) in groups.iter().enumerate() {
                    if k > 0 {
                        ui.add_space(gap - ui.spacing().item_spacing.x);
                    }
                    ui.allocate_ui_with_layout(Vec2::new(col_w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(col_w);
                        column(ui, *level, idx);
                    });
                }
            });
        } else {
            for (level, idx) in &groups {
                ui.allocate_ui_with_layout(Vec2::new(col_w.min(ui.available_width()), 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    column(ui, *level, idx);
                });
                ui.add_space(4.0);
            }
        }
        ui.add_space(4.0);
        match suggest {
            Some(i) => {
                let t = &tuts[i];
                ui.label(RichText::new(format!("▶ Suggested: {}, {} min. {}", t.title, t.minutes, t.blurb)).small().color(TEXT_DIM));
            }
            None => {
                ui.label(RichText::new("All done: pick any to go over it again.").small().color(TEXT_DIM));
            }
        }
        drop(tuts);
        if let Some(i) = start {
            self.start_tutorial(i);
        }
    }
}
