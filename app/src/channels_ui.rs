//! The channel view (View > Channels): the hardware channels of every chip
//! unit side by side, read-only, with the sound, track and note on each and
//! a level bar. In Hardware accurate mode there is one group per chip; in
//! the default loose mode the extra units show up as further groups, so the
//! user sees when a song needs more than the real chip.

use crate::theme::{self, TEXT_DIM};
use crate::App;
use chips::{VoiceInfo, VoiceKind};
use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Vec2};
use score::Song;

/// Default body height of the section, in points.
pub const HEIGHT: f32 = 110.0;
/// Smallest body height.
pub const MIN_HEIGHT: f32 = 70.0;
/// Width of one channel column.
const COL_W: f32 = 104.0;

/// Name of channel `voice` of `chip`, in hardware order.
pub fn channel_name(chip: &str, voice: u8, kind: VoiceKind) -> String {
    match chip {
        "nes" | "gameboy" => match (voice, kind) {
            (0, _) => "Pulse 1".into(),
            (1, _) => "Pulse 2".into(),
            (_, VoiceKind::Triangle) => "Triangle".into(),
            (_, VoiceKind::Wave) => "Wave".into(),
            (_, VoiceKind::Noise) => "Noise".into(),
            (_, VoiceKind::Dpcm) => "DPCM".into(),
            _ => format!("Ch {}", voice + 1),
        },
        "c64" => format!("Voice {}", voice + 1),
        "sampler" => format!("Sample {}", voice + 1),
        _ => format!("Ch {}", voice + 1),
    }
}

/// Sound name and who plays it: the track's name when exactly one track uses
/// the sound, else "n tracks".
pub fn sound_and_track(song: &Song, inst: u32) -> (String, String) {
    let name = song.instruments.iter().find(|i| i.id == inst).map(|i| i.name.clone()).unwrap_or_else(|| format!("sound {inst}"));
    let users: Vec<&str> = song.tracks.iter().filter(|t| t.instrument == Some(inst)).map(|t| t.name.as_str()).collect();
    let who = match users.len() {
        0 => String::new(),
        1 => users[0].to_string(),
        n => format!("{n} tracks"),
    };
    (name, who)
}

impl App {
    /// Each track's MIDI device channel (0..15) and whether another track
    /// plays on it too, re-built only when the document changed.
    pub fn device_channels(&mut self) -> &[(u8, bool)] {
        let rev = self.doc.revision;
        if self.dev_channels_cache.as_ref().is_none_or(|(r, _)| *r != rev) {
            let chans = engine::playable::device_channels(self.doc.song());
            // "shares" for every track on a channel more than one track uses,
            // the first one too
            let marked = chans.iter().map(|(c, _)| (*c, chans.iter().filter(|(o, _)| o == c).count() > 1)).collect();
            self.dev_channels_cache = Some((rev, marked));
        }
        &self.dev_channels_cache.as_ref().unwrap().1
    }

    /// Take the audio thread's latest channel snapshot (keeps the last copy
    /// when the lock is busy).
    pub fn poll_channels(&mut self) {
        if let Ok(v) = self.handle.status.voices.try_lock() {
            self.channels.clone_from(&v);
        }
    }
}

/// The section body: one group per unit side by side, scrolling sideways
/// when they do not fit. Takes exactly the height it is given.
pub fn channels_panel(ui: &mut egui::Ui, app: &mut App) {
    let shared: Vec<(u8, bool)> = app.device_channels().to_vec();
    let song = app.doc.song();
    // allocate exactly the body height and draw inside it: an egui panel takes
    // the height of its content, so anything taller would make it grow
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ui.available_height().max(MIN_HEIGHT * 0.5)), Sense::hover());
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    ui.set_clip_rect(rect.intersect(ui.clip_rect()));
    if app.channels.is_empty() {
        ui.label(RichText::new("No chip has sounded yet: play the song or a key to see its channels.").small().color(TEXT_DIM));
        return;
    }
    // frame margins, the group title and the scroll bar take about 34 pt
    let col_h = (rect.height() - 34.0).max(30.0);
    let multi = |chip: &str| app.channels.iter().any(|v| v.chip == chip && v.unit > 0);
    egui::ScrollArea::horizontal().auto_shrink([false, false]).show(&mut ui, |ui| {
        ui.horizontal_top(|ui| {
            let mut i = 0;
            while i < app.channels.len() {
                let first = app.channels[i];
                let n = app.channels[i..].iter().take_while(|v| v.chip == first.chip && v.unit == first.unit).count();
                let group = &app.channels[i..i + n];
                let title = format!("{}{}", chips::presets::chip_display_name(first.chip), if multi(first.chip) { format!(" #{}", first.unit + 1) } else { String::new() });
                draw_group(ui, song, &shared, &title, group, col_h);
                i += n;
            }
        });
    });
}

fn draw_group(ui: &mut egui::Ui, song: &Song, shared: &[(u8, bool)], title: &str, group: &[VoiceInfo], col_h: f32) {
    egui::Frame::new().fill(theme::PANEL_2).corner_radius(CornerRadius::same(5)).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(RichText::new(title).small().strong()).selectable(false));
            ui.horizontal(|ui| {
                for v in group {
                    draw_channel(ui, song, shared, v, col_h);
                }
            });
        });
    });
}

fn draw_channel(ui: &mut egui::Ui, song: &Song, shared: &[(u8, bool)], v: &VoiceInfo, h: f32) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(COL_W, h.max(30.0)), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(3), theme::BG);
    let text_x = rect.min.x + 4.0;
    let mut y = rect.min.y + 2.0;
    let line = |y: &mut f32, s: &str, size: f32, c: Color32| {
        if *y + size <= rect.max.y {
            let r = Rect::from_min_max(Pos2::new(text_x, *y), Pos2::new(rect.max.x - 12.0, *y + size + 2.0));
            ui.painter().with_clip_rect(r).text(Pos2::new(text_x, *y), Align2::LEFT_TOP, s, FontId::proportional(size), c);
        }
        *y += size + 3.0;
    };
    line(&mut y, &channel_name(v.chip, v.voice, v.kind), 10.0, TEXT_DIM);
    let Some(n) = v.note else { return };
    let dim = |c: Color32| if n.gate { c } else { theme::faint(c, 140) };
    let (sound, mut who) = sound_and_track(song, n.inst);
    // the track that played it, when the rack knows (a section swap or a
    // shared sound would otherwise read "n tracks")
    if let Some(t) = song.tracks.get(n.track as usize) {
        who = t.name.clone();
    }
    let dev = shared.get(n.track as usize).filter(|(_, s)| *s).map(|(c, _)| format!("MIDI ch {} shared", c + 1));
    let perc = song.instruments.iter().find(|i| i.id == n.inst).map(|i| i.get("kit").is_some()).unwrap_or(false);
    let note = if perc { score::notes::drum_name(n.key).map(str::to_string).unwrap_or_else(|| score::notes::note_name(n.key)) } else { score::notes::spell(n.key, song.key.as_deref()) };
    line(&mut y, &note, 13.0, dim(theme::TEXT));
    line(&mut y, &sound, 10.5, dim(theme::TEXT));
    if !who.is_empty() {
        line(&mut y, &who, 10.0, dim(TEXT_DIM));
    }
    if let Some(d) = &dev {
        line(&mut y, d, 10.0, dim(Color32::from_rgb(240, 190, 70)));
    }
    // level bar on the right edge, from the channel's volume (0..15)
    let bar = Rect::from_min_max(Pos2::new(rect.max.x - 8.0, rect.min.y + 3.0), Pos2::new(rect.max.x - 3.0, rect.max.y - 3.0));
    p.rect_filled(bar, CornerRadius::same(1), Color32::from_gray(40));
    let level = n.volume.min(15) as f32 / 15.0;
    let fill = Rect::from_min_max(Pos2::new(bar.min.x, bar.max.y - bar.height() * level), bar.max);
    p.rect_filled(fill, CornerRadius::same(1), dim(theme::OK));
    let dev_tip = if dev.is_some() { "\nOn a MIDI device this track shares its channel with another: the channel's first track sets its volume and pan" } else { "" };
    resp.on_hover_text(format!("{note}  vel {}  level {}/15{}{dev_tip}", n.vel, n.volume, if n.gate { "" } else { "  (releasing)" }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_names_follow_the_hardware() {
        let nes: Vec<String> = [VoiceKind::Pulse, VoiceKind::Pulse, VoiceKind::Triangle, VoiceKind::Noise].iter().enumerate().map(|(i, k)| channel_name("nes", i as u8, *k)).collect();
        assert_eq!(nes, ["Pulse 1", "Pulse 2", "Triangle", "Noise"]);
        assert_eq!(channel_name("gameboy", 2, VoiceKind::Wave), "Wave");
        assert_eq!(channel_name("c64", 2, VoiceKind::Sid), "Voice 3");
        assert_eq!(channel_name("atari", 3, VoiceKind::Pokey), "Ch 4");
    }

    #[test]
    fn a_shared_sound_names_its_track_count() {
        let mut song = engine::presets::new_song("nes");
        let lead = song.tracks[0].instrument.unwrap();
        let (_, who) = sound_and_track(&song, lead);
        assert_eq!(who, "Lead");
        let mut t = song.tracks[0].clone();
        t.name = "Lead 2".into();
        song.tracks.push(t);
        assert_eq!(sound_and_track(&song, lead).1, "2 tracks");
    }
}
