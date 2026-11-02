//! Song-building actions on [`App`]: tempo changes. Kept out of `show()` so
//! they can be tested without a window.

use crate::roll::fmt_bpm;
use crate::App;
use score::Tick;

impl App {
    /// Place or change (`Some(bpm)`) or remove (`None`) the tempo change at
    /// `tick` as one undo step (`"tempo 170 at bar 13"`). Tick 0 sets the
    /// start tempo; it cannot be removed.
    pub fn set_tempo_change(&mut self, tick: Tick, bpm: Option<f64>) {
        let song = self.doc.song();
        let pos = score::write::fmt_pos(song, tick);
        let bar = song.bar_beat(tick).0;
        let at = if song.bar_beat(tick).1 == 1.0 { format!("bar {bar}") } else { pos };
        match bpm {
            Some(b) => {
                let b = b.clamp(20.0, 400.0);
                if song.tempos.iter().any(|t| t.tick == tick && (t.bpm - b).abs() < 1e-9) {
                    return;
                }
                let label = format!("tempo {} at {at}", fmt_bpm(b));
                self.doc.edit(label.clone(), |s| s.set_tempo_at(tick, b));
                self.set_status(format!("Tempo {} bpm from {at}", fmt_bpm(b)));
            }
            None => {
                if tick == 0 || !song.tempos.iter().any(|t| t.tick == tick) {
                    return;
                }
                self.doc.edit(format!("remove tempo at {at}"), |s| {
                    s.remove_tempo_at(tick);
                });
                self.set_status(format!("Tempo change at {at} removed"));
            }
        }
    }

    /// Start of the bar the playhead is in.
    pub fn playhead_bar(&self) -> Tick {
        let song = self.doc.song();
        let tpb = song.ticks_per_bar().max(1);
        self.handle.status.position() / tpb * tpb
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    fn app(preset: &str) -> App {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song(preset), None, String::new());
        app
    }

    #[test]
    fn tempo_changes_are_labelled_undo_steps_that_round_trip() {
        let mut app = app("nes");
        let bar13 = app.doc.song().tick_of_bar(13);
        app.set_tempo_change(bar13, Some(170.0));
        assert_eq!(app.doc.undo_labels().next(), Some("tempo 170 at bar 13"));
        assert_eq!(app.doc.song().bpm_at(bar13), 170.0);
        // writer and parser keep it
        let back = score::parse_score(&score::write_score(app.doc.song())).unwrap();
        assert_eq!(back.tempos, app.doc.song().tempos);
        app.set_tempo_change(bar13, Some(170.0));
        assert_eq!(app.doc.undo_labels().count(), 1, "the same value is not a new step");
        app.set_tempo_change(bar13, None);
        assert_eq!(app.doc.undo_labels().next(), Some("remove tempo at bar 13"));
        assert_eq!(app.doc.song().tempos.len(), 1);
        app.set_tempo_change(0, None);
        assert_eq!(app.doc.song().tempos.len(), 1, "the start tempo stays");
        app.undo_steps(1);
        assert_eq!(app.doc.song().bpm_at(bar13), 170.0);
    }
}
