//! Context hints for the status bar: when no event message is fresh, the bar
//! tells the user what they can do next, from the state they are in. Rules
//! are checked in order and the first that applies wins.

use crate::App;

/// How long an event message stays before the hint takes over.
pub const STATUS_SECS: f32 = 8.0;

impl App {
    /// The hint for the current state, or None (the last event message stays).
    pub fn hint(&self) -> Option<String> {
        let touch = crate::platform::touch_first();
        let song = self.doc.song();
        let playing = self.handle.status.is_playing();
        let Some(track) = self.selected.and_then(|i| song.tracks.get(i)) else {
            return Some(if touch { "Tap a track on the left to edit it" } else { "Click a track on the left to edit it" }.to_string());
        };
        if song.tracks.iter().all(|t| t.notes.is_empty()) && !playing && !self.recording {
            return Some(if touch { "Tap the sound button under a track's name to pick its sound; tap the roll to add a note, ● records" } else { "The sound button under a track's name (Ctrl+I) picks its sound; click in the roll to add a note, Z-/ plays" }.to_string());
        }
        if track.notes.is_empty() && !playing && !self.recording {
            return Some(if touch { "Tap the roll to add a note, tap the piano to play, ● records" } else { "Click in the roll to add a note, play Z-/ to try sounds, ● records" }.to_string());
        }
        if self.recording && !self.looping {
            return Some(if touch { "Loop is off: recording extends the song. Turn Loop on to record over the same bars" } else { "Loop is off: recording extends the song. Ctrl+L loops instead" }.to_string());
        }
        if self.step_record {
            return Some(if touch { "Step: piano keys write a note at the playhead and advance by the grid (Step off)" } else { "Step: keys write a note at the playhead and advance by the grid (Ctrl+E off)" }.to_string());
        }
        if self.snap_key && self.key().is_none() {
            return Some("Snap key does nothing until the song has a key. Type one in the transport bar (e.g. A minor)".to_string());
        }
        let n = self.roll.selection.len();
        if n > 0 && self.roll.hover_selected && !touch {
            return Some(if n == 1 { "Drag moves the selected note · edge drag resizes it".to_string() } else { format!("Drag moves the {n} selected notes · edge drag resizes them") });
        }
        if n > 0 {
            return Some(if touch { format!("{n} notes selected: drag to move, long-press for cut, copy, effects; Edit menu to delete") } else { format!("{n} notes: drag to move, arrows nudge, Ctrl+C copies, Ctrl+D duplicates, Delete removes") });
        }
        if self.looping {
            let (lo, hi) = self.loop_range();
            let song_end = song.tick_of_bar(song.length_bars() + 1);
            if lo > 0 || hi < song_end {
                let (b0, _) = song.bar_beat(lo);
                let (b1, _) = song.bar_beat(hi.saturating_sub(1).max(lo));
                return Some(if touch { format!("Looping bars {b0}-{b1}. Tap Loop to play the whole song") } else { format!("Looping bars {b0}-{b1}. Ctrl+L to play the whole song") });
            }
        }
        None
    }

    /// What the status bar shows: the event message while it is fresh (or
    /// when there is no hint), else the hint. The flag is true for a hint.
    pub fn status_text(&self) -> (String, bool) {
        let fresh = self.status_set_at.elapsed().as_secs_f32() < STATUS_SECS;
        match (fresh || !self.uist.hints, self.hint()) {
            (false, Some(h)) => (h, true),
            _ => (self.status_line.clone(), false),
        }
    }
}
