//! Piano roll: time on X (ticks), pitch on Y. Mouse: click empty space adds a
//! note on the selected track, click a note selects it (Shift or Ctrl toggles
//! it in the selection), drag moves every selected note, drag the right edge
//! resizes them, click the bar header seeks. A drag is decided where the
//! button went down (not where egui's drag threshold is crossed); Ctrl+drag
//! on an unselected note adds it first. Drag on empty space draws a
//! selection box (Shift adds, Ctrl toggles); middle-drag or Alt+drag pans.
//! On a touch screen one finger on empty space pans unless the Select toggle
//! in the header is on, which makes it draw the box.
//!
//! Zoom: Ctrl+wheel scales time about the pointer (`WHEEL_ZOOM_STEP` a
//! notch), Ctrl+Shift+wheel or Alt+wheel scales the rows about the pointer's
//! pitch. A two-finger pinch scales time with its horizontal spread and rows
//! with its vertical spread while it pans, and touch builds have − / + / Fit
//! buttons in the header.

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use engine::theory::Key;
use score::{Note, Song, Tick, PPQ};
use std::collections::HashSet;

pub struct RollView {
    pub px_per_beat: f32,
    pub row_h: f32,
    pub scroll_x: f32,
    pub scroll_pitch: f32,
    /// Runtime flag: scroll with the playhead now (a manual time scroll clears it).
    pub follow: bool,
    /// The user's choice (transport Follow button); restores `follow` on play.
    pub follow_pref: bool,
    /// Selected note indices in the selected track.
    pub selection: HashSet<usize>,
    /// Active loop range in played ticks, drawn in the header.
    pub loop_range: Option<(Tick, Tick)>,
    drag: Option<Drag>,
    /// Note under the last right-click (for the context menu).
    ctx_note: Option<usize>,
    /// Tick under the last right-click on empty space (paste / select bar menu).
    ctx_empty: Option<Tick>,
    /// Bar start under the last right-click (long press) on the bar header:
    /// the tempo menu, with the bpm being edited in it.
    ctx_header: Option<Tick>,
    tempo_buf: f64,
    /// The signature being edited in a bar header's menu.
    time_buf: score::TimeSig,
    /// The app has a clip to paste; set by the caller every frame.
    pub can_paste: bool,
    /// Drag on empty space draws a selection box (the header's Select toggle).
    /// Always the case with a mouse; on a touch screen it replaces panning.
    pub select_mode: bool,
    /// Song key and whether to tint its scale rows; set by the caller every frame.
    pub key: Option<Key>,
    pub shade_scale: bool,
    /// A seek happened (◀◀, Home / End, a section): put this tick at 10 % from
    /// the left on the next frame, even with Follow off. Taken by `show`.
    pub reveal_at: Option<Tick>,
    /// Size of the note area at the last frame, in points (for `reveal`).
    pub view: Vec2,
    /// Volume automation lane under the velocity lane (the lane's Vol button,
    /// View > Volume lane).
    pub show_volume: bool,
    /// Pan automation lane under the volume lane (the Pan button, View > Pan lane).
    pub show_pan: bool,
    /// An automation point being dragged (or placed by a drag on empty lane).
    auto_drag: Option<AutoDrag>,
    /// A drag that started in the velocity lane: it sets velocities until
    /// the button is released, wherever the pointer goes.
    vel_drag: bool,
    /// The pointer rests on a selected note (the status bar hint says what a drag does).
    pub hover_selected: bool,
    /// Draw the other tracks' notes faintly behind the selected track's
    /// (View > Ghost notes); only tracks of the same kind (drums with drums).
    pub show_ghosts: bool,
    /// The song's `repeat=` map, set by the caller every frame. The time
    /// axis is played time: a repeated section's later passes are drawn as
    /// ghosted copies, and a tick under the pointer in one of them is the
    /// written tick it repeats (edits land in the written bars).
    pub repeats: engine::arrange::RepeatMap,
    /// Snap time, set by the caller every frame: a click places a note on
    /// the grid and a drag moves notes by whole grid steps; off, both use
    /// the exact tick under the pointer (resizing keeps the grid).
    pub snap_time: bool,
    /// Notes a snap just moved (record stop, Snap key on a drawn or stepped
    /// note): outlined in the accent colour with a ghost where they were,
    /// fading out over [`MARK_FADE`].
    pub marks: Vec<SnapMark>,
    /// The document revision the marks belong to: any other edit clears them.
    marks_rev: u64,
    /// A tutorial step's guide notes on the selected track that no real
    /// note matches yet, set by the caller every frame: dashed outlines in
    /// the accent colour, no fill; a click inside one adds exactly it.
    pub guide: Vec<Note>,
    /// The guide outlines as drawn this frame (screen rects, not clipped)
    /// and the note area they must be in to be seen.
    pub guide_rects: Vec<Rect>,
    pub note_area: Rect,
    /// Screen x range of the guide outlines on screen, for the tutorial
    /// window to stay clear of; None when none is visible.
    pub guide_span: Option<(f32, f32)>,
    /// A range [`RollView::reveal_keep`] keeps in view while the view
    /// changes size (first layout, a smaller window), until the user scrolls.
    keep: Option<Keep>,
}

/// What `reveal_keep` revealed: the range, and the view and scroll it left.
#[derive(Clone, Copy)]
struct Keep {
    lo: Tick,
    hi: Tick,
    plo: u8,
    phi: u8,
    view: Vec2,
    sx: f32,
    sp: f32,
}

/// A note a snap moved, for the roll's highlight.
#[derive(Clone, Debug)]
pub struct SnapMark {
    pub track: usize,
    pub old: Note,
    pub new: Note,
    pub since: std::time::Instant,
}

/// How long a moved note stays highlighted.
pub const MARK_FADE: std::time::Duration = std::time::Duration::from_secs(3);

/// An automation point under the pointer: its lane, the point it started
/// as (None: a new one) and where it is now.
#[derive(Clone, Copy)]
struct AutoDrag {
    param: &'static str,
    orig: Option<usize>,
    t: Tick,
    v: f32,
}

/// Row height range in points (View > Zoom rows, pinch, the touch buttons).
pub const ROW_H_MIN: f32 = 6.0;
pub const ROW_H_MAX: f32 = 40.0;
/// Time (Ctrl+wheel) or rows (Ctrl+Shift+wheel) scale by this per wheel notch.
pub const WHEEL_ZOOM_STEP: f32 = 1.15;
/// Rows the touch Fit button sets: a fingertip.
pub const FIT_ROW_H: f32 = 36.0;
/// Narrowest grid step after Fit, in points.
const FIT_STEP_PX: f32 = 28.0;

#[derive(Clone, Copy)]
enum DragKind {
    Pan,
    Move,
    Resize,
    /// Selection box; how it combines with the current selection.
    Marquee(Combine),
    /// A second finger came down: the pinch drives the view, and the drag of
    /// the first finger does nothing until it lifts (no move, no box).
    Pinch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Combine {
    Replace,
    Add,
    Toggle,
}

#[derive(Clone, Copy)]
struct Drag {
    kind: DragKind,
    origin: Pos2,
    /// Pointer now (selection box corner).
    cur: Pos2,
    dt: i64,
    dp: i32,
}

/// Indices of the notes that overlap played ticks `t0..t1` (any overlap, in
/// any pass of a repeat) with a pitch in `p_lo..=p_hi`.
/// A drawn copy counts at its pass's pitch: a play-order pass transposed
/// `+2` draws (and is hit) two semitones up, except on a drum track (`drums`).
pub fn notes_in_rect(notes: &[Note], map: &engine::arrange::RepeatMap, drums: bool, t0: Tick, t1: Tick, p_lo: u8, p_hi: u8) -> Vec<usize> {
    notes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            map.copies_in(n.start).any(|(c, seg)| {
                let p = n.pitch as i32 + if drums { 0 } else { seg.transpose as i32 };
                p >= p_lo as i32 && p <= p_hi as i32 && c < t1 && c + n.dur.max(1) > t0
            })
        })
        .map(|(i, _)| i)
        .collect()
}

impl Default for RollView {
    fn default() -> Self {
        RollView { px_per_beat: 48.0, row_h: if crate::platform::touch_first() { 18.0 } else { 10.0 }, scroll_x: 0.0, scroll_pitch: 84.0, follow: true, follow_pref: true, selection: HashSet::new(), loop_range: None, drag: None, ctx_note: None, ctx_empty: None, ctx_header: None, tempo_buf: 120.0, time_buf: score::TimeSig::default(), can_paste: false, select_mode: false, key: None, shade_scale: true, reveal_at: None, view: Vec2::new(800.0, 500.0), show_volume: false, show_pan: false, auto_drag: None, vel_drag: false, hover_selected: false, show_ghosts: true, repeats: Default::default(), snap_time: true, marks: Vec::new(), marks_rev: 0, guide: Vec::new(), guide_rects: Vec::new(), note_area: Rect::NOTHING, guide_span: None, keep: None }
    }
}

/// Width of the key column: wider once every white key shows its name.
fn key_w(row_h: f32) -> f32 {
    if row_h >= 14.0 { 52.0 } else { 44.0 }
}
const HEADER_H: f32 = 18.0;

/// Harmony overlay: chord label per bar, out-of-key notes of the selected track.
pub struct Annotations {
    pub chords: Vec<(u32, String)>,
    pub out_of_key: HashSet<usize>,
}

#[derive(Debug)]
pub enum RollAction {
    None,
    Seek(Tick),
    AddNote { start: Tick, pitch: u8 },
    MoveSelected { dt: i64, dp: i32 },
    ResizeSelected { ddur: i64 },
    DeleteNote(usize),
    /// (note index, new velocity) pairs from the velocity lane.
    SetVelocity(Vec<(usize, u8)>),
    /// Set (Some) or clear (None) an effect on the selection.
    SetEffect { key: String, value: Option<String> },
    /// Copy / cut the selection to the clipboard.
    Copy,
    Cut,
    /// Paste the clip with its bar start at this tick.
    Paste(Tick),
    /// Place or change (Some bpm) or remove (None) the tempo change at this tick.
    SetTempo { tick: Tick, bpm: Option<f64> },
    /// Set (Some) or remove (None) the time signature from written bar `bar` on.
    SetTimeSig { bar: u32, sig: Option<score::TimeSig> },
    /// New automation points of the selected track for lane `param`
    /// (`volume`, `pan`), with the undo label.
    SetLanePoints { param: &'static str, points: Vec<(Tick, f32)>, label: &'static str },
    /// A click inside a guide note's outline: add exactly this note.
    AddGuide(Note),
}

/// An automation lane of the roll: its parameter, label, value range and
/// the value a track without points has.
#[derive(Clone, Copy)]
struct LaneSpec {
    param: &'static str,
    label: &'static str,
    lo: f32,
    hi: f32,
    /// Guide lines drawn across the lane.
    guides: [f32; 2],
}

const VOL_LANE: LaneSpec = LaneSpec { param: "volume", label: "vol", lo: 0.0, hi: 100.0, guides: [50.0, 100.0] };
const PAN_LANE: LaneSpec = LaneSpec { param: "pan", label: "pan", lo: -100.0, hi: 100.0, guides: [0.0, 0.0] };

impl LaneSpec {
    /// The value under a track with no points: full volume, or its `pan=`.
    fn rest(&self, song: &Song, track: usize) -> f32 {
        match self.param {
            "pan" => song.tracks.get(track).map(|t| engine::playable::track_pan(t) * 100.0).unwrap_or(0.0),
            _ => 100.0,
        }
    }

    /// A value as the drag label shows it.
    fn show(&self, v: f32) -> String {
        match self.param {
            "pan" if v.round() == 0.0 => "C".into(),
            "pan" => format!("{} {:.0}", if v < 0.0 { "L" } else { "R" }, v.abs()),
            _ => format!("{v:.0} %"),
        }
    }
}

/// The tempo menu of a bar header (roll and grid): the bpm from `tick` on,
/// − / + 5 buttons, and Set / Remove. `buf` holds the value being edited.
/// Returns what to do when a button was pressed (and closes the menu).
pub fn tempo_menu(ui: &mut egui::Ui, song: &Song, tick: Tick, buf: &mut f64) -> Option<Option<f64>> {
    let bar = song.bar_beat(tick).0;
    let existing = tick > 0 && song.tempos.iter().any(|t| t.tick == tick);
    let mut out = None;
    let h = if crate::platform::touch_first() { 32.0 } else { 0.0 };
    ui.label(egui::RichText::new(format!("bar {bar} · plays at {} bpm", fmt_bpm(song.bpm_at(tick)))).small().weak());
    ui.horizontal(|ui| {
        if ui.add(egui::Button::new("−5").min_size(Vec2::new(h, h))).clicked() {
            *buf = (*buf - 5.0).max(20.0);
        }
        ui.add(egui::DragValue::new(buf).range(20.0..=400.0).speed(0.5).suffix(" bpm").max_decimals(1));
        if ui.add(egui::Button::new("+5").min_size(Vec2::new(h, h))).clicked() {
            *buf = (*buf + 5.0).min(400.0);
        }
    });
    let set = if tick == 0 { "Set the start tempo" } else if existing { "Change the tempo here" } else { "Tempo change here" };
    if ui.add(egui::Button::new(set).min_size(Vec2::new(0.0, h))).clicked() {
        out = Some(Some(*buf));
        ui.close();
    }
    if existing && ui.add(egui::Button::new("Remove this tempo change").min_size(Vec2::new(0.0, h))).clicked() {
        out = Some(None);
        ui.close();
    }
    out
}

/// The bar lines drawn from `lo` to `hi` (drawn ticks): (drawn tick,
/// written bar, pass, signature). Without repeats or an order the written
/// bars; with them each segment's bars where it is drawn; past the end of
/// a play order's drawn axis nothing.
pub fn drawn_bars(song: &Song, rm: &engine::arrange::RepeatMap, lo: Tick, hi: Tick) -> Vec<(Tick, u32, u32, score::TimeSig)> {
    if rm.is_identity() {
        return song.bar_lines(lo, hi).into_iter().map(|(b, t, s)| (t, b, 0, s)).collect();
    }
    let mut out = Vec::new();
    for seg in rm.segments() {
        if seg.end() <= lo || seg.at >= hi {
            continue;
        }
        let from = seg.lo + lo.saturating_sub(seg.at);
        let to = seg.lo.saturating_add(hi - seg.at).min(seg.hi);
        for (b, t, sig) in song.bar_lines(song.bar_start(from), to) {
            if t >= seg.lo && t < seg.hi && seg.played_at(t) >= lo {
                out.push((seg.played_at(t), b, seg.pass, sig));
            }
        }
    }
    out.sort_by_key(|b| b.0);
    out.dedup_by_key(|b| b.0);
    out
}

/// The time signature part of a bar header's menu (roll and grid): the
/// numerator 1 to 16, the denominator 2, 4, 8 or 16, and Set / Remove.
/// Returns Some(Some(sig)) to set it from the bar, Some(None) to remove the
/// change there.
pub fn time_menu(ui: &mut egui::Ui, song: &Song, tick: Tick, buf: &mut score::TimeSig) -> Option<Option<score::TimeSig>> {
    let bar = song.bar_at(tick);
    let existing = bar > 1 && song.time_changes.iter().any(|c| c.bar == bar);
    let h: f32 = if crate::platform::touch_first() { 32.0 } else { 0.0 };
    let mut out = None;
    ui.label(egui::RichText::new(format!("bar {bar} · in {}", song.sig_at_bar(bar))).small().weak());
    ui.horizontal(|ui| {
        let mut n = buf.num.clamp(1, 16);
        ui.add(egui::DragValue::new(&mut n).range(1..=16).speed(0.1));
        buf.num = n;
        ui.label("/");
        for d in [2u8, 4, 8, 16] {
            if ui.add(egui::Button::selectable(buf.den == d, d.to_string()).min_size(Vec2::new(h.max(22.0), h))).clicked() {
                buf.den = d;
            }
        }
    });
    let set = if bar == 1 { "Time signature of the song" } else if existing { "Change the signature here" } else { "Time signature change here" };
    if ui.add(egui::Button::new(set).min_size(Vec2::new(0.0, h))).on_hover_text("From this bar on, until the next change; the notes keep their place and the bar lines after it move").clicked() {
        out = Some(Some(*buf));
        ui.close();
    }
    if existing && ui.add(egui::Button::new("Remove this time change").min_size(Vec2::new(0.0, h))).clicked() {
        out = Some(None);
        ui.close();
    }
    out
}

/// A bpm as the header and the undo labels show it: `170`, `92.5`.
pub fn fmt_bpm(bpm: f64) -> String {
    if (bpm - bpm.round()).abs() < 0.05 { format!("{:.0}", bpm) } else { format!("{bpm:.1}") }
}

/// The pitch belongs to the key's scale.
pub fn in_scale(key: &Key, pitch: u8) -> bool {
    key.in_scale(pitch)
}

/// A header label on its own dark ground, so the bar numbers it lies over
/// (narrow bars) do not run into it; clipped to its header box `clip`.
fn label_on(painter: &egui::Painter, at: Pos2, text: String, color: Color32, clip: Rect) {
    let g = painter.layout_no_wrap(text, FontId::proportional(11.0), color);
    let bg = Rect::from_min_size(at - Vec2::new(2.0, 0.0), g.size() + Vec2::new(4.0, 0.0)).intersect(clip);
    if bg.is_positive() {
        let p = painter.with_clip_rect(clip);
        p.rect_filled(bg, CornerRadius::same(2), Color32::from_rgb(28, 34, 48));
        p.galley(at, g, color);
    }
}

/// How strongly the roll shades pitch `p`'s row in key `k`: the tonic
/// most, the scale's notes, then (fainter) notes judged in key that are not
/// in the scale (minor's raised sixth and seventh); chromatic shades only
/// its tonic.
pub fn scale_alpha(k: &Key, p: u8) -> u8 {
    if is_tonic(k, p) {
        34
    } else if k.mode == engine::theory::Mode::Chromatic {
        0
    } else if in_scale(k, p) {
        18
    } else if k.in_key(p) {
        8
    } else {
        0
    }
}

/// The pitch is the key's tonic (any octave).
pub fn is_tonic(key: &Key, pitch: u8) -> bool {
    pitch % 12 == key.tonic
}

fn is_black(p: u8) -> bool {
    matches!(p % 12, 1 | 3 | 6 | 8 | 10)
}

pub const PALETTE: [Color32; 8] = crate::theme::TRACK_COLORS;
const VEL_H: f32 = 56.0;
/// Height of the volume automation lane.
const AUTO_H: f32 = 64.0;

/// A lane's points with a dragged point applied: the original removed, the
/// new position replacing any point on the same tick, sorted.
fn apply_auto_drag(points: &[(Tick, f32)], d: Option<AutoDrag>) -> Vec<(Tick, f32)> {
    let mut pts = points.to_vec();
    if let Some(d) = d {
        if let Some(i) = d.orig.filter(|i| *i < pts.len()) {
            pts.remove(i);
        }
        pts.retain(|p| p.0 != d.t);
        pts.push((d.t, d.v));
        pts.sort_by_key(|p| p.0);
    }
    pts
}

/// This frame's zoom from the raw input: wheel notches with Ctrl for time
/// and with Ctrl+Shift for rows (8 points, a line or a page is a notch), and
/// a trackpad pinch's factor.
fn wheel_zoom(ui: &egui::Ui) -> (f32, f32, f32) {
    ui.input(|i| {
        let (mut time, mut rows, mut pinch) = (0.0, 0.0, 1.0);
        for e in &i.events {
            match e {
                egui::Event::MouseWheel { unit, delta, modifiers } if modifiers.ctrl || modifiers.command => {
                    let d = delta.x + delta.y;
                    let n = if *unit == egui::MouseWheelUnit::Point { d / 8.0 } else { d };
                    if modifiers.shift {
                        rows += n;
                    } else {
                        time += n;
                    }
                }
                egui::Event::Zoom(f) => pinch *= f,
                _ => {}
            }
        }
        (time, rows, pinch)
    })
}

impl RollView {
    /// Scale the row height by `f`, keeping the pitch at `anchor_y` points
    /// below the top of the note area where it is.
    pub fn zoom_rows(&mut self, f: f32, anchor_y: f32) {
        let pitch = self.scroll_pitch - anchor_y / self.row_h;
        self.row_h = (self.row_h * f).clamp(ROW_H_MIN, ROW_H_MAX);
        self.scroll_pitch = (pitch + anchor_y / self.row_h).clamp(12.0, 127.0);
    }

    /// Scale time by `f`, keeping the tick at `anchor_x` points from the left
    /// of the note area where it is.
    pub fn zoom_time(&mut self, f: f32, anchor_x: f32) {
        let tick = self.scroll_x + anchor_x / self.px_per_beat * PPQ as f32;
        self.px_per_beat = (self.px_per_beat * f).clamp(8.0, 400.0);
        self.scroll_x = (tick - anchor_x / self.px_per_beat * PPQ as f32).max(0.0);
    }

    /// Height of the note area at the last frame (zoom anchors).
    pub fn view_height(&self) -> f32 {
        self.view.y
    }

    /// Finger-sized rows and grid steps at least `FIT_STEP_PX` wide (the touch
    /// Fit button), keeping the middle of the view in place.
    pub fn fit_fingers(&mut self, quant: Tick) {
        self.zoom_rows(FIT_ROW_H / self.row_h, self.view.y * 0.5);
        let want = (FIT_STEP_PX * PPQ as f32 / quant.max(1) as f32).clamp(8.0, 400.0);
        self.zoom_time(want / self.px_per_beat, 0.0);
    }

    /// Scroll so ticks `lo..hi` and pitches `pitch_lo..=pitch_hi` are on screen
    /// (after an undo or redo). A tick range already fully visible is left
    /// alone; one that fits is centred, a longer one starts at 10 % of the
    /// width. Pitches out of view are centred. Follow is not touched.
    pub fn reveal(&mut self, lo: Tick, hi: Tick, pitch_lo: u8, pitch_hi: u8) {
        let px_per_tick = self.px_per_beat / PPQ as f32;
        let vis = self.view.x / px_per_tick;
        // written ticks to the played-time axis (the first pass)
        let (lo, hi) = (self.repeats.to_played(lo), self.repeats.to_played(lo) + (hi.max(lo + 1) - lo));
        let (lo, hi) = (lo as f32, hi as f32);
        if lo < self.scroll_x || hi > self.scroll_x + vis {
            self.scroll_x = if hi - lo <= vis * 0.8 { (lo + hi) * 0.5 - vis * 0.5 } else { lo - vis * 0.1 }.max(0.0);
        }
        let rows = self.view.y / self.row_h;
        let (plo, phi) = (pitch_lo.min(pitch_hi) as f32, pitch_lo.max(pitch_hi) as f32 + 1.0);
        if phi > self.scroll_pitch || plo < self.scroll_pitch - rows {
            self.scroll_pitch = ((plo + phi) * 0.5 + rows * 0.5).clamp(12.0, 127.0);
        }
    }

    /// [`RollView::reveal`], and keep doing it whenever the note area
    /// changes size, until the user scrolls or [`RollView::stop_keep`].
    /// A step's guide notes use this: the step may start before the roll
    /// knows its size, and the window may get smaller.
    pub fn reveal_keep(&mut self, lo: Tick, hi: Tick, pitch_lo: u8, pitch_hi: u8) {
        self.reveal(lo, hi, pitch_lo, pitch_hi);
        self.keep = Some(Keep { lo, hi, plo: pitch_lo, phi: pitch_hi, view: self.view, sx: self.scroll_x, sp: self.scroll_pitch });
    }

    pub fn stop_keep(&mut self) {
        self.keep = None;
    }

    /// Highlight `moves` (track, note before, note after), made by the edit
    /// that left the document at revision `rev`.
    pub fn mark_moved(&mut self, moves: Vec<(usize, Note, Note)>, rev: u64) {
        if rev != self.marks_rev {
            self.marks.clear();
        }
        let now = std::time::Instant::now();
        self.marks.extend(moves.into_iter().map(|(track, old, new)| SnapMark { track, old, new, since: now }));
        self.marks_rev = rev;
    }

    /// Drop the highlight when the document changed since the snap (another
    /// edit, undo, redo).
    pub fn expire_marks(&mut self, rev: u64) {
        if rev != self.marks_rev {
            self.marks.clear();
        }
    }

    pub fn clear_marks(&mut self) {
        self.marks.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(&mut self, ui: &mut egui::Ui, song: &Song, selected: Option<usize>, playhead: Tick, playing: bool, quant: Tick, extra: &[Note], ann: Option<&Annotations>) -> RollAction {
        let avail = ui.available_size();
        let (resp, painter) = ui.allocate_painter(avail, Sense::click_and_drag());
        let rect = resp.rect;
        let kw = key_w(self.row_h);
        // a short roll (docks open on a tablet) shrinks the lanes so the notes keep most of it
        let small = rect.height() < 360.0;
        let lane_h = |full: f32| if small { (rect.height() * 0.15).clamp(26.0, full) } else { full };
        let vel_h = lane_h(VEL_H);
        let pan_h = if self.show_pan { lane_h(AUTO_H) } else { 0.0 };
        let vol_h = if self.show_volume { lane_h(AUTO_H) } else { 0.0 };
        let auto_h = pan_h + vol_h;
        // automation lanes at the bottom: volume, then pan under it
        let plane = Rect::from_min_max(Pos2::new(rect.min.x + kw, rect.max.y - pan_h), rect.max);
        let vlane = Rect::from_min_max(Pos2::new(rect.min.x + kw, rect.max.y - auto_h), Pos2::new(rect.max.x, rect.max.y - pan_h));
        let mut auto_lanes: Vec<(Rect, LaneSpec)> = Vec::new();
        if self.show_volume {
            auto_lanes.push((vlane, VOL_LANE));
        }
        if self.show_pan {
            auto_lanes.push((plane, PAN_LANE));
        }
        let lane = Rect::from_min_max(Pos2::new(rect.min.x + kw, rect.max.y - vel_h - auto_h), Pos2::new(rect.max.x, rect.max.y - auto_h));
        let grid = Rect::from_min_max(Pos2::new(rect.min.x + kw, rect.min.y + HEADER_H), Pos2::new(rect.max.x, rect.max.y - vel_h - auto_h));
        let mut action = RollAction::None;
        let quant = quant.max(1);
        let perc = selected.and_then(|t| song.tracks.get(t)).map(|t| t.is_percussion()).unwrap_or(false);

        // input: scroll / zoom
        let (scroll, ctrl, shift) = ui.input(|i| (i.smooth_scroll_delta, i.modifiers.ctrl || i.modifiers.command, i.modifiers.shift));
        let (alt, middle) = ui.input(|i| (i.modifiers.alt, i.pointer.middle_down()));
        // two fingers on the roll: pinch zooms each axis by its own spread and
        // pans with the fingers' mean motion, as one gesture
        let touch = ui.input(|i| i.multi_touch()).filter(|t| t.num_touches >= 2 && rect.contains(t.center_pos) && (self.drag.is_some() || resp.is_pointer_button_down_on()));
        if let Some(t) = touch {
            if let Some(d) = self.drag.as_mut() {
                d.kind = DragKind::Pinch;
            } else {
                self.drag = Some(Drag { kind: DragKind::Pinch, origin: t.center_pos, cur: t.center_pos, dt: 0, dp: 0 });
            }
            let anchor = t.center_pos - grid.min;
            self.zoom_time(t.zoom_delta_2d.x, anchor.x);
            self.zoom_rows(t.zoom_delta_2d.y, anchor.y);
            self.scroll_x = (self.scroll_x - t.translation_delta.x / self.px_per_beat * PPQ as f32).max(0.0);
            self.scroll_pitch = (self.scroll_pitch + t.translation_delta.y / self.row_h).clamp(12.0, 127.0);
            if t.translation_delta.x != 0.0 || t.zoom_delta_2d.x != 1.0 {
                self.follow = false;
            }
        } else if resp.hovered() {
            let anchor = ui.input(|i| i.pointer.hover_pos()).map(|p| p - grid.min).unwrap_or(Vec2::ZERO);
            // Ctrl+wheel zooms time, Ctrl+Shift+wheel the rows, a notch a
            // WHEEL_ZOOM_STEP, about the pointer; a desktop trackpad pinch
            // zooms time. Read from the raw events: egui turns a Ctrl+wheel
            // notch (8 points from SDL) into exp(8 / 200) = 1.04 spread over
            // several frames, which is a fraction of a step and not anchored.
            let (time_notches, row_notches, pinch) = wheel_zoom(ui);
            if time_notches != 0.0 {
                self.zoom_time(WHEEL_ZOOM_STEP.powf(time_notches), anchor.x);
            }
            if row_notches != 0.0 {
                self.zoom_rows(WHEEL_ZOOM_STEP.powf(row_notches), anchor.y);
            }
            if pinch != 1.0 {
                self.zoom_time(pinch, anchor.x);
            }
            if ctrl {
                // the wheel is zooming: egui reports no scroll with Ctrl held
            } else if alt && scroll.y != 0.0 {
                self.zoom_rows(1.0 + scroll.y * 0.01, anchor.y);
            } else if scroll.x != 0.0 || (shift && scroll.y != 0.0) {
                let dx = if scroll.x != 0.0 { scroll.x } else { scroll.y };
                self.scroll_x = (self.scroll_x - dx / self.px_per_beat * PPQ as f32).max(0.0);
                self.follow = false;
            } else if scroll.y != 0.0 {
                self.scroll_pitch = (self.scroll_pitch + scroll.y / self.row_h).clamp(12.0, 127.0);
            }
        }

        let px_per_tick = self.px_per_beat / PPQ as f32;
        let visible_ticks = grid.width() / px_per_tick;
        self.view = grid.size();
        self.note_area = grid;
        // keep a revealed range in view while the area changes size; a
        // scroll of the user's (here or since) ends it
        if let Some(k) = self.keep {
            if k.sx != self.scroll_x || k.sp != self.scroll_pitch {
                self.keep = None;
            } else if k.view != self.view {
                self.reveal_keep(k.lo, k.hi, k.plo, k.phi);
            }
        }
        let rm = self.repeats.clone();
        if let Some(t) = self.reveal_at.take() {
            self.scroll_x = (rm.to_played(t) as f32 - visible_ticks * 0.1).max(0.0);
        }
        if playing && self.drag.is_none() {
            let ph = playhead as f32;
            // a manual time scroll pauses Follow; it resumes by itself once the
            // playhead is back in view (the user scrolled to it or waited for it)
            if !self.follow && self.follow_pref && ph >= self.scroll_x && ph <= self.scroll_x + visible_ticks {
                self.follow = true;
            }
            if self.follow && (ph < self.scroll_x || ph > self.scroll_x + visible_ticks * 0.9) {
                self.scroll_x = (ph - visible_ticks * 0.1).max(0.0);
            }
        }
        let (scroll_x, scroll_pitch, row_h) = (self.scroll_x, self.scroll_pitch, self.row_h);
        // `xa` / `axis_at`: the played-time axis; `x_of` / `tick_at`: written
        // ticks (through the repeat map; the same without repeats)
        let xa = move |tick: f32| grid.min.x + (tick - scroll_x) * px_per_tick;
        let rmr = &rm;
        let x_of = move |tick: f32| xa(if rmr.is_identity() { tick } else { rmr.to_played(tick.max(0.0) as Tick) as f32 + tick.fract() });
        let y_of = move |pitch: f32| grid.min.y + (scroll_pitch - pitch) * row_h;
        let axis_at = move |x: f32| ((x - grid.min.x) / px_per_tick + scroll_x).max(0.0);
        let tick_at = move |x: f32| {
            let a = axis_at(x);
            if rmr.is_identity() {
                a
            } else {
                rmr.to_source(a as Tick).0 as f32 + a.fract()
            }
        };
        let pitch_at = move |y: f32| (scroll_pitch - (y - grid.min.y) / row_h).floor().clamp(0.0, 127.0) as u8;
        // a play-order pass drawn transposed (`Chorus+2`): the written pitch
        // under the pointer is the drawn one minus the pass's transpose
        let sel_is_drums = selected.map(|t| song.track_is_drums(t)).unwrap_or(false);
        let shift_at = move |x: f32| -> i32 { if sel_is_drums { 0 } else { rmr.segment_at(axis_at(x) as Tick).map(|s| s.transpose as i32).unwrap_or(0) } };
        let written_pitch_at = move |x: f32, y: f32| (pitch_at(y) as i32 - shift_at(x)).clamp(0, 127) as u8;

        // hit test helper on the selected track
        let track = selected.and_then(|t| song.tracks.get(t));
        let note_at = |pos: Pos2| -> Option<(usize, bool)> {
            let tr = track?;
            let t = tick_at(pos.x) as Tick;
            let p = written_pitch_at(pos.x, pos.y);
            for (i, n) in tr.notes.iter().enumerate().rev() {
                if n.pitch == p && t >= n.start && t < n.end().max(n.start + (6.0 / px_per_tick) as Tick) {
                    // the right 6 points, never more than half the drawn note
                    let zone = 6.0_f32.min((n.dur as f32 * px_per_tick).max(2.0) * 0.5);
                    let edge = (n.end() as f32 - tick_at(pos.x)) * px_per_tick < zone;
                    return Some((i, edge));
                }
            }
            None
        };

        // a guide note's outline: where it is first played, its length wide
        // (at least 6 points), its row tall
        let guide_rect = |g: &Note| {
            let x0 = x_of(g.start as f32);
            let x1 = (x0 + g.dur as f32 * px_per_tick).max(x0 + 6.0);
            let y = y_of(g.pitch as f32 + 1.0);
            Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y + row_h))
        };

        // --- automation lanes (volume, pan): click adds a point, drag moves
        // one (a drag on empty lane places one), right-click / long press
        // removes, double-click clears
        let lane_y = |r: Rect, s: LaneSpec| {
            let (ay0, ay1) = (r.min.y + 5.0, r.max.y - 5.0);
            let y_of_v = move |v: f32| ay1 - (v - s.lo) / (s.hi - s.lo) * (ay1 - ay0);
            let v_of_y = move |y: f32| (s.lo + (ay1 - y) / (ay1 - ay0) * (s.hi - s.lo)).clamp(s.lo, s.hi).round();
            (ay0, ay1, y_of_v, v_of_y)
        };
        let snap = move |x: f32| (tick_at(x) as Tick + quant / 2) / quant * quant;
        // where the button went down: a drag is decided there, not where the
        // pointer is once it passed egui's drag threshold (6 points later)
        let origin = ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos());
        let mut lane_input = false;
        if self.auto_drag.is_some_and(|d| !auto_lanes.iter().any(|(_, s)| s.param == d.param)) || selected.is_none() {
            self.auto_drag = None;
        }
        for &(alane, spec) in auto_lanes.iter() {
            let Some(ti) = selected else { break };
            let (ay0, ay1, y_of_v, v_of_y) = lane_y(alane, spec);
            let pts = song.automation_points(ti, spec.param);
            let hit_r = if crate::platform::touch_first() { 16.0 } else { 7.0 };
            let hit = |pos: Pos2| pts.iter().position(|(t, v)| (x_of(*t as f32) - pos.x).abs() <= hit_r && (y_of_v(*v) - pos.y).abs() <= hit_r);
            let press = if resp.drag_started() { origin } else { resp.interact_pointer_pos() }.filter(|p| alane.contains(*p));
            if resp.drag_started() && self.drag.is_none() && self.auto_drag.is_none() {
                if let Some(p) = press {
                    let orig = hit(p);
                    let (t, v) = orig.map(|i| pts[i]).unwrap_or((snap(p.x), v_of_y(p.y)));
                    self.auto_drag = Some(AutoDrag { param: spec.param, orig, t, v });
                }
            }
            if self.auto_drag.is_some_and(|d| d.param == spec.param) {
                lane_input = true;
                if resp.dragged() {
                    if let (Some(p), Some(d)) = (resp.interact_pointer_pos(), self.auto_drag.as_mut()) {
                        d.t = snap(p.x);
                        d.v = v_of_y(p.y.clamp(ay0, ay1));
                    }
                }
                if resp.drag_stopped() || !resp.is_pointer_button_down_on() && !resp.dragged() {
                    let d = self.auto_drag.take();
                    action = RollAction::SetLanePoints { param: spec.param, points: apply_auto_drag(pts, d), label: if spec.param == "pan" { "pan point" } else { "volume point" } };
                }
            } else if let (Some(p), None, None, false) = (press, self.auto_drag, self.drag, self.vel_drag) {
                lane_input = true;
                if resp.double_clicked() {
                    action = RollAction::SetLanePoints { param: spec.param, points: Vec::new(), label: if spec.param == "pan" { "clear pan lane" } else { "clear volume lane" } };
                } else if resp.secondary_clicked() || resp.long_touched() {
                    if let Some(i) = hit(p) {
                        let mut new = pts.to_vec();
                        new.remove(i);
                        action = RollAction::SetLanePoints { param: spec.param, points: new, label: if spec.param == "pan" { "remove pan point" } else { "remove volume point" } };
                    }
                } else if resp.clicked() && hit(p).is_none() {
                    let mut new = pts.to_vec();
                    let t = snap(p.x);
                    new.retain(|q| q.0 != t);
                    new.push((t, v_of_y(p.y)));
                    new.sort_by_key(|q| q.0);
                    action = RollAction::SetLanePoints { param: spec.param, points: new, label: if spec.param == "pan" { "pan point" } else { "volume point" } };
                }
            }
        }

        // --- velocity lane: drag sets velocity of the note(s) under the pointer
        // (a drag that started in it keeps setting velocities wherever it goes)
        let in_lane = |p: Pos2| p.y >= lane.min.y && p.y < lane.max.y;
        if self.vel_drag && !resp.is_pointer_button_down_on() && !resp.drag_stopped() {
            self.vel_drag = false;
        }
        if resp.drag_started() && self.drag.is_none() && !lane_input {
            self.vel_drag = origin.is_some_and(in_lane);
        }
        let vel_now = !lane_input && self.drag.is_none() && (self.vel_drag && (resp.drag_started() || resp.dragged()) || resp.clicked() && resp.interact_pointer_pos().is_some_and(in_lane));
        let vel_drag = lane_input || self.vel_drag || vel_now;
        if let (Some(pos), Some(tr), true) = (resp.interact_pointer_pos(), track, vel_now) {
            let y = pos.y.clamp(lane.min.y, lane.max.y);
            let v = (((lane.max.y - 4.0 - y) / (lane.height() - 8.0)) * 127.0).round().clamp(1.0, 127.0) as u8;
            let t = tick_at(pos.x) as Tick;
            let mut changes: Vec<(usize, u8)> = Vec::new();
            for (i, n) in tr.notes.iter().enumerate() {
                let near = t >= n.start.saturating_sub(quant / 4) && t < n.start + quant / 2;
                if near && (self.selection.is_empty() || self.selection.contains(&i)) {
                    changes.push((i, v));
                }
            }
            if !changes.is_empty() {
                action = RollAction::SetVelocity(changes);
            }
        }
        // --- mouse: drag
        if resp.drag_started() && !vel_drag {
            if let (Some(pos), Some(cur)) = (origin, resp.interact_pointer_pos()) {
                let drag = |kind| Some(Drag { kind, origin: pos, cur, dt: 0, dp: 0 });
                if pos.x < grid.min.x || pos.y < grid.min.y || middle || alt {
                    self.drag = drag(DragKind::Pan);
                } else if let Some((i, edge)) = note_at(pos) {
                    // a drag on a selected note takes the selection along;
                    // Ctrl (or Shift) adds an unselected one to it
                    if !self.selection.contains(&i) {
                        if !(ctrl || shift) {
                            self.selection.clear();
                        }
                        self.selection.insert(i);
                    }
                    self.drag = drag(if edge { DragKind::Resize } else { DragKind::Move });
                } else if track.is_some() && (self.select_mode || !crate::platform::touch_first()) {
                    let how = if shift { Combine::Add } else if ctrl { Combine::Toggle } else { Combine::Replace };
                    self.drag = drag(DragKind::Marquee(how));
                } else {
                    self.drag = drag(DragKind::Pan);
                }
            }
        }
        if resp.dragged() && !vel_drag {
            if let Some(d) = self.drag.as_mut() {
                match d.kind {
                    DragKind::Pan => {
                        let delta = resp.drag_delta();
                        self.scroll_x = (self.scroll_x - delta.x / self.px_per_beat * PPQ as f32).max(0.0);
                        self.scroll_pitch = (self.scroll_pitch + delta.y / self.row_h).clamp(12.0, 127.0);
                        if delta.x != 0.0 {
                            self.follow = false;
                        }
                    }
                    DragKind::Marquee(_) => {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            d.cur = pos;
                        }
                    }
                    DragKind::Pinch => {}
                    DragKind::Move | DragKind::Resize => {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let raw_dt = ((pos.x - d.origin.x) / px_per_tick) as i64;
                            d.dt = if self.snap_time || matches!(d.kind, DragKind::Resize) { (raw_dt as f64 / quant as f64).round() as i64 * quant as i64 } else { raw_dt };
                            d.dp = if matches!(d.kind, DragKind::Move) { -((pos.y - d.origin.y) / self.row_h).round() as i32 } else { 0 };
                        }
                    }
                }
            }
        }
        if resp.drag_stopped() {
            self.vel_drag = false;
            if let Some(d) = self.drag.take() {
                match d.kind {
                    DragKind::Move if d.dt != 0 || d.dp != 0 => action = RollAction::MoveSelected { dt: d.dt, dp: d.dp },
                    DragKind::Resize if d.dt != 0 => action = RollAction::ResizeSelected { ddur: d.dt },
                    DragKind::Marquee(how) => {
                        if let Some(tr) = track {
                            let (x0, x1) = (d.origin.x.min(d.cur.x), d.origin.x.max(d.cur.x));
                            let (y0, y1) = (d.origin.y.min(d.cur.y).max(grid.min.y), d.origin.y.max(d.cur.y).min(grid.max.y - 0.5));
                            // any drawn copy of a note counts (a repeat's ghost pass too)
                            let hits = notes_in_rect(&tr.notes, &rm, sel_is_drums, axis_at(x0) as Tick, axis_at(x1).ceil() as Tick, pitch_at(y1), pitch_at(y0));
                            match how {
                                Combine::Replace => self.selection = hits.into_iter().collect(),
                                Combine::Add => self.selection.extend(hits),
                                Combine::Toggle => {
                                    for i in hits {
                                        if !self.selection.remove(&i) {
                                            self.selection.insert(i);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        // right-click, or a long press on a touch screen
        if resp.secondary_clicked() || resp.long_touched() {
            self.ctx_note = None;
            self.ctx_empty = None;
            self.ctx_header = None;
            if let Some(pos) = resp.interact_pointer_pos() {
                if pos.x >= grid.min.x && pos.y < grid.min.y {
                    let bar_start = song.bar_start(tick_at(pos.x) as Tick);
                    self.ctx_header = Some(bar_start);
                    self.tempo_buf = song.bpm_at(bar_start);
                    self.time_buf = song.sig_at(bar_start);
                } else if pos.x >= grid.min.x && pos.y >= grid.min.y && pos.y < lane.min.y {
                    if let Some((i, _)) = note_at(pos) {
                        self.ctx_note = Some(i);
                        if !self.selection.contains(&i) {
                            self.selection.clear();
                            self.selection.insert(i);
                        }
                    } else if track.is_some() {
                        self.ctx_empty = Some(tick_at(pos.x) as Tick);
                    }
                }
            }
        }
        if let Some(t) = self.ctx_header {
            let (mut buf, mut tbuf) = (self.tempo_buf, self.time_buf);
            let (mut pick, mut tpick) = (None, None);
            resp.context_menu(|ui| {
                pick = tempo_menu(ui, song, t, &mut buf);
                ui.separator();
                tpick = time_menu(ui, song, t, &mut tbuf);
            });
            self.tempo_buf = buf;
            self.time_buf = tbuf;
            if let Some(bpm) = pick {
                action = RollAction::SetTempo { tick: t, bpm };
                self.ctx_header = None;
            }
            if let Some(sig) = tpick {
                action = RollAction::SetTimeSig { bar: song.bar_at(t), sig };
                self.ctx_header = None;
            }
        }
        if let (Some(t), None) = (self.ctx_empty, self.ctx_note) {
            let bar_start = song.bar_start(t);
            let bar_end = song.tick_of_bar(song.bar_at(t) + 1);
            let mut close = false;
            resp.context_menu(|ui| {
                ui.label(egui::RichText::new(format!("bar {}", song.bar_at(t))).small().weak());
                if self.can_paste && ui.button("Paste here").clicked() {
                    action = RollAction::Paste(bar_start);
                    close = true;
                    ui.close();
                }
                if ui.button("Select all in this bar").clicked() {
                    if let Some(tr) = track {
                        self.selection = tr.notes.iter().enumerate().filter(|(_, n)| n.start >= bar_start && n.start < bar_end).map(|(i, _)| i).collect();
                    }
                    close = true;
                    ui.close();
                }
            });
            if close {
                self.ctx_empty = None;
            }
        }
        if self.ctx_note.is_some() {
            let mut close = false;
            resp.context_menu(|ui| {
                ui.label(egui::RichText::new(format!("{} note{}", self.selection.len(), if self.selection.len() == 1 { "" } else { "s" })).small().weak());
                if ui.button("Cut").clicked() {
                    action = RollAction::Cut;
                    close = true;
                    ui.close();
                }
                if ui.button("Copy").clicked() {
                    action = RollAction::Copy;
                    close = true;
                    ui.close();
                }
                if ui.button("Delete").clicked() {
                    if let Some(i) = self.ctx_note {
                        action = RollAction::DeleteNote(i);
                    }
                    close = true;
                    ui.close();
                }
                ui.separator();
                ui.label(egui::RichText::new("Chip effects").small().weak());
                ui.menu_button("Arpeggio", |ui| {
                    for (l, v) in [("major 0,4,7", "0,4,7"), ("minor 0,3,7", "0,3,7"), ("octave 0,12", "0,12"), ("sus4 0,5,7", "0,5,7"), ("power 0,7", "0,7")] {
                        if ui.button(l).clicked() {
                            action = RollAction::SetEffect { key: "arp".into(), value: Some(v.into()) };
                            close = true;
                            ui.close();
                        }
                    }
                    if ui.button("off").clicked() {
                        action = RollAction::SetEffect { key: "arp".into(), value: None };
                        close = true;
                        ui.close();
                    }
                });
                ui.menu_button("Slide", |ui| {
                    for v in ["+2", "+5", "+12", "-2", "-5", "-12"] {
                        if ui.button(format!("{v} semitones")).clicked() {
                            action = RollAction::SetEffect { key: "slide".into(), value: Some(v.into()) };
                            close = true;
                            ui.close();
                        }
                    }
                    if ui.button("off").clicked() {
                        action = RollAction::SetEffect { key: "slide".into(), value: None };
                        close = true;
                        ui.close();
                    }
                });
                ui.menu_button("Duty", |ui| {
                    for v in ["12", "25", "50", "75"] {
                        if ui.button(format!("{v} %")).clicked() {
                            action = RollAction::SetEffect { key: "duty".into(), value: Some(v.into()) };
                            close = true;
                            ui.close();
                        }
                    }
                    if ui.button("instrument default").clicked() {
                        action = RollAction::SetEffect { key: "duty".into(), value: None };
                        close = true;
                        ui.close();
                    }
                });
                ui.menu_button("Vibrato", |ui| {
                    for (l, v) in [("light 5/0.15", "5/0.15"), ("medium 6/0.3", "6/0.3"), ("wide 5/0.6", "5/0.6"), ("delayed 5/0.3/0.3", "5/0.3/0.3")] {
                        if ui.button(l).clicked() {
                            action = RollAction::SetEffect { key: "vib".into(), value: Some(v.into()) };
                            close = true;
                            ui.close();
                        }
                    }
                    if ui.button("off").clicked() {
                        action = RollAction::SetEffect { key: "vib".into(), value: None };
                        close = true;
                        ui.close();
                    }
                });
                if ui.button("Clear all effects").clicked() {
                    action = RollAction::SetEffect { key: "*".into(), value: None };
                    close = true;
                    ui.close();
                }
            });
            if close {
                self.ctx_note = None;
            }
        }
        // --- mouse: click
        if resp.clicked() && !vel_drag {
            if let Some(pos) = resp.interact_pointer_pos() {
                if pos.y < grid.min.y && pos.x >= grid.min.x {
                    // played time: a click on a repeat's second pass seeks there
                    let tick = axis_at(pos.x) as Tick;
                    action = RollAction::Seek((tick + PPQ as Tick / 2) / PPQ as Tick * PPQ as Tick);
                } else if pos.x >= grid.min.x && pos.y < lane.min.y {
                    if let Some((i, _)) = note_at(pos) {
                        if shift || ctrl {
                            if !self.selection.remove(&i) {
                                self.selection.insert(i);
                            }
                        } else {
                            self.selection.clear();
                            self.selection.insert(i);
                        }
                    } else if let Some(g) = self.guide.iter().find(|g| guide_rect(g).contains(pos)).filter(|_| track.is_some() && !ctrl) {
                        // inside a guide note's outline: exactly that note
                        self.selection.clear();
                        action = RollAction::AddGuide(g.clone());
                    } else if track.is_some() && !ctrl {
                        // Ctrl is for the selection: Ctrl+click on empty space adds nothing
                        let t = tick_at(pos.x) as Tick;
                        let start = if self.snap_time { t / quant * quant } else { t };
                        self.selection.clear();
                        action = RollAction::AddNote { start, pitch: written_pitch_at(pos.x, pos.y) };
                    }
                }
            }
        }
        self.hover_selected = false;
        if resp.hovered() && self.drag.is_none() {
            if let Some(pos) = ui.input(|i| i.pointer.hover_pos()) {
                if let Some((i, edge)) = note_at(pos) {
                    self.hover_selected = self.selection.contains(&i);
                    ui.ctx().set_cursor_icon(if edge { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::Grab });
                    if let Some(n) = track.and_then(|t| t.notes.get(i)) {
                        let name = score::notes::note_text(n, perc, score::notes::key_at(song, n.start).as_ref());
                        let fx = if n.effects.is_empty() { String::new() } else { format!("  {}", n.effects.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ")) };
                        let text = format!("{name}  {}  {} beats  v{}{fx}", score::write::fmt_pos(song, n.start), score::write::fmt_beats(n.dur as f64 / PPQ as f64), n.vel);
                        egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), egui::Id::new("note_tip"), egui::PopupAnchor::Pointer).show(|ui| {
                            ui.label(egui::RichText::new(text).monospace());
                        });
                    }
                }
            }
        }

        painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_gray(24));

        // pitch rows; the key column is clipped to the rows so tall keys do
        // not run into the bar header or the velocity lane
        let keys = painter.with_clip_rect(Rect::from_min_max(Pos2::new(rect.min.x, grid.min.y), Pos2::new(grid.min.x, grid.max.y)));
        let rows = (grid.height() / self.row_h).ceil() as i32 + 1;
        let top_pitch = self.scroll_pitch.floor() as i32;
        // the scale's rows are shaded in the song key, and inside a section
        // with a key= of its own (each of its passes) in that key
        let shade_on = !perc && self.shade_scale;
        let mut key_spans: Vec<(f32, f32, Key)> = Vec::new();
        if shade_on {
            for sec in song.sections.iter().filter(|s| s.key.is_some()) {
                let Some(k) = engine::theory::key_at(song, song.tick_of_bar(sec.start_bar)) else { continue };
                let (lo, hi) = (song.tick_of_bar(sec.start_bar), song.tick_of_bar(sec.end_bar + 1));
                for c in rm.copies(lo) {
                    let (x0, x1) = (xa(c as f32).max(grid.min.x), xa((c + (hi - lo)) as f32).min(grid.max.x));
                    if x1 > x0 {
                        key_spans.push((x0, x1, k));
                    }
                }
            }
        }
        for r in 0..rows {
            let p = top_pitch - r;
            if !(0..=127).contains(&p) {
                continue;
            }
            let y = y_of(p as f32 + 1.0);
            let row = Rect::from_min_size(Pos2::new(grid.min.x, y), Vec2::new(grid.width(), self.row_h));
            let shade = if is_black(p as u8) { Color32::from_gray(30) } else { Color32::from_gray(38) };
            painter.rect_filled(row.intersect(grid), CornerRadius::ZERO, shade);
            if let Some(k) = self.key.filter(|_| shade_on) {
                let alpha = scale_alpha(&k, p as u8);
                if alpha > 0 {
                    painter.rect_filled(row.intersect(grid), CornerRadius::ZERO, crate::theme::faint(crate::theme::ACCENT_2, alpha));
                }
            }
            for (x0, x1, k) in &key_spans {
                let part = Rect::from_min_max(Pos2::new(*x0, row.min.y), Pos2::new(*x1, row.max.y)).intersect(grid);
                painter.rect_filled(part, CornerRadius::ZERO, shade);
                let alpha = scale_alpha(k, p as u8);
                if alpha > 0 {
                    painter.rect_filled(part, CornerRadius::ZERO, crate::theme::faint(crate::theme::ACCENT_2, alpha));
                }
            }
        }
        // the keys in a second pass: shapes with another clip rect become
        // another mesh (one GL draw), so alternating row / key per pitch cost
        // two draws per row; key by key after the rows it is one
        for r in 0..rows {
            let p = top_pitch - r;
            if !(0..=127).contains(&p) {
                continue;
            }
            let y = y_of(p as f32 + 1.0);
            let key = Rect::from_min_size(Pos2::new(rect.min.x, y), Vec2::new(kw - 2.0, self.row_h - 1.0));
            // names grow with the rows, up to a readable 13 pt
            let name_size = (self.row_h * 0.55).clamp(8.0, 13.0);
            if perc {
                let name = score::notes::drum_name(p as u8);
                keys.rect_filled(key, CornerRadius::ZERO, if name.is_some() { Color32::from_gray(60) } else { Color32::from_gray(34) });
                if let Some(n) = name {
                    if self.row_h >= 8.0 {
                        keys.text(Pos2::new(rect.min.x + 2.0, y + self.row_h * 0.5), Align2::LEFT_CENTER, n, FontId::monospace(name_size.min(10.0)), Color32::from_gray(220));
                    }
                }
            } else {
                let kc = if is_black(p as u8) { Color32::from_gray(40) } else { Color32::from_gray(200) };
                keys.rect_filled(key, CornerRadius::ZERO, kc);
                let tonic = self.key.map(|k| is_tonic(&k, p as u8)).unwrap_or(false);
                // big rows: every white key is named, so a finger finds its note
                let every = self.row_h >= 14.0 && !is_black(p as u8);
                if (p % 12 == 0 || tonic || every) && self.row_h >= 8.0 {
                    let c = if tonic { if is_black(p as u8) { Color32::from_rgb(150, 200, 255) } else { Color32::from_rgb(20, 70, 150) } } else if p % 12 == 0 { Color32::from_gray(20) } else { Color32::from_gray(90) };
                    keys.text(Pos2::new(rect.min.x + 3.0, y + self.row_h * 0.5), Align2::LEFT_CENTER, score::notes::spell(p as u8, song.key.as_deref()), FontId::monospace(name_size), c);
                }
            }
        }

        // quantize grid, beat and bar lines
        // the bar lines on screen: each written bar where it is drawn, in
        // its own signature (later passes and unplayed stretches too)
        let bars_drawn = drawn_bars(song, &rm, self.scroll_x.max(0.0) as Tick, (self.scroll_x + visible_ticks).max(0.0) as Tick + 1);
        if quant as f32 * px_per_tick >= 6.0 {
            let mut t = (self.scroll_x / quant as f32).floor() * quant as f32;
            while t < self.scroll_x + visible_ticks {
                let x = xa(t);
                if !(t as Tick).is_multiple_of(PPQ as Tick) {
                    painter.line_segment([Pos2::new(x, grid.min.y), Pos2::new(x, grid.max.y)], Stroke::new(1.0_f32, Color32::from_gray(44)));
                }
                t += quant as f32;
            }
        }
        for &(drawn, wbar, pass, sig) in &bars_drawn {
            let bt = drawn as f32;
            let x = xa(bt);
            let sb = wbar as i64 - 1;
            if x >= grid.min.x && x <= grid.max.x {
                painter.line_segment([Pos2::new(x, grid.min.y), Pos2::new(x, grid.max.y)], Stroke::new(1.0_f32, Color32::from_gray(90)));
                painter.text(Pos2::new(x + 3.0, rect.min.y + 2.0), Align2::LEFT_TOP, format!("{}", sb + 1), FontId::monospace(11.0), Color32::from_gray(if pass > 0 { 110 } else { 180 }));
                if let (Some(a), 0) = (ann, pass) {
                    if let Some((_, label)) = a.chords.iter().find(|(bar, _)| *bar as i64 == sb + 1) {
                        let digits = format!("{}", sb + 1).len() as f32;
                        let sec_w = song.sections.iter().find(|s| s.start_bar as i64 == sb + 1).map(|s| s.name.len() as f32 * 6.5 + 6.0 + if s.repeat > 1 { 22.0 } else { 0.0 }).unwrap_or(0.0);
                        painter.text(Pos2::new(x + 8.0 + 7.0 * digits + sec_w, rect.min.y + 2.0), Align2::LEFT_TOP, label, FontId::proportional(11.0), Color32::from_rgb(170, 200, 255));
                    }
                }
            }
            if self.px_per_beat >= 16.0 {
                for off in sig.beat_offsets() {
                    let x = xa(bt + off as f32);
                    if x >= grid.min.x && x <= grid.max.x {
                        painter.line_segment([Pos2::new(x, grid.min.y), Pos2::new(x, grid.max.y)], Stroke::new(1.0_f32, Color32::from_gray(58)));
                    }
                }
            }
        }
        if let Some((lo, hi)) = self.loop_range {
            let x0 = xa(lo as f32).max(grid.min.x);
            let x1 = xa(hi as f32).min(grid.max.x);
            if x1 > x0 {
                painter.rect_filled(Rect::from_min_max(Pos2::new(x0, rect.min.y + HEADER_H - 3.0), Pos2::new(x1, rect.min.y + HEADER_H)), CornerRadius::ZERO, Color32::from_rgb(255, 170, 60));
            }
        }
        // with a play order: a header per pass (the first as written, the
        // later ones ghosted with their badge), the unplayed stretches after
        // the end, veiled and marked "not played"
        let mut unplayed: Vec<(f32, f32)> = Vec::new();
        let mut ghost_passes_order: Vec<(f32, f32)> = Vec::new();
        if rm.has_order() {
            for seg in rm.segments() {
                let (a0, a1) = (xa(seg.at as f32), xa(seg.end() as f32));
                if a1 < grid.min.x || a0 > grid.max.x {
                    continue;
                }
                let r = Rect::from_min_max(Pos2::new(a0.max(grid.min.x), rect.min.y), Pos2::new(a1.min(grid.max.x), rect.min.y + HEADER_H));
                let name = seg.section.and_then(|i| song.sections.get(i)).map(|x| x.name.clone()).unwrap_or_default();
                let digits = format!("{}", song.bar_at(seg.lo)).len() as f32;
                let tx = Pos2::new(a0 + 8.0 + 7.0 * digits, rect.min.y + 2.0);
                if !seg.played {
                    unplayed.push((a0.max(grid.min.x), a1.min(grid.max.x)));
                    painter.rect_filled(r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(120, 120, 120, 40));
                    let label = if name.is_empty() { "—".to_string() } else { name.clone() };
                    label_on(&painter, tx, label, Color32::from_gray(150), r);
                    continue;
                }
                let first = seg.pass == 0;
                painter.rect_filled(r, CornerRadius::ZERO, if first { Color32::from_rgba_unmultiplied(80, 120, 200, 60) } else { Color32::from_rgba_unmultiplied(80, 120, 200, 28) });
                if !first {
                    ghost_passes_order.push((a0.max(grid.min.x), a1.min(grid.max.x)));
                    let band = Rect::from_min_max(Pos2::new(a0.max(grid.min.x), rect.min.y + HEADER_H - 6.0), Pos2::new(a1.min(grid.max.x), rect.min.y + HEADER_H - 3.0));
                    painter.rect_filled(band, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(140, 180, 255, 90));
                }
                // "Chorus", "Chorus 3/3 +2": which time it plays and its key change
                let mut label = name.clone();
                if seg.passes > 1 {
                    label.push_str(&format!(" {}/{}", seg.pass + 1, seg.passes));
                }
                if seg.transpose != 0 {
                    label.push_str(&format!(" {:+}", seg.transpose));
                }
                label_on(&painter, tx, label, Color32::from_gray(if first { 230 } else { 150 }), r);
            }
            if let Some(end) = rm.played_end() {
                let x = xa(end as f32);
                if x >= grid.min.x && x <= grid.max.x && rm.segments().iter().any(|s| !s.played) {
                    painter.line_segment([Pos2::new(x, rect.min.y), Pos2::new(x, grid.max.y)], Stroke::new(2.0_f32, Color32::from_gray(150)));
                    // what follows the end line is written but not in the order
                    painter.text(Pos2::new(x + 4.0, grid.min.y + 3.0), Align2::LEFT_TOP, "not played", FontId::proportional(11.0), Color32::from_gray(170));
                }
            }
        }
        for s in song.sections.iter().filter(|_| !rm.has_order()) {
            let x0 = x_of(song.tick_of_bar(s.start_bar) as f32);
            let x1 = x_of(song.tick_of_bar(s.end_bar + 1) as f32);
            let r = Rect::from_min_max(Pos2::new(x0.max(grid.min.x), rect.min.y), Pos2::new(x1.min(grid.max.x), rect.min.y + HEADER_H));
            if r.width() > 0.0 {
                painter.rect_filled(r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(80, 120, 200, 60));
                let digits = format!("{}", s.start_bar).len() as f32;
                let mut name = painter.text(Pos2::new(r.min.x + 8.0 + 7.0 * digits, r.min.y + 2.0), Align2::LEFT_TOP, &s.name, FontId::proportional(11.0), Color32::from_gray(230));
                let mut badge = |text: String, fill: Color32| {
                    let g = painter.layout_no_wrap(text, FontId::proportional(10.0), Color32::BLACK);
                    let b = Rect::from_min_size(Pos2::new(name.max.x + 4.0, r.min.y + 2.0), Vec2::new(g.size().x + 6.0, HEADER_H - 5.0));
                    painter.rect_filled(b, CornerRadius::same(3), fill);
                    painter.galley(Pos2::new(b.min.x + 3.0, b.center().y - g.size().y * 0.5), g, Color32::BLACK);
                    name = b;
                };
                if s.repeat > 1 && rm.passes(song.tick_of_bar(s.start_bar)) > 1 {
                    // plays repeat= times: the later passes follow as ghosted copies
                    badge(format!("x{}", s.repeat), Color32::from_rgb(140, 180, 255));
                }
                if s.transpose != 0 {
                    // played transposed (transpose=): a small badge after the name
                    badge(format!("{:+}", s.transpose), Color32::from_rgb(150, 220, 140));
                }
            }
        }
        // a repeat's later passes: a hatched header with the pass, and a veil
        // over the notes (drawn after them, below)
        let mut ghost_passes: Vec<(f32, f32)> = Vec::new();
        for (lo, hi, times) in rm.repeats() {
            let at = rm.to_played(lo);
            for k in 1..times as Tick {
                let (a0, a1) = (xa((at + k * (hi - lo)) as f32), xa((at + (k + 1) * (hi - lo)) as f32));
                if a1 < grid.min.x || a0 > grid.max.x {
                    continue;
                }
                ghost_passes.push((a0.max(grid.min.x), a1.min(grid.max.x)));
                let r = Rect::from_min_max(Pos2::new(a0.max(grid.min.x), rect.min.y + HEADER_H - 6.0), Pos2::new(a1.min(grid.max.x), rect.min.y + HEADER_H - 3.0));
                painter.rect_filled(r, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(140, 180, 255, 90));
                if let Some(s) = song.sections.iter().find(|s| song.tick_of_bar(s.start_bar) == lo) {
                    let digits = format!("{}", song.bar_at(lo)).len() as f32;
                    painter.text(Pos2::new(a0 + 8.0 + 7.0 * digits, rect.min.y + 2.0), Align2::LEFT_TOP, format!("{} {}/{}", s.name, k + 1, times), FontId::proportional(11.0), Color32::from_gray(140));
                }
            }
        }

        // tempo changes: a flag with the bpm, left of the line it starts at
        for (tc, c) in song.tempos.iter().skip(1).flat_map(|tc| rm.copies(tc.tick).map(move |c| (tc, c))) {
            let x = xa(c as f32);
            if x < grid.min.x || x > grid.max.x + 60.0 {
                continue;
            }
            let orange = Color32::from_rgb(255, 170, 60);
            let galley = painter.layout_no_wrap(format!("{} bpm", fmt_bpm(tc.bpm)), FontId::proportional(10.0), Color32::from_rgb(255, 220, 170));
            let w = galley.size().x + 6.0;
            let flag = Rect::from_min_max(Pos2::new(x - w, rect.min.y + 1.0), Pos2::new(x, rect.min.y + HEADER_H - 4.0));
            painter.rect_filled(flag, CornerRadius::same(2), Color32::from_rgb(90, 55, 15));
            painter.galley(Pos2::new(flag.min.x + 3.0, flag.center().y - galley.size().y * 0.5), galley, Color32::WHITE);
            painter.line_segment([Pos2::new(x, rect.min.y), Pos2::new(x, grid.min.y)], Stroke::new(2.0_f32, orange));
        }

        // time signature changes: a teal flag with the signature, left of
        // the bar line it starts at (left of a tempo flag on the same line)
        for c in &song.time_changes {
            let wt = song.tick_of_bar(c.bar);
            for d in rm.copies(wt) {
                let mut x = xa(d as f32);
                if x < grid.min.x || x > grid.max.x + 120.0 {
                    continue;
                }
                if let Some(tc) = song.tempos.iter().skip(1).find(|t| t.tick == wt) {
                    let g = painter.layout_no_wrap(format!("{} bpm", fmt_bpm(tc.bpm)), FontId::proportional(10.0), Color32::WHITE);
                    x -= g.size().x + 8.0;
                }
                let galley = painter.layout_no_wrap(c.sig.to_string(), FontId::proportional(10.0), Color32::from_rgb(190, 245, 235));
                let w = galley.size().x + 6.0;
                let flag = Rect::from_min_max(Pos2::new(x - w, rect.min.y + 1.0), Pos2::new(x, rect.min.y + HEADER_H - 4.0));
                painter.rect_filled(flag, CornerRadius::same(2), Color32::from_rgb(20, 80, 75));
                painter.galley(Pos2::new(flag.min.x + 3.0, flag.center().y - galley.size().y * 0.5), galley, Color32::WHITE);
                let lx = xa(d as f32);
                painter.line_segment([Pos2::new(lx, rect.min.y), Pos2::new(lx, grid.min.y)], Stroke::new(2.0_f32, Color32::from_rgb(70, 200, 180)));
            }
        }

        // notes
        let vis_lo = self.scroll_x - PPQ as f32 * 64.0;
        let vis_hi = self.scroll_x + visible_ticks;
        let drag = self.drag;
        let draw_note = |n: &Note, color: Color32, offset: Option<(i64, i32, bool)>, drums: bool| {
            let has_fx = !n.effects.is_empty();
            let (mut s, mut e, mut p) = (n.start as i64, n.end() as i64, n.pitch as i32);
            if let Some((dt, dp, resize)) = offset {
                if resize {
                    e = (e + dt).max(s + quant as i64);
                } else {
                    s += dt;
                    e += dt;
                    p += dp;
                }
            }
            if !(0..=127).contains(&p) {
                return;
            }
            // every pass of a repeat or of the play order: the first as
            // written, the others ghosted (a transposed pass drawn transposed)
            for (k, (c, seg)) in rmr.copies_in(s.max(0) as Tick).enumerate() {
                let a0 = c as f32 + (s - s.max(0)) as f32;
                let a1 = a0 + (e - s) as f32;
                if a0 > vis_hi || a1 < vis_lo {
                    continue;
                }
                let pp = p + if drums { 0 } else { seg.transpose as i32 };
                if !(0..=127).contains(&pp) {
                    continue;
                }
                let x0 = xa(a0);
                let x1 = xa(a1).max(x0 + 2.0);
                let y = y_of(pp as f32 + 1.0);
                let r = Rect::from_min_max(Pos2::new(x0, y + 1.0), Pos2::new(x1 - 1.0, y + row_h - 1.0)).intersect(grid);
                if r.is_positive() {
                    painter.rect_filled(r, CornerRadius::same(1), if k == 0 { color } else { color.gamma_multiply(0.45) });
                    if has_fx && r.width() > 6.0 {
                        painter.circle_filled(Pos2::new(r.max.x - 3.0, r.center().y), 1.6, Color32::from_gray(20));
                    }
                }
            }
        };
        // ghost notes: the other tracks of the same kind, faint, not selectable
        let sel_drums = selected.map(|t| song.track_is_drums(t));
        for (ti, tr) in song.tracks.iter().enumerate() {
            if self.show_ghosts && Some(ti) != selected && sel_drums.map(|d| d == song.track_is_drums(ti)).unwrap_or(true) {
                let c = PALETTE[ti % PALETTE.len()];
                let faint = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 60);
                let drums = song.track_is_drums(ti);
                for n in &tr.notes {
                    draw_note(n, faint, None, drums);
                }
            }
        }
        // the selected track's echoes (track echo=): outlined, faint, not selectable
        if let (Some(ti), Some(tr)) = (selected, track) {
            let c = PALETTE[ti % PALETTE.len()];
            for e in score::expand::echo_notes(tr, song.end_tick()) {
                let n = &e.note;
                let a = rm.to_played(n.start) as f32;
                if a > vis_hi || a + (n.dur as f32) < vis_lo {
                    continue;
                }
                let x0 = xa(a);
                let x1 = xa(a + n.dur as f32).max(x0 + 2.0);
                let y = y_of(n.pitch as f32 + 1.0);
                let r = Rect::from_min_max(Pos2::new(x0, y + 1.0), Pos2::new(x1 - 1.0, y + row_h - 1.0)).intersect(grid);
                if r.is_positive() {
                    let a = (40.0 + 60.0 * n.vel as f32 / 127.0) as u8;
                    painter.rect_filled(r, CornerRadius::same(1), Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a / 2));
                    painter.rect_stroke(r, CornerRadius::same(1), Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a + 40)), egui::StrokeKind::Inside);
                }
            }
        }
        if let (Some(ti), Some(tr)) = (selected, track) {
            let c = PALETTE[ti % PALETTE.len()];
            for (i, n) in tr.notes.iter().enumerate() {
                let sel = self.selection.contains(&i);

                let offset = match (sel, drag) {
                    (true, Some(d)) => match d.kind {
                        DragKind::Move => Some((d.dt, d.dp, false)),
                        DragKind::Resize => Some((d.dt, 0, true)),
                        DragKind::Pan | DragKind::Marquee(_) | DragKind::Pinch => None,
                    },
                    _ => None,
                };
                draw_note(n, if sel { Color32::WHITE } else { c }, offset, sel_is_drums);
                if ann.map(|a| a.out_of_key.contains(&i)).unwrap_or(false) {
                    let x0 = x_of(n.start as f32);
                    let x1 = (x0 + n.dur as f32 * px_per_tick).max(x0 + 2.0);
                    let y = y_of(n.pitch as f32 + 1.0);
                    let r = Rect::from_min_max(Pos2::new(x0, y + 0.5), Pos2::new(x1 - 1.0, y + row_h - 0.5)).intersect(grid);
                    if r.is_positive() {
                        painter.rect_stroke(r, CornerRadius::same(1), Stroke::new(1.5_f32, Color32::from_rgb(255, 70, 70)), egui::StrokeKind::Outside);
                    }
                }
            }
        }
        for n in extra {
            draw_note(n, Color32::from_rgb(255, 230, 60), None, sel_is_drums);
        }
        // guide notes still open: a dashed accent outline, no fill (the
        // faint other-track ghosts are filled, snap marks solid)
        self.guide_rects.clear();
        self.guide_span = None;
        if track.is_some() {
            let gp = painter.with_clip_rect(grid);
            for g in &self.guide {
                // a gap at each end, so outlines in a row stay apart
                let r = guide_rect(g).shrink2(Vec2::new(2.0, 1.0));
                self.guide_rects.push(r);
                if r.max.x < grid.min.x || r.min.x > grid.max.x || r.max.y < grid.min.y || r.min.y > grid.max.y {
                    continue;
                }
                let (x0, x1) = (r.min.x.max(grid.min.x), r.max.x.min(grid.max.x));
                self.guide_span = Some(self.guide_span.map_or((x0, x1), |(a, b)| (a.min(x0), b.max(x1))));
                let pts = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
                gp.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.5_f32, crate::theme::ACCENT), 4.0, 3.0));
            }
        }
        // notes a snap just moved: a fading ghost where each was, an accent
        // outline where it is now
        let now = std::time::Instant::now();
        self.marks.retain(|m| now.duration_since(m.since) < MARK_FADE);
        if !self.marks.is_empty() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
        }
        if let Some(ti) = selected {
            let accent = crate::theme::ACCENT;
            let rect_of = |n: &Note| {
                let x0 = x_of(n.start as f32);
                let x1 = x_of(n.end() as f32).max(x0 + 2.0);
                let y = y_of(n.pitch as f32 + 1.0);
                Rect::from_min_max(Pos2::new(x0, y + 1.0), Pos2::new(x1 - 1.0, y + row_h - 1.0)).intersect(grid)
            };
            for m in self.marks.iter().filter(|m| m.track == ti) {
                let f = 1.0 - now.duration_since(m.since).as_secs_f32() / MARK_FADE.as_secs_f32();
                let a = |x: f32| (x * f).clamp(0.0, 255.0) as u8;
                let old = rect_of(&m.old);
                if old.is_positive() {
                    painter.rect_filled(old, CornerRadius::same(1), crate::theme::faint(accent, a(45.0)));
                    painter.rect_stroke(old, CornerRadius::same(1), Stroke::new(1.0_f32, crate::theme::faint(accent, a(140.0))), egui::StrokeKind::Inside);
                }
                let new = rect_of(&m.new);
                if new.is_positive() {
                    painter.rect_stroke(new, CornerRadius::same(1), Stroke::new(2.0_f32, crate::theme::faint(accent, a(255.0))), egui::StrokeKind::Outside);
                }
            }
        }
        if let Some(tr) = track {
            if self.px_per_beat >= 90.0 && self.row_h >= 10.0 && self.drag.is_none() {
                for n in &tr.notes {
                    let x0 = x_of(n.start as f32);
                    let y = y_of(n.pitch as f32 + 1.0);
                    if x0 >= grid.min.x && x0 < grid.max.x - 20.0 && y >= grid.min.y && y < grid.max.y - row_h {
                        let name = score::notes::note_text(n, perc, score::notes::key_at(song, n.start).as_ref());
                        painter.text(Pos2::new(x0 + 3.0, y + row_h * 0.5), Align2::LEFT_CENTER, name, FontId::monospace((row_h - 2.0).min(10.0)), Color32::from_gray(20));
                    }
                }
            }
        }

        // velocity lane
        painter.rect_filled(lane, CornerRadius::ZERO, Color32::from_gray(18));
        painter.line_segment([Pos2::new(lane.min.x, lane.min.y), Pos2::new(lane.max.x, lane.min.y)], Stroke::new(1.0_f32, Color32::from_gray(70)));
        // the label, unless the Vol and Pan buttons need the whole lane (see below)
        let btn_h = (if crate::platform::touch_first() { 28.0 } else { 18.0_f32 }).min((lane.height() - 3.0) / 2.0);
        if lane.height() >= 2.0 * btn_h + 17.0 {
            painter.text(Pos2::new(rect.min.x + 3.0, lane.min.y + 3.0), Align2::LEFT_TOP, "vel", FontId::proportional(10.0), Color32::from_gray(120));
        }
        if let (Some(ti), Some(tr)) = (selected, track) {
            let c = PALETTE[ti % PALETTE.len()];
            for (i, n) in tr.notes.iter().enumerate() {
                let a = rm.to_played(n.start) as f32;
                if a < vis_lo || a > vis_hi {
                    continue;
                }
                let x = xa(a);
                if x < lane.min.x || x > lane.max.x {
                    continue;
                }
                let h = (lane.height() - 8.0) * n.vel as f32 / 127.0;
                let sel = self.selection.contains(&i);
                let r = Rect::from_min_max(Pos2::new(x, lane.max.y - 4.0 - h), Pos2::new(x + 3.0, lane.max.y - 4.0));
                painter.rect_filled(r, CornerRadius::ZERO, if sel { Color32::WHITE } else { c });
            }
        }

        // automation lanes: the line and its points (with a dragged point applied)
        for &(alane, spec) in auto_lanes.iter() {
            let (_, _, y_of_v, _) = lane_y(alane, spec);
            let lp = painter.with_clip_rect(alane);
            painter.rect_filled(Rect::from_min_max(Pos2::new(rect.min.x, alane.min.y), alane.max), CornerRadius::ZERO, Color32::from_gray(15));
            painter.line_segment([Pos2::new(rect.min.x, alane.min.y), Pos2::new(alane.max.x, alane.min.y)], Stroke::new(1.0_f32, Color32::from_gray(70)));
            painter.text(Pos2::new(rect.min.x + 3.0, alane.min.y + 3.0), Align2::LEFT_TOP, spec.label, FontId::proportional(10.0), Color32::from_gray(120));
            if spec.param == "pan" {
                // right is up, left is down
                painter.text(Pos2::new(rect.min.x + kw - 4.0, alane.min.y + 3.0), Align2::RIGHT_TOP, "R", FontId::proportional(9.0), Color32::from_gray(90));
                painter.text(Pos2::new(rect.min.x + kw - 4.0, alane.max.y - 3.0), Align2::RIGHT_BOTTOM, "L", FontId::proportional(9.0), Color32::from_gray(90));
            }
            for v in spec.guides {
                let y = y_of_v(v);
                lp.line_segment([Pos2::new(alane.min.x, y), Pos2::new(alane.max.x, y)], Stroke::new(1.0_f32, Color32::from_gray(30)));
            }
            if let Some(ti) = selected {
                let c = PALETTE[ti % PALETTE.len()];
                let drag = self.auto_drag.filter(|d| d.param == spec.param);
                let pts = apply_auto_drag(song.automation_points(ti, spec.param), drag);
                let rest = spec.rest(song, ti);
                if pts.is_empty() {
                    let what = if spec.param == "pan" { "a pan point (top: right, bottom: left)" } else { "a volume point" };
                    let tip = if crate::platform::touch_first() { format!("tap to add {what} · drag one to move it · long-press removes · double-tap clears") } else { format!("click to add {what} · drag to move · right-click removes · double-click clears") };
                    if spec.param == "pan" {
                        // the track's own pan, faint
                        let y = y_of_v(rest);
                        lp.line_segment([Pos2::new(alane.min.x, y), Pos2::new(alane.max.x, y)], Stroke::new(1.0_f32, crate::theme::faint(c, 90)));
                    }
                    lp.text(Pos2::new(alane.min.x + 6.0, alane.center().y), Align2::LEFT_CENTER, tip, FontId::proportional(11.0), Color32::from_gray(110));
                } else {
                    // the written points at their first pass (played-time axis)
                    let (al, ar) = (axis_at(alane.min.x), axis_at(alane.max.x));
                    let (left, right) = (rm.to_source(al as Tick).0, rm.to_source(ar as Tick).0);
                    let mut line = vec![Pos2::new(alane.min.x, y_of_v(score::Automation::value_at(&pts, left).unwrap_or(rest)))];
                    line.extend(pts.iter().filter(|p| (rm.to_played(p.0) as f32) > al && (rm.to_played(p.0) as f32) < ar).map(|p| Pos2::new(x_of(p.0 as f32), y_of_v(p.1))));
                    line.push(Pos2::new(alane.max.x, y_of_v(score::Automation::value_at(&pts, right).unwrap_or(rest))));
                    lp.add(egui::Shape::line(line, Stroke::new(1.5_f32, c)));
                    let r = if crate::platform::touch_first() { 5.0 } else { 3.5 };
                    for p in &pts {
                        lp.circle_filled(Pos2::new(x_of(p.0 as f32), y_of_v(p.1)), r, Color32::WHITE);
                    }
                    if let Some(d) = drag {
                        lp.text(Pos2::new(x_of(d.t as f32) + 8.0, y_of_v(d.v)), Align2::LEFT_CENTER, spec.show(d.v), FontId::proportional(11.0), Color32::WHITE);
                    }
                }
            }
        }

        // selection box
        if let Some(d) = self.drag.filter(|d| matches!(d.kind, DragKind::Marquee(_))) {
            let r = Rect::from_two_pos(d.origin, d.cur).intersect(grid);
            if r.width() > 0.0 || r.height() > 0.0 {
                painter.rect_filled(r, CornerRadius::ZERO, crate::theme::faint(crate::theme::ACCENT, 40));
                painter.rect_stroke(r, CornerRadius::ZERO, Stroke::new(1.0_f32, crate::theme::ACCENT), egui::StrokeKind::Inside);
            }
        }

        // a veil over a repeat's later passes: their notes are copies
        for (x0, x1) in ghost_passes.into_iter().chain(ghost_passes_order) {
            painter.rect_filled(Rect::from_min_max(Pos2::new(x0, grid.min.y), Pos2::new(x1, grid.max.y)), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(10, 14, 24, 70));
        }
        // the stretches a play order leaves out: a heavier veil (still editable)
        for (x0, x1) in unplayed {
            painter.rect_filled(Rect::from_min_max(Pos2::new(x0, grid.min.y), Pos2::new(x1, grid.max.y)), CornerRadius::ZERO, Color32::from_rgba_unmultiplied(40, 40, 40, 110));
        }

        // playhead (played time)
        let px = xa(playhead as f32);
        if px >= grid.min.x && px <= grid.max.x {
            painter.line_segment([Pos2::new(px, rect.min.y), Pos2::new(px, rect.max.y)], Stroke::new(2.0_f32, Color32::from_rgb(255, 80, 80)));
        }

        // Vol: the volume lane toggle, in the key column next to the velocity lane
        let touch = crate::platform::touch_first();
        // and Pan under it: under the "vel" label when the lane is tall
        // enough, else over it (two buttons share the lane's height)
        let vb_h = (if touch { 28.0 } else { 18.0_f32 }).min((lane.height() - 3.0) / 2.0);
        let vb_y = if lane.height() >= 2.0 * vb_h + 17.0 { lane.min.y + 15.0 } else { lane.max.y - 2.0 * vb_h - 2.0 };
        let vb = Rect::from_min_size(Pos2::new(rect.min.x + 2.0, vb_y), Vec2::new(kw - 4.0, vb_h));
        let b = egui::Button::selectable(self.show_volume, egui::RichText::new("Vol").size(11.0)).wrap_mode(egui::TextWrapMode::Extend);
        if ui.put(vb, b).on_hover_text("Volume automation lane for the selected track (View > Volume lane)").clicked() {
            self.show_volume = !self.show_volume;
        }
        let pb = vb.translate(Vec2::new(0.0, vb_h + 1.0));
        let b = egui::Button::selectable(self.show_pan, egui::RichText::new("Pan").size(11.0)).wrap_mode(egui::TextWrapMode::Extend);
        if ui.put(pb, b).on_hover_text("Pan automation lane for the selected track (View > Pan lane): SoundFont tracks and a MIDI device").clicked() {
            self.show_pan = !self.show_pan;
        }

        // Select toggle at the right end of the bar header
        let bw = if touch { 78.0 } else { 66.0 };
        let brect = Rect::from_min_size(Pos2::new(rect.max.x - bw - 2.0, rect.min.y + 1.0), Vec2::new(bw, HEADER_H - 2.0));
        let tip = if touch { "On: dragging a finger on empty space draws a selection box instead of scrolling" } else { "Dragging on empty space always draws a selection box with a mouse (Shift adds, Ctrl toggles); Alt+drag or middle-drag pans" };
        let b = egui::Button::selectable(self.select_mode, egui::RichText::new("⬚ Select").size(11.0)).wrap_mode(egui::TextWrapMode::Extend);
        if ui.put(brect, b).on_hover_text(tip).clicked() {
            self.select_mode = !self.select_mode;
        }
        if touch {
            // row zoom for fingers, left of Select: − + and Fit
            let mut x = brect.min.x - 4.0;
            for (label, tip, w) in [("Fit", "Rows a fingertip tall, grid steps wide enough to tap", 40.0), ("+", "Taller rows", 30.0), ("−", "Shorter rows", 30.0)] {
                x -= w;
                let r = Rect::from_min_size(Pos2::new(x, brect.min.y), Vec2::new(w, brect.height()));
                x -= 2.0;
                let b = egui::Button::new(egui::RichText::new(label).size(11.0)).wrap_mode(egui::TextWrapMode::Extend);
                if ui.put(r, b).on_hover_text(tip).clicked() {
                    match label {
                        "+" => self.zoom_rows(1.25, grid.height() * 0.5),
                        "−" => self.zoom_rows(0.8, grid.height() * 0.5),
                        _ => self.fit_fingers(quant),
                    }
                }
            }
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_rows_for_a_minor_and_c_major() {
        let am = Key::parse("A minor").unwrap();
        let c = Key::parse("C major").unwrap();
        for p in [57u8, 59, 60, 62, 64, 65, 67, 69] {
            assert!(in_scale(&am, p) && in_scale(&c, p), "{p}");
        }
        for p in [58u8, 61, 63, 66, 68] {
            assert!(!in_scale(&am, p) && !in_scale(&c, p), "{p}");
        }
        assert!(is_tonic(&am, 57) && is_tonic(&am, 69) && is_tonic(&am, 9));
        assert!(!is_tonic(&am, 60));
        assert!(is_tonic(&c, 60) && is_tonic(&c, 0) && !is_tonic(&c, 57));
    }

    #[test]
    fn notes_in_rect_overlap_and_pitch_bounds() {
        let notes = vec![
            Note::new(0, 100, 60, 100),   // ends at 100: touches t0=100 only at the edge -> out
            Note::new(50, 100, 62, 100),  // 50..150 overlaps 100..200
            Note::new(190, 50, 64, 100),  // starts inside
            Note::new(200, 10, 62, 100),  // starts at t1 -> out
            Note::new(120, 10, 59, 100),  // below the pitch range
            Note::new(120, 10, 65, 100),  // above
            Note::new(120, 10, 61, 100),  // inside
        ];
        let id = engine::arrange::RepeatMap::default();
        assert_eq!(notes_in_rect(&notes, &id, false, 100, 200, 61, 64), vec![1, 2, 6]);
        // pitch bounds are inclusive at both ends
        assert_eq!(notes_in_rect(&notes, &id, false, 100, 200, 59, 65), vec![1, 2, 4, 5, 6]);
        assert!(notes_in_rect(&notes, &id, false, 1000, 2000, 0, 127).is_empty());
        assert_eq!(notes_in_rect(&notes, &id, false, 0, 1, 60, 60), vec![0]);
        // bars 1-2 played twice: a box over the second pass finds the written notes
        let mut song = engine::presets::new_song("nes");
        song.sections.push(score::Section { name: "A".into(), start_bar: 1, end_bar: 2, repeat: 2, ..Default::default() });
        let map = engine::arrange::RepeatMap::new(&song);
        let two = 2 * song.bar_ticks(1);
        assert_eq!(notes_in_rect(&notes, &map, false, two + 100, two + 200, 61, 64), vec![1, 2, 6]);
    }

    #[test]
    fn row_zoom_keeps_the_pitch_under_the_pointer_and_fit_is_finger_sized() {
        let mut r = RollView { row_h: 10.0, scroll_pitch: 84.0, ..Default::default() };
        let y = 200.0; // 20 rows down: pitch 64
        let before = r.scroll_pitch - y / r.row_h;
        r.zoom_rows(2.0, y);
        assert_eq!(r.row_h, 20.0);
        assert!((r.scroll_pitch - y / r.row_h - before).abs() < 1e-4);
        r.zoom_rows(100.0, y);
        assert_eq!(r.row_h, ROW_H_MAX);
        r.zoom_rows(0.0001, y);
        assert_eq!(r.row_h, ROW_H_MIN);
        r.fit_fingers(PPQ as Tick / 4); // 1/16 grid
        assert_eq!(r.row_h, FIT_ROW_H);
        assert!(r.px_per_beat / 4.0 >= FIT_STEP_PX - 1e-3, "a grid step is {} pt", r.px_per_beat / 4.0);
        // time zoom keeps the tick under the pointer too
        r.scroll_x = 9600.0;
        let tick = r.scroll_x + 300.0 / r.px_per_beat * PPQ as f32;
        r.zoom_time(0.5, 300.0);
        assert!((r.scroll_x + 300.0 / r.px_per_beat * PPQ as f32 - tick).abs() < 1e-2);
    }
}
