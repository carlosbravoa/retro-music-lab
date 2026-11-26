//! The mixer (View > Mixer, a tab of the dock): one strip per track in
//! track order, scrolling sideways when they do not fit, and the master
//! strip always at the right.
//!
//! A strip: the track's name (tap selects it), its sound (tap opens the
//! sound picker), a level meter with peak hold beside the volume fader,
//! pan, reverb and chorus sends, mute and solo. The master strip: the
//! song's `master:` level, a stereo meter, what the limiters take off, and
//! a clip light that stays lit until tapped.
//!
//! A dock shorter than a whole strip (see [`Metrics::strip_min`]) gets the
//! compact layout instead: the master as a fixed row at the top, then one
//! row per track (name, meter, volume, pan, reverb, chorus, M, S),
//! scrolling vertically. Both layouts share the control code.
//!
//! Every control writes the TRACK keys the track list writes (`vol=`,
//! `pan=`, `reverb=`, `chorus=`) or the header's `master:`; one gesture (a
//! drag from press to release) is one undo step, and it is heard while it
//! moves (the song goes to the engine as a new mix, so sounding notes go
//! on). A double-click or double-tap puts a control back to its default.
//! A volume or pan with an automation lane shows the lane's value at the
//! playhead as a moving mark and "auto"; dragging it edits the track's own
//! value (the lane still scales or replaces it), and the status bar says so.

use crate::theme::{self, track_color, TEXT_DIM};
use crate::App;
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::sync::atomic::Ordering;

/// Default body height of the tab, in points.
pub const HEIGHT: f32 = 250.0;

/// Sizes of the two layouts, desktop or touch.
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    /// A row: the name, M and S, the master's rows, a compact track row.
    pub row_h: f32,
    /// Pan, reverb and chorus under a vertical strip.
    pub small_h: f32,
    /// Shortest fader travel a vertical strip is drawn with.
    pub fader_min: f32,
    /// Spacing between a strip's rows.
    pub gap: f32,
}

impl Metrics {
    pub fn get() -> Metrics {
        if crate::platform::touch_first() {
            Metrics { row_h: 28.0, small_h: 28.0, fader_min: 90.0, gap: 3.0 }
        } else {
            Metrics { row_h: 18.0, small_h: 16.0, fader_min: 70.0, gap: 3.0 }
        }
    }

    /// Height a vertical strip (and the master strip) needs at the least:
    /// the name, the shortest fader, pan, reverb, chorus, M and S, the
    /// strip's margins. A shorter body gets the compact layout.
    pub fn strip_min(self) -> f32 {
        let track = self.row_h + self.fader_min + self.small_h * 3.0 + self.row_h + self.gap * 5.0;
        let master = self.row_h * 4.0 + self.fader_min + self.gap * 4.0;
        track.max(master) + 10.0 + 4.0
    }

    /// Height of the compact layout at the least: the master row and one track row.
    pub fn compact_min(self) -> f32 {
        self.row_h * 2.0 + 8.0 + 6.0
    }
}

/// Smallest body height: the compact layout's (the vertical strips take
/// over when the body is taller than [`Metrics::strip_min`]).
pub fn min_height() -> f32 {
    Metrics::get().compact_min()
}

/// A mixer control of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ctl {
    Vol,
    Pan,
    Reverb,
    Chorus,
}

impl Ctl {
    /// The TRACK key it writes.
    pub fn key(self) -> &'static str {
        match self {
            Ctl::Vol => "vol",
            Ctl::Pan => "pan",
            Ctl::Reverb => "reverb",
            Ctl::Chorus => "chorus",
        }
    }
    fn range(self) -> (f32, f32) {
        match self {
            Ctl::Vol => (0.0, 150.0),
            Ctl::Pan => (-100.0, 100.0),
            _ => (0.0, 100.0),
        }
    }
    fn default(self) -> f32 {
        if self == Ctl::Vol { 100.0 } else { 0.0 }
    }
    fn label(self) -> &'static str {
        match self {
            Ctl::Vol => "mixer volume",
            Ctl::Pan => "mixer pan",
            Ctl::Reverb => "mixer reverb",
            Ctl::Chorus => "mixer chorus",
        }
    }
    /// The track's value of this control, in the key's units.
    pub fn value(self, tr: &score::Track) -> f32 {
        match self {
            Ctl::Vol => tr.gain() * 100.0,
            Ctl::Pan => tr.pan() * 100.0,
            Ctl::Reverb => tr.reverb() * 100.0,
            Ctl::Chorus => tr.chorus() * 100.0,
        }
    }
}

/// Meter readings the mixer keeps between frames.
#[derive(Default)]
pub struct MixerState {
    /// Each track's shown level (0..1 of full scale), falling smoothly.
    pub levels: Vec<f32>,
    /// Each track's peak hold and when it was set (seconds).
    pub holds: Vec<(f32, f64)>,
    /// The output's left and right, and their peak holds.
    pub out: [f32; 2],
    pub out_hold: [(f32, f64); 2],
    /// What the master limiter and the chip limiter took off lately
    /// (gains, 1.0: nothing), held for a moment so a short one is seen.
    pub limit: (f32, f64),
    pub chip_limit: (f32, f64),
    /// When the readings were last taken (seconds).
    pub last: f64,
    /// The volume faders' rects as last drawn (tests drive them).
    pub fader_rects: Vec<Rect>,
    /// A gesture started without changing anything yet: its first change
    /// is a new undo step.
    pub pending_fresh: bool,
    /// The last frame drew the compact layout (one row per track).
    pub compact: bool,
}

/// How long a peak hold stays before it falls, seconds.
const HOLD_S: f64 = 1.2;
/// Meter floor in dB.
const FLOOR_DB: f32 = -60.0;

/// 0..1 of the meter's height for a level (0..1 of full scale), in dB
/// from [`FLOOR_DB`] to +6 dB.
pub fn meter_pos(level: f32) -> f32 {
    if level <= 0.0 {
        return 0.0;
    }
    ((20.0 * level.log10() - FLOOR_DB) / (6.0 - FLOOR_DB)).clamp(0.0, 1.0)
}

impl App {
    /// Set track `ti`'s mixer control to `value`. `fresh`: the first change
    /// of a gesture, a new undo step; later changes of the same gesture join
    /// it. The engine gets the new mix at once.
    pub fn mixer_set(&mut self, ti: usize, ctl: Ctl, value: f32, fresh: bool) {
        let Some(tr) = self.doc.song().tracks.get(ti) else { return };
        let (lo, hi) = ctl.range();
        let v = value.clamp(lo, hi).round();
        let fresh = fresh || self.mixer.pending_fresh;
        if (ctl.value(tr) - v).abs() < 0.5 {
            self.mixer.pending_fresh = fresh;
            return;
        }
        self.mixer.pending_fresh = false;
        let edit = |s: &mut score::Song| s.tracks[ti].set_mix(ctl.key(), v);
        if fresh {
            self.doc.edit(ctl.label(), edit);
        } else {
            self.doc.edit_merge(ctl.label(), edit);
        }
        let lane = match ctl {
            Ctl::Vol => Some("volume"),
            Ctl::Pan => Some("pan"),
            _ => None,
        };
        let name = self.doc.song().tracks[ti].name.clone();
        let msg = match lane {
            Some(param) if !self.doc.song().automation_points(ti, param).is_empty() => {
                if ctl == Ctl::Vol {
                    format!("{name}: volume {v:.0} % (its volume lane still scales it)")
                } else {
                    format!("{name}: pan {v:+.0} is the track's own pan; its pan lane decides while it exists")
                }
            }
            _ => match ctl {
                Ctl::Vol => format!("{name}: volume {v:.0} %"),
                Ctl::Pan => format!("{name}: pan {v:+.0}"),
                Ctl::Reverb => format!("{name}: reverb send {v:.0}"),
                Ctl::Chorus => format!("{name}: chorus send {v:.0}"),
            },
        };
        self.set_status(msg);
        self.push_mix();
    }

    /// Set the song's `master:` level (percent), as [`App::mixer_set`] does.
    pub fn master_set(&mut self, percent: f32, fresh: bool) {
        let v = percent.clamp(0.0, 200.0).round();
        let fresh = fresh || self.mixer.pending_fresh;
        if (score::master_percent(self.doc.song()) - v).abs() < 0.5 {
            self.mixer.pending_fresh = fresh;
            return;
        }
        self.mixer.pending_fresh = false;
        let edit = |s: &mut score::Song| score::set_master(s, v);
        if fresh {
            self.doc.edit("master level", edit);
        } else {
            self.doc.edit_merge("master level", edit);
        }
        self.set_status(format!("Master level {v:.0} %"));
        self.push_mix();
    }

    /// Send the song as a new mix of the same notes (nothing sounding stops).
    pub fn push_mix(&mut self) {
        self.handle.send(engine::Command::SetSongMix(self.doc.playable()));
        self.last_sent_revision = self.doc.revision;
    }

    /// Mute or unmute track `ti` (the track list's M, the mixer's M).
    pub fn toggle_mute(&mut self, ti: usize) {
        self.toggle_flag(ti, "mute");
    }

    /// Solo or unsolo track `ti`.
    pub fn toggle_solo(&mut self, ti: usize) {
        self.toggle_flag(ti, "solo");
    }

    fn toggle_flag(&mut self, ti: usize, key: &str) {
        let Some(tr) = self.doc.song().tracks.get(ti) else { return };
        let on = !matches!(score::attr(&tr.attrs, key), Some("1"));
        let label = match (key, on) {
            ("mute", true) => "mute",
            ("mute", false) => "unmute",
            (_, true) => "solo",
            _ => "unsolo",
        };
        self.doc.edit(label, |s| {
            if on {
                score::set_attr(&mut s.tracks[ti].attrs, key, "1");
            } else {
                s.tracks[ti].attrs.retain(|(k, _)| k != key);
            }
        });
        self.sync_mutes();
    }

    /// Take the meters' readings from the engine (once per frame while the
    /// mixer shows).
    pub fn poll_mixer(&mut self, now: f64) {
        let st = self.handle.status.clone();
        let n = self.doc.song().tracks.len();
        let m = &mut self.mixer;
        let dt = (now - m.last).clamp(0.0, 0.5) as f32;
        m.last = now;
        m.levels.resize(n, 0.0);
        m.holds.resize(n, (0.0, 0.0));
        // a meter falls about 20 dB a second
        let fall = 10f32.powf(-dt);
        for i in 0..n {
            let v = st.take_track_level(i);
            m.levels[i] = v.max(m.levels[i] * fall);
            if v >= m.holds[i].0 || now - m.holds[i].1 > HOLD_S {
                m.holds[i] = (v.max(m.levels[i]), now);
            }
        }
        let out = st.take_out_peak();
        for ((shown, hold), v) in m.out.iter_mut().zip(m.out_hold.iter_mut()).zip(out) {
            *shown = v.max(*shown * fall);
            if v >= hold.0 || now - hold.1 > HOLD_S {
                *hold = (v.max(*shown), now);
            }
        }
        let (chip, master) = st.take_limits();
        if master < m.limit.0 || now - m.limit.1 > HOLD_S {
            m.limit = (master, now);
        }
        if chip < m.chip_limit.0 || now - m.chip_limit.1 > HOLD_S {
            m.chip_limit = (chip, now);
        }
        // RML_MIXER_METERS=1: fixed readings for screenshots (`--play`
        // with `--screenshot` never finishes, so the meters would be still)
        if std::env::var_os("RML_MIXER_METERS").is_some() {
            for (i, (l, h)) in m.levels.iter_mut().zip(m.holds.iter_mut()).enumerate() {
                *l = [0.42, 0.18, 0.66, 0.08, 0.31][i % 5];
                *h = (*l * 1.4, now);
            }
            m.out = [0.71, 0.64];
            m.out_hold = [(0.89, now), (0.83, now)];
            m.limit = (0.79, now);
            m.chip_limit = (0.93, now);
        }
    }
}

/// A gain as dB of reduction for the strip ("−2.4 dB", or "0 dB").
fn reduction_text(gain: f32) -> String {
    if gain >= 0.9999 {
        "0 dB".to_string()
    } else {
        format!("−{:.1} dB", -20.0 * gain.max(1e-6).log10())
    }
}

/// A level meter in `rect`: `level` and `hold` (0..1 of full scale).
fn meter(ui: &egui::Ui, rect: Rect, level: f32, hold: f32) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(2), theme::BG);
    let h = rect.height() * meter_pos(level);
    if h > 0.0 {
        let fill = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - h), rect.right_bottom());
        let color = if level >= 1.0 { theme::REC } else if level > 0.5 { theme::ACCENT } else { theme::OK };
        p.rect_filled(fill, CornerRadius::same(2), color);
    }
    if hold > 0.0 {
        let y = rect.bottom() - rect.height() * meter_pos(hold);
        p.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.5_f32, if hold >= 1.0 { theme::REC } else { theme::TEXT }));
    }
    // full scale
    let y0 = rect.bottom() - rect.height() * meter_pos(1.0);
    p.line_segment([Pos2::new(rect.left(), y0), Pos2::new(rect.right(), y0)], Stroke::new(1.0_f32, theme::faint(theme::REC, 110)));
}

/// What a fader or knob did this frame.
struct Moved {
    /// The new value (None: unchanged).
    value: Option<f32>,
    /// It is the first change of a gesture (a press, a double-click).
    fresh: bool,
}

/// A vertical fader for `value` in `range`; `auto`: the lane's value now,
/// drawn as a mark. Double-click resets to `default`.
#[allow(clippy::too_many_arguments)]
fn fader(ui: &mut egui::Ui, rect: Rect, id: egui::Id, value: f32, range: (f32, f32), default: f32, auto: Option<f32>, color: Color32) -> (Moved, egui::Response) {
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let (lo, hi) = range;
    let knob_h = 14.0;
    let travel = (rect.height() - knob_h).max(1.0);
    let y_of = |v: f32| rect.bottom() - knob_h / 2.0 - (v - lo) / (hi - lo) * travel;
    let mut moved = Moved { value: None, fresh: false };
    if resp.double_clicked() {
        moved = Moved { value: Some(default), fresh: true };
    } else if resp.drag_started() || resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let v = lo + ((rect.bottom() - knob_h / 2.0 - pos.y) / travel).clamp(0.0, 1.0) * (hi - lo);
            moved = Moved { value: Some(v), fresh: resp.drag_started() || resp.clicked() };
        }
    }
    let p = ui.painter();
    let groove = Rect::from_center_size(Pos2::new(rect.center().x, rect.center().y), Vec2::new(4.0, rect.height() - knob_h));
    p.rect_filled(groove, CornerRadius::same(2), theme::BG);
    // the default's position (100 % on a volume)
    let yd = y_of(default);
    p.line_segment([Pos2::new(rect.left() + 2.0, yd), Pos2::new(rect.right() - 2.0, yd)], Stroke::new(1.0_f32, theme::BORDER));
    if let Some(a) = auto {
        let ya = y_of(a.clamp(lo, hi));
        p.line_segment([Pos2::new(rect.left(), ya), Pos2::new(rect.right(), ya)], Stroke::new(2.0_f32, theme::ACCENT_2));
    }
    let y = y_of(value);
    let knob = Rect::from_center_size(Pos2::new(rect.center().x, y), Vec2::new(rect.width(), knob_h));
    p.rect_filled(knob, CornerRadius::same(3), if resp.dragged() || resp.hovered() { theme::faint(color, 230) } else { theme::faint(color, 170) });
    p.line_segment([Pos2::new(knob.left() + 3.0, y), Pos2::new(knob.right() - 3.0, y)], Stroke::new(1.0_f32, Color32::BLACK));
    (moved, resp)
}

/// A small horizontal slider (pan, a send, a compact row's volume) in
/// `rect`, with its label and value. Double-click resets to `default`;
/// `bipolar`: filled from the centre.
#[allow(clippy::too_many_arguments)]
fn mini_at(ui: &mut egui::Ui, rect: Rect, id: egui::Id, label: &str, value: f32, range: (f32, f32), default: f32, bipolar: bool, auto: Option<f32>) -> (Moved, egui::Response) {
    let h = rect.height();
    let resp = ui.interact(rect, id, Sense::click_and_drag());
    let (lo, hi) = range;
    let x_of = |v: f32| rect.left() + (v - lo) / (hi - lo) * rect.width();
    let mut moved = Moved { value: None, fresh: false };
    if resp.double_clicked() {
        moved = Moved { value: Some(default), fresh: true };
    } else if resp.drag_started() || resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let v = lo + ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0) * (hi - lo);
            moved = Moved { value: Some(v), fresh: resp.drag_started() || resp.clicked() };
        }
    }
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), theme::PANEL_2);
    let from = if bipolar { x_of(0.0) } else { rect.left() };
    let to = x_of(value);
    let fill = Rect::from_min_max(Pos2::new(from.min(to), rect.top()), Pos2::new(from.max(to), rect.bottom()));
    p.rect_filled(fill, CornerRadius::same(3), theme::faint(theme::ACCENT_2, if resp.dragged() { 170 } else { 110 }));
    if let Some(a) = auto {
        let xa = x_of(a.clamp(lo, hi));
        p.line_segment([Pos2::new(xa, rect.top()), Pos2::new(xa, rect.bottom())], Stroke::new(2.0_f32, theme::ACCENT));
    }
    let text = if bipolar {
        match value.round() as i32 {
            0 => format!("{label} C"),
            v if v < 0 => format!("{label} L{}", -v),
            v => format!("{label} R{v}"),
        }
    } else {
        format!("{label} {:.0}", value)
    };
    p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional((h * 0.55).clamp(9.0, 13.0)), theme::TEXT);
    (moved, resp)
}

/// Reverb and chorus send sliders for track `ti` (the Sound tab's Track
/// effects, the track list's Reverb… and Chorus… menus); one gesture is one
/// undo step, as in the mixer.
pub fn send_controls(ui: &mut egui::Ui, app: &mut App, ti: usize, which: &[Ctl]) {
    let Some(tr) = app.doc.song().tracks.get(ti) else { return };
    let vals: Vec<(Ctl, f32)> = which.iter().map(|c| (*c, c.value(tr).round())).collect();
    for (ctl, v) in vals {
        let mut x = v;
        let (name, tip) = match ctl {
            Ctl::Reverb => ("Reverb", "How much of this track goes to the song's one reverb (0: dry). The room is the Song tab's"),
            _ => ("Chorus", "How much of this track goes to the song's chorus (0: none)"),
        };
        let r = ui.add(egui::Slider::new(&mut x, 0.0..=100.0).text(name).integer()).on_hover_text(tip);
        if r.changed() {
            app.mixer_set(ti, ctl, x, r.drag_started() || !r.dragged());
        }
        if r.double_clicked() {
            app.mixer_set(ti, ctl, 0.0, true);
        }
    }
}

/// The Song tab's master level and reverb room.
pub fn song_controls(ui: &mut egui::Ui, app: &mut App) {
    let mut m = score::master_percent(app.doc.song()).round();
    let r = ui.add(egui::Slider::new(&mut m, 0.0..=200.0).text("master %").integer()).on_hover_text("The whole song's level before the master limiter (the header's master:; 100 is as mixed). File > Export can also normalise a WAV");
    if r.changed() {
        app.master_set(m, r.drag_started() || !r.dragged());
    }
    let room = score::reverb_type(app.doc.song());
    let mut pick = room;
    ui.horizontal(|ui| {
        ui.label("Reverb room");
        egui::ComboBox::from_id_salt("reverb_room").selected_text(pick.name()).show_ui(ui, |ui| {
            for t in score::ReverbType::ALL {
                ui.selectable_value(&mut pick, t, t.name());
            }
        });
    });
    if pick != room {
        app.doc.edit("reverb room", |s| score::set_reverb_type(s, pick));
        app.push_mix();
    }
    let own = score::attr(&app.doc.song().extra_header, "reverb_time").is_none();
    let mut t = score::reverb_time(app.doc.song());
    let (lo, hi) = score::REVERB_TIME_RANGE;
    ui.horizontal(|ui| {
        let r = ui.add(egui::Slider::new(&mut t, lo..=hi).logarithmic(true).text("decay s").max_decimals(1)).on_hover_text("Seconds the reverb takes to fall 60 dB (reverb_time:); tracks send to it with their Reverb");
        if r.changed() {
            let edit = |s: &mut score::Song| score::set_reverb_time(s, Some(t));
            if r.drag_started() || !r.dragged() {
                app.doc.edit("reverb decay", edit);
            } else {
                app.doc.edit_merge("reverb decay", edit);
            }
            app.push_mix();
        }
        if !own && ui.small_button("room's own").on_hover_text(format!("Back to the {}'s own {:.1} s", room.name(), room.default_time())).clicked() {
            app.doc.edit("reverb decay", |s| score::set_reverb_time(s, None));
            app.push_mix();
        }
    });
}

/// The Mixer tab's body: takes exactly the height it is given.
pub fn mixer_panel(ui: &mut egui::Ui, app: &mut App) {
    let now = ui.input(|i| i.time);
    app.poll_mixer(now);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ui.available_height().max(min_height() * 0.5)), Sense::hover());
    let touch = crate::platform::touch_first();
    let mx = Metrics::get();
    // a body shorter than a whole strip gets one row per track instead, so
    // nothing is ever cut off at the bottom
    app.mixer.compact = rect.height() < mx.strip_min();
    if app.mixer.compact {
        compact_panel(ui, app, rect, mx);
        return;
    }
    let strip_w = if touch { 96.0 } else { 78.0 };
    let master_w = if touch { 132.0 } else { 112.0 };
    let gap = 6.0;
    let master_rect = Rect::from_min_max(Pos2::new(rect.right() - master_w, rect.top()), rect.right_bottom());
    let strips_rect = Rect::from_min_max(rect.left_top(), Pos2::new(master_rect.left() - gap, rect.bottom()));
    let n = app.doc.song().tracks.len();
    app.mixer.fader_rects.clear();
    let mut strips_ui = ui.new_child(egui::UiBuilder::new().max_rect(strips_rect));
    egui::ScrollArea::horizontal().id_salt("mixer_strips").auto_shrink([false, false]).show(&mut strips_ui, |ui| {
        // the viewport's height: a horizontal scroll bar takes some of it
        let h = ui.available_height().min(strips_rect.height()) - 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for ti in 0..n {
                let (r, _) = ui.allocate_exact_size(Vec2::new(strip_w, h), Sense::hover());
                let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(r));
                strip(&mut sui, app, ti, r);
            }
            if n == 0 {
                ui.label(RichText::new("No tracks yet: + Add track in the track list").color(TEXT_DIM));
            }
        });
    });
    let mut mui = ui.new_child(egui::UiBuilder::new().max_rect(master_rect));
    master_strip(&mut mui, app, master_rect);
}

/// What a strip or a row shows of track `ti`.
struct TrackView {
    name: String,
    muted: bool,
    solo: bool,
    sound: String,
    /// vol, pan, reverb, chorus as the keys write them.
    vals: [f32; 4],
    /// The volume and pan lanes' values at the playhead.
    vlane: Option<f32>,
    plane: Option<f32>,
    level: f32,
    hold: f32,
}

impl TrackView {
    fn of(app: &App, ti: usize) -> TrackView {
        let song = app.doc.song();
        let tr = &song.tracks[ti];
        let ins = song.instrument_for_track(tr);
        let sound = match ins {
            Some(i) => i.name.clone(),
            None if tr.is_percussion() => "Drum kit".to_string(),
            None => score::notes::gm_name(tr.program).to_string(),
        };
        let pos = app.play_pos();
        TrackView {
            name: tr.name.clone(),
            muted: matches!(score::attr(&tr.attrs, "mute"), Some("1")),
            solo: matches!(score::attr(&tr.attrs, "solo"), Some("1")),
            sound: format!("{} {sound}", crate::sound_picker::kind_tag(ins)),
            vals: [Ctl::Vol, Ctl::Pan, Ctl::Reverb, Ctl::Chorus].map(|c| c.value(tr).round()),
            vlane: score::Automation::value_at(song.automation_points(ti, "volume"), pos),
            plane: score::Automation::value_at(song.automation_points(ti, "pan"), pos),
            level: app.mixer.levels.get(ti).copied().unwrap_or(0.0),
            hold: app.mixer.holds.get(ti).map(|h| h.0).unwrap_or(0.0),
        }
    }
}

/// The track's name as a button: a tap selects the track.
fn name_button(ui: &mut egui::Ui, app: &mut App, ti: usize, v: &TrackView, rect: Rect) {
    // left-aligned in its rect
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.set_max_width(rect.width());
    let lbl = child.add(egui::Label::new(RichText::new(&v.name).strong().color(if v.muted { TEXT_DIM } else { theme::TEXT })).sense(Sense::click()).truncate().selectable(false));
    if lbl.on_hover_text(format!("{}: tap to select the track ({})", v.name, v.sound)).clicked() {
        app.selected = Some(ti);
        app.grid.col = ti;
        app.roll.selection.clear();
    }
}

/// Pan, reverb and chorus of track `ti` in the three rects, with their
/// gestures (the vertical strip and the compact row share them).
fn knobs(ui: &mut egui::Ui, app: &mut App, ti: usize, v: &TrackView, rects: [Rect; 3]) {
    let (m, resp) = mini_at(ui, rects[0], egui::Id::new(("mix_pan", ti)), if v.plane.is_some() { "auto" } else { "pan" }, v.vals[1], Ctl::Pan.range(), Ctl::Pan.default(), true, v.plane);
    resp.on_hover_text(if v.plane.is_some() { "Pan: its pan lane decides while it exists (orange mark); this is the track's own pan. Double-click: centre" } else { "Pan (double-click: centre)" });
    if let Some(x) = m.value {
        app.mixer_set(ti, Ctl::Pan, x, m.fresh);
    }
    let (m, resp) = mini_at(ui, rects[1], egui::Id::new(("mix_rev", ti)), "rev", v.vals[2], Ctl::Reverb.range(), Ctl::Reverb.default(), false, None);
    resp.on_hover_text("Reverb send: how much of the track goes to the song's reverb (double-click: 0, dry)");
    if let Some(x) = m.value {
        app.mixer_set(ti, Ctl::Reverb, x, m.fresh);
    }
    let (m, resp) = mini_at(ui, rects[2], egui::Id::new(("mix_cho", ti)), "cho", v.vals[3], Ctl::Chorus.range(), Ctl::Chorus.default(), false, None);
    resp.on_hover_text("Chorus send (double-click: 0)");
    if let Some(x) = m.value {
        app.mixer_set(ti, Ctl::Chorus, x, m.fresh);
    }
}

/// A button drawn to fill `rect` exactly (a widget's own size could spill
/// out of a short row): `on` fills it with `on_color`.
fn rect_button(ui: &mut egui::Ui, rect: Rect, id: egui::Id, text: &str, on: bool, on_color: Color32) -> egui::Response {
    let resp = ui.interact(rect, id, Sense::click());
    let fill = if on { on_color } else if resp.hovered() { theme::BORDER } else { theme::PANEL_2 };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), fill);
    let size = (rect.height() * 0.5).clamp(10.0, 15.0);
    p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(size), if on { Color32::BLACK } else { TEXT_DIM });
    resp
}

/// M and S of track `ti` in two rects.
fn mute_solo(ui: &mut egui::Ui, app: &mut App, ti: usize, v: &TrackView, rects: [Rect; 2]) {
    if rect_button(ui, rects[0], egui::Id::new(("mix_mute", ti)), "M", v.muted, theme::WARN).on_hover_text("Mute").clicked() {
        app.toggle_mute(ti);
    }
    if rect_button(ui, rects[1], egui::Id::new(("mix_solo", ti)), "S", v.solo, theme::ACCENT).on_hover_text("Solo").clicked() {
        app.toggle_solo(ti);
    }
}

/// A horizontal level meter in `rect` (the compact rows).
fn hmeter(ui: &egui::Ui, rect: Rect, level: f32, hold: f32) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(2), theme::BG);
    let w = rect.width() * meter_pos(level);
    if w > 0.0 {
        let color = if level >= 1.0 { theme::REC } else if level > 0.5 { theme::ACCENT } else { theme::OK };
        p.rect_filled(Rect::from_min_size(rect.left_top(), Vec2::new(w, rect.height())), CornerRadius::same(2), color);
    }
    if hold > 0.0 {
        let x = rect.left() + rect.width() * meter_pos(hold);
        p.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], Stroke::new(1.5_f32, if hold >= 1.0 { theme::REC } else { theme::TEXT }));
    }
    let x0 = rect.left() + rect.width() * meter_pos(1.0);
    p.line_segment([Pos2::new(x0, rect.top()), Pos2::new(x0, rect.bottom())], Stroke::new(1.0_f32, theme::faint(theme::REC, 110)));
}

/// Track `ti`'s volume as a horizontal slider in `rect` (compact rows).
fn volume_row_slider(ui: &mut egui::Ui, app: &mut App, ti: usize, v: &TrackView, rect: Rect) {
    let (m, resp) = mini_at(ui, rect, egui::Id::new(("mix_vol", ti)), if v.vlane.is_some() { "vol auto" } else { "vol" }, v.vals[0], Ctl::Vol.range(), Ctl::Vol.default(), false, v.vlane);
    app.mixer.fader_rects.push(rect);
    resp.on_hover_text(volume_tip(v));
    if let Some(x) = m.value {
        app.mixer_set(ti, Ctl::Vol, x, m.fresh);
    }
}

fn volume_tip(v: &TrackView) -> String {
    let auto_txt = if v.vlane.is_some() { "\nauto: its volume lane scales it (the mark)" } else { "" };
    format!("Volume {:.0} % (double-click: 100){auto_txt}", v.vals[0])
}

/// Split `r` left to right into pieces of the given widths (the last
/// takes what is left when its width is 0), `gap` apart.
fn split_h(r: Rect, widths: &[f32], gap: f32) -> Vec<Rect> {
    let mut x = r.left();
    widths
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let w = if *w <= 0.0 && i == widths.len() - 1 { (r.right() - x).max(0.0) } else { *w };
            let piece = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new(w, r.height()));
            x += w + gap;
            piece
        })
        .collect()
}

fn strip(ui: &mut egui::Ui, app: &mut App, ti: usize, rect: Rect) {
    let mx = Metrics::get();
    let color = track_color(ti);
    let selected = app.selected == Some(ti);
    let painter = ui.painter().clone();
    painter.rect_filled(rect, CornerRadius::same(6), if selected { theme::faint(color, 34) } else { theme::PANEL });
    painter.rect_filled(Rect::from_min_size(rect.left_top(), Vec2::new(rect.width(), 3.0)), CornerRadius::same(2), color);
    let v = TrackView::of(app, ti);
    let inner = rect.shrink2(Vec2::new(4.0, 5.0));
    let (row_h, small_h, gap) = (mx.row_h, mx.small_h, mx.gap);
    // from the bottom up: M and S, chorus, reverb, pan; then the name at
    // the top, the sound under it when there is room, the fader between
    let ms = Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - row_h), inner.right_bottom());
    let cho = Rect::from_min_size(Pos2::new(inner.left(), ms.top() - gap - small_h), Vec2::new(inner.width(), small_h));
    let rev = cho.translate(Vec2::new(0.0, -(small_h + gap)));
    let pan = rev.translate(Vec2::new(0.0, -(small_h + gap)));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
    name_button(&mut ui, app, ti, &v, Rect::from_min_size(inner.left_top(), Vec2::new(inner.width(), row_h)));
    let mut top = inner.top() + row_h + gap;
    if pan.top() - gap - top - (row_h + gap) >= mx.fader_min + 20.0 {
        let b = egui::Button::new(RichText::new(&v.sound).small().color(theme::TEXT)).fill(theme::PANEL_2).truncate();
        if ui.put(Rect::from_min_size(Pos2::new(inner.left(), top), Vec2::new(inner.width(), row_h)), b).on_hover_text("Change this track's sound").clicked() {
            app.open_picker(ti);
        }
        top += row_h + gap;
    }
    let area = Rect::from_min_max(Pos2::new(inner.left(), top), Pos2::new(inner.right(), pan.top() - gap));
    let touch = crate::platform::touch_first();
    let meter_w = if touch { 12.0 } else { 9.0 };
    let fader_w = if touch { 30.0 } else { 22.0 };
    let meter_r = Rect::from_min_size(Pos2::new(area.left() + 2.0, area.top()), Vec2::new(meter_w, area.height()));
    let fader_r = Rect::from_min_size(Pos2::new(meter_r.right() + 6.0, area.top()), Vec2::new(fader_w, area.height()));
    meter(&ui, meter_r, v.level, v.hold);
    let (m, resp) = fader(&mut ui, fader_r, egui::Id::new(("mix_vol", ti)), v.vals[0], Ctl::Vol.range(), Ctl::Vol.default(), v.vlane, color);
    app.mixer.fader_rects.push(fader_r);
    resp.on_hover_text(volume_tip(&v));
    if let Some(x) = m.value {
        app.mixer_set(ti, Ctl::Vol, x, m.fresh);
    }
    // the value, "auto" and the level in dB beside the fader
    let tx = fader_r.right() + 4.0;
    painter.text(Pos2::new(tx, area.top()), Align2::LEFT_TOP, format!("{:.0}", v.vals[0]), FontId::proportional(11.0), theme::TEXT);
    if v.vlane.is_some() {
        painter.text(Pos2::new(tx, area.top() + 14.0), Align2::LEFT_TOP, "auto", FontId::proportional(10.0), theme::ACCENT_2);
    }
    painter.text(Pos2::new(tx, area.bottom()), Align2::LEFT_BOTTOM, db_short(v.level), FontId::proportional(10.0), TEXT_DIM);
    knobs(&mut ui, app, ti, &v, [pan, rev, cho]);
    let half = split_h(ms, &[(inner.width() - 4.0) / 2.0, 0.0], 4.0);
    mute_solo(&mut ui, app, ti, &v, [half[0], half[1]]);
}

/// A level in whole dB ("−12"), "−∞" for silence.
fn db_short(level: f32) -> String {
    if level > 0.0 { format!("{:.0}", 20.0 * level.log10()) } else { "−∞".into() }
}

/// The output's peak as the master shows it ("pk −3.2").
fn peak_text(app: &App) -> String {
    let peak = app.mixer.out_hold[0].0.max(app.mixer.out_hold[1].0);
    if peak > 0.0 { format!("pk {:.1}", 20.0 * peak.log10()) } else { "pk −∞".into() }
}

/// The master level's fader or slider and its gesture.
fn master_moved(app: &mut App, m: Moved) {
    if let Some(v) = m.value {
        app.master_set(v, m.fresh);
    }
}

fn master_tip(master: f32) -> String {
    format!("Master level {master:.0} % (the song's master:, before the limiter; double-click: 100)")
}

fn limit_tip(app: &App) -> String {
    format!("The master limiter took {} off lately and the chip mix's limiter {} (0 dB: nothing). Lower the master level or a loud track if it stays on.", reduction_text(app.mixer.limit.0), reduction_text(app.mixer.chip_limit.0))
}

/// The clip light in `rect`: lit while latched, a tap clears it.
fn clip_light(ui: &mut egui::Ui, app: &mut App, rect: Rect) {
    let clipped = app.handle.status.clipped.load(Ordering::Relaxed);
    if rect_button(ui, rect, egui::Id::new("mix_clip"), if clipped { "CLIP" } else { "clip" }, clipped, theme::REC).on_hover_text("Lights when the mix would have passed full scale and the master limiter held it; stays lit until you tap it").clicked() {
        app.handle.status.clipped.store(false, Ordering::Relaxed);
    }
}

/// The compact layout for a short dock: the master as a fixed row at the
/// top, then one row per track, scrolling vertically.
fn compact_panel(ui: &mut egui::Ui, app: &mut App, rect: Rect, mx: Metrics) {
    let row_h = mx.row_h;
    let gap = 6.0;
    let master_r = Rect::from_min_size(rect.left_top(), Vec2::new(rect.width(), row_h + 6.0));
    let mut mui = ui.new_child(egui::UiBuilder::new().max_rect(master_r));
    master_row(&mut mui, app, master_r, mx);
    let rows_r = Rect::from_min_max(Pos2::new(rect.left(), master_r.bottom() + 4.0), rect.right_bottom());
    let n = app.doc.song().tracks.len();
    app.mixer.fader_rects.clear();
    let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(rows_r));
    egui::ScrollArea::vertical().id_salt("mixer_rows").auto_shrink([false, false]).show(&mut rui, |ui| {
        let w = ui.available_width();
        for ti in 0..n {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, row_h + 6.0), Sense::hover());
            let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(r));
            track_row(&mut sui, app, ti, r, mx, gap);
        }
        if n == 0 {
            ui.label(RichText::new("No tracks yet: + Add track in the track list").color(TEXT_DIM));
        }
    });
}

/// Widths of a compact row's pieces for a row `w` wide: name, meter,
/// volume, pan, reverb, chorus, M, S.
fn row_widths(w: f32, row_h: f32, gap: f32) -> [f32; 8] {
    let ms = row_h * 1.3;
    let rest = (w - 6.0 - ms * 2.0 - gap * 7.0).max(160.0);
    [rest * 0.17, rest * 0.12, rest * 0.22, rest * 0.17, rest * 0.16, rest * 0.16, ms, ms]
}

fn track_row(ui: &mut egui::Ui, app: &mut App, ti: usize, rect: Rect, mx: Metrics, gap: f32) {
    let color = track_color(ti);
    let painter = ui.painter().clone();
    let selected = app.selected == Some(ti);
    painter.rect_filled(rect.shrink2(Vec2::new(0.0, 1.0)), CornerRadius::same(5), if selected { theme::faint(color, 34) } else { theme::PANEL });
    painter.rect_filled(Rect::from_min_size(rect.left_top() + Vec2::new(0.0, 1.0), Vec2::new(3.0, rect.height() - 2.0)), CornerRadius::same(2), color);
    let v = TrackView::of(app, ti);
    let inner = Rect::from_min_max(Pos2::new(rect.left() + 6.0, rect.top() + 3.0), Pos2::new(rect.right(), rect.bottom() - 3.0));
    let p = split_h(inner, &row_widths(rect.width(), mx.row_h, gap), gap);
    name_button(ui, app, ti, &v, p[0]);
    let meter_r = p[1].shrink2(Vec2::new(0.0, inner.height() * 0.25));
    hmeter(ui, meter_r, v.level, v.hold);
    volume_row_slider(ui, app, ti, &v, p[2]);
    knobs(ui, app, ti, &v, [p[3], p[4], p[5]]);
    mute_solo(ui, app, ti, &v, [p[6], p[7]]);
}

/// The master as one row (compact layout): name, stereo meter, the master
/// slider, the peak, the limiter's reduction and the clip light.
fn master_row(ui: &mut egui::Ui, app: &mut App, rect: Rect, mx: Metrics) {
    let painter = ui.painter().clone();
    painter.rect_filled(rect, CornerRadius::same(5), theme::PANEL);
    painter.rect_filled(Rect::from_min_size(rect.left_top(), Vec2::new(3.0, rect.height())), CornerRadius::same(2), theme::ACCENT);
    let gap = 6.0;
    let inner = Rect::from_min_max(Pos2::new(rect.left() + 6.0, rect.top() + 3.0), Pos2::new(rect.right(), rect.bottom() - 3.0));
    let w = row_widths(rect.width(), mx.row_h, gap);
    // the same columns as the track rows: name, meter, slider; then the
    // texts and the clip light over pan / reverb / chorus / M S
    let p = split_h(inner, &[w[0], w[1], w[2], w[3], w[4], w[5] + w[6] + w[7] + gap * 2.0], gap);
    let master = score::master_percent(app.doc.song());
    ui.put(p[0], egui::Label::new(RichText::new("Master").strong()).selectable(false));
    let m = p[1].shrink2(Vec2::new(0.0, inner.height() * 0.18));
    let (top, bottom) = (Rect::from_min_max(m.left_top(), Pos2::new(m.right(), m.center().y - 1.0)), Rect::from_min_max(Pos2::new(m.left(), m.center().y + 1.0), m.right_bottom()));
    hmeter(ui, top, app.mixer.out[0], app.mixer.out_hold[0].0);
    hmeter(ui, bottom, app.mixer.out[1], app.mixer.out_hold[1].0);
    let (mv, resp) = mini_at(ui, p[2], egui::Id::new("mix_master"), "master", master, (0.0, 200.0), 100.0, false, None);
    resp.on_hover_text(master_tip(master));
    master_moved(app, mv);
    let room = score::reverb_type(app.doc.song());
    ui.put(p[3], egui::Label::new(RichText::new(peak_text(app)).small().color(TEXT_DIM)).selectable(false)).on_hover_text(format!("The output's peak lately, in dB of full scale. Reverb: {} {:.1} s (Song tab)", room.name(), score::reverb_time(app.doc.song())));
    let lim = app.mixer.limit.0.min(app.mixer.chip_limit.0);
    let lt = limit_tip(app);
    ui.put(p[4], egui::Label::new(RichText::new(format!("limit {}", reduction_text(lim))).small().color(if lim < 0.9999 { theme::ACCENT } else { TEXT_DIM })).selectable(false)).on_hover_text(lt);
    clip_light(ui, app, p[5]);
}

fn master_strip(ui: &mut egui::Ui, app: &mut App, rect: Rect) {
    let mx = Metrics::get();
    let painter = ui.painter().clone();
    painter.rect_filled(rect, CornerRadius::same(6), theme::PANEL);
    painter.rect_filled(Rect::from_min_size(rect.left_top(), Vec2::new(rect.width(), 3.0)), CornerRadius::same(2), theme::ACCENT);
    let inner = rect.shrink2(Vec2::new(5.0, 5.0));
    let (row_h, gap) = (mx.row_h, mx.gap);
    let master = score::master_percent(app.doc.song());
    let row = |k: f32| Rect::from_min_size(Pos2::new(inner.left(), inner.top() + k * (row_h + gap)), Vec2::new(inner.width(), row_h));
    ui.put(row(0.0), egui::Label::new(RichText::new("Master").strong()).selectable(false));
    let room = score::reverb_type(app.doc.song());
    ui.put(row(1.0), egui::Label::new(RichText::new(format!("{} {:.1} s", room.name(), score::reverb_time(app.doc.song()))).small().color(TEXT_DIM)).selectable(false)).on_hover_text("The song's reverb room and decay (Song tab)");
    // from the bottom: the clip light, the chip limiter; the fader between
    let clip_r = Rect::from_min_max(Pos2::new(inner.left(), inner.bottom() - row_h), inner.right_bottom());
    let chips_r = clip_r.translate(Vec2::new(0.0, -(row_h + gap)));
    let area = Rect::from_min_max(Pos2::new(inner.left(), row(1.0).bottom() + gap), Pos2::new(inner.right(), chips_r.top() - gap));
    let touch = crate::platform::touch_first();
    let mw = if touch { 10.0 } else { 8.0 };
    let fader_w = if touch { 30.0 } else { 22.0 };
    let ml = Rect::from_min_size(Pos2::new(area.left() + 2.0, area.top()), Vec2::new(mw, area.height()));
    let mr = Rect::from_min_size(Pos2::new(ml.right() + 2.0, area.top()), Vec2::new(mw, area.height()));
    meter(ui, ml, app.mixer.out[0], app.mixer.out_hold[0].0);
    meter(ui, mr, app.mixer.out[1], app.mixer.out_hold[1].0);
    let fr = Rect::from_min_size(Pos2::new(mr.right() + 6.0, area.top()), Vec2::new(fader_w, area.height()));
    let (m, resp) = fader(ui, fr, egui::Id::new("mix_master"), master, (0.0, 200.0), 100.0, None, theme::ACCENT);
    resp.on_hover_text(master_tip(master));
    master_moved(app, m);
    // four short texts in a column right of the fader, top and bottom pairs
    // (the strip's minimum height leaves room for all four)
    let tx = fr.right() + 4.0;
    let lim = app.mixer.limit.0.min(app.mixer.chip_limit.0);
    let font = FontId::proportional(10.0);
    painter.text(Pos2::new(tx, area.top()), Align2::LEFT_TOP, format!("{master:.0} %"), FontId::proportional(11.0), theme::TEXT);
    painter.text(Pos2::new(tx, area.top() + 15.0), Align2::LEFT_TOP, peak_text(app), font.clone(), TEXT_DIM);
    painter.text(Pos2::new(tx, area.bottom() - 13.0), Align2::LEFT_BOTTOM, "limit", font.clone(), TEXT_DIM);
    painter.text(Pos2::new(tx, area.bottom()), Align2::LEFT_BOTTOM, reduction_text(lim), font, if lim < 0.9999 { theme::ACCENT } else { TEXT_DIM });
    let lt = limit_tip(app);
    ui.put(chips_r, egui::Label::new(RichText::new(format!("chips {}", reduction_text(app.mixer.chip_limit.0))).small().color(TEXT_DIM)).selectable(false)).on_hover_text(lt);
    clip_light(ui, app, clip_r);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(preset: &str) -> App {
        let (_eng, handle) = engine::create(48000, 256, None);
        let mut app = App::new(handle, "none".into());
        app.load_song(engine::presets::new_song(preset), None, String::new());
        app
    }

    #[test]
    fn a_gesture_is_one_undo_step_and_writes_the_track_keys() {
        let mut app = app("nes");
        let before = app.doc.undo_labels().count();
        app.mixer_set(0, Ctl::Vol, 90.0, true);
        app.mixer_set(0, Ctl::Vol, 80.0, false);
        app.mixer_set(0, Ctl::Vol, 70.0, false);
        assert_eq!(app.doc.undo_labels().count(), before + 1, "one drag, one step");
        assert_eq!(score::attr(&app.doc.song().tracks[0].attrs, "vol"), Some("70"));
        // a second gesture with the same control is a step of its own, also
        // when its press does not move the value yet
        app.mixer_set(0, Ctl::Vol, 70.0, true);
        app.mixer_set(0, Ctl::Vol, 60.0, false);
        assert_eq!(app.doc.undo_labels().count(), before + 2);
        app.doc.undo();
        assert_eq!(score::attr(&app.doc.song().tracks[0].attrs, "vol"), Some("70"));
        // sends and the default
        app.mixer_set(1, Ctl::Reverb, 35.0, true);
        assert_eq!(score::attr(&app.doc.song().tracks[1].attrs, "reverb"), Some("35"));
        app.mixer_set(1, Ctl::Reverb, 0.0, true);
        assert_eq!(score::attr(&app.doc.song().tracks[1].attrs, "reverb"), None, "0 is no key at all");
        app.master_set(150.0, true);
        assert_eq!(score::master_percent(app.doc.song()), 150.0);
        app.master_set(100.0, true);
        assert_eq!(score::attr(&app.doc.song().extra_header, "master"), None);
    }

    #[test]
    fn mute_and_solo_are_the_track_lists() {
        let mut app = app("gm");
        app.toggle_solo(1);
        assert_eq!(score::attr(&app.doc.song().tracks[1].attrs, "solo"), Some("1"));
        assert_eq!(app.doc.undo_labels().next(), Some("solo"));
        let mutes = engine::effective_mutes(app.doc.song());
        assert!(mutes.iter().enumerate().all(|(i, m)| *m == (i != 1)), "{mutes:?}");
        app.toggle_mute(0);
        assert_eq!(score::attr(&app.doc.song().tracks[0].attrs, "mute"), Some("1"));
        app.toggle_mute(0);
        assert_eq!(score::attr(&app.doc.song().tracks[0].attrs, "mute"), None);
    }

    /// The panel itself: a strip per track, and a press-drag-release on a
    /// fader is one undo step that changes `vol=`.
    #[test]
    fn the_strips_follow_the_tracks_and_a_fader_drag_is_one_step() {
        let mut app = app("nes");
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut frame = |app: &mut App, events: Vec<egui::Event>| {
            time += 1.0 / 60.0;
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 400.0))), time: Some(time), events, ..Default::default() };
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| mixer_panel(ui, app));
            });
        };
        frame(&mut app, vec![]);
        assert_eq!(app.mixer.fader_rects.len(), app.doc.song().tracks.len());
        app.add_track();
        frame(&mut app, vec![]);
        assert_eq!(app.mixer.fader_rects.len(), app.doc.song().tracks.len(), "a new track gets a strip");
        let r = app.mixer.fader_rects[0];
        let before = app.doc.undo_labels().count();
        let press = |p: Pos2, pressed: bool| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let start = Pos2::new(r.center().x, r.top() + r.height() * 0.4);
        frame(&mut app, vec![egui::Event::PointerMoved(start), press(start, true)]);
        for k in 1..=6 {
            frame(&mut app, vec![egui::Event::PointerMoved(Pos2::new(start.x, start.y + k as f32 * 8.0))]);
        }
        let end = Pos2::new(start.x, start.y + 48.0);
        frame(&mut app, vec![press(end, false)]);
        frame(&mut app, vec![]);
        assert_eq!(app.doc.undo_labels().count(), before + 1, "{:?}", app.doc.undo_labels().take(4).collect::<Vec<_>>());
        assert_eq!(app.doc.undo_labels().next(), Some("mixer volume"));
        let vol: f32 = score::attr(&app.doc.song().tracks[0].attrs, "vol").unwrap().parse().unwrap();
        assert!(vol < 100.0, "dragged down: {vol}");
    }

    #[test]
    fn assist_tracks_on_a_gm_song_start_with_a_little_room_and_on_a_chip_song_dry() {
        for (preset, want) in [("gm", Some("20")), ("nes", None)] {
            let mut app = app(preset);
            app.assist.progression = "Am F C G".into();
            app.assist.bars = (1, 4);
            app.generate_accompaniment();
            let comp = app.doc.song().tracks.iter().find(|t| t.name == "Comp").expect("a comp track");
            assert_eq!(score::attr(&comp.attrs, "reverb"), want, "{preset}");
        }
    }

    /// Run the panel in a window of `h` points and return the volume
    /// controls' rects and whether it was compact.
    fn panel_at(app: &mut App, ctx: &egui::Context, h: f32, time: f64, events: Vec<egui::Event>) {
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, h))), time: Some(time), events, ..Default::default() };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| mixer_panel(ui, app));
        });
    }

    /// A body shorter than a whole strip is drawn compact, so a strip is
    /// never cut off; taller, the strips keep at least their shortest fader.
    #[test]
    fn a_short_body_turns_compact_and_a_strip_is_never_cut_off() {
        let mut app = app("gm");
        let ctx = egui::Context::default();
        let mx = Metrics::get();
        let mut t = 0.0;
        let mut seen = (false, false);
        for h in (60..520).step_by(10) {
            t += 0.02;
            panel_at(&mut app, &ctx, h as f32, t, vec![]);
            panel_at(&mut app, &ctx, h as f32, t + 0.01, vec![]);
            let body = h as f32 - 16.0; // the central panel's margins
            seen = (seen.0 || app.mixer.compact, seen.1 || !app.mixer.compact);
            if app.mixer.compact {
                assert!(body < mx.strip_min() + 1.0, "{h}: compact although a strip fits");
            } else {
                for r in &app.mixer.fader_rects {
                    assert!(r.height() >= mx.fader_min - 0.5, "{h}: a fader of {} pt", r.height());
                    assert!(r.bottom() <= h as f32, "{h}: the strip runs off the bottom");
                }
            }
        }
        assert_eq!(seen, (true, true), "both layouts drawn");
    }

    /// The compact rows: a drag on a volume slider is one undo step, as on
    /// a fader.
    #[test]
    fn a_compact_volume_drag_is_one_step() {
        let mut app = app("gm");
        let ctx = egui::Context::default();
        panel_at(&mut app, &ctx, 110.0, 0.0, vec![]);
        panel_at(&mut app, &ctx, 110.0, 0.02, vec![]);
        assert!(app.mixer.compact);
        assert_eq!(app.mixer.fader_rects.len(), app.doc.song().tracks.len());
        let r = app.mixer.fader_rects[0];
        let before = app.doc.undo_labels().count();
        let press = |p: Pos2, pressed: bool| egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        let start = Pos2::new(r.left() + r.width() * 0.6, r.center().y);
        let mut t = 0.1;
        panel_at(&mut app, &ctx, 110.0, t, vec![egui::Event::PointerMoved(start), press(start, true)]);
        for k in 1..=6 {
            t += 0.02;
            panel_at(&mut app, &ctx, 110.0, t, vec![egui::Event::PointerMoved(Pos2::new(start.x - k as f32 * 6.0, start.y))]);
        }
        panel_at(&mut app, &ctx, 110.0, t + 0.02, vec![press(Pos2::new(start.x - 36.0, start.y), false)]);
        assert_eq!(app.doc.undo_labels().count(), before + 1);
        assert_eq!(app.doc.undo_labels().next(), Some("mixer volume"));
        let vol: f32 = score::attr(&app.doc.song().tracks[0].attrs, "vol").unwrap().parse().unwrap();
        assert!(vol < 100.0, "{vol}");
    }

    #[test]
    fn the_meter_scale_is_in_decibels() {
        assert_eq!(meter_pos(0.0), 0.0);
        assert!((meter_pos(1.0) - 60.0 / 66.0).abs() < 1e-4);
        assert!(meter_pos(0.5) < meter_pos(1.0) && meter_pos(0.001) == 0.0);
    }
}
