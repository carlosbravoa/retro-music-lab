//! Persistent settings: `~/.config/retromusiclab/settings` as `key=value` lines.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// The longest device delay Setup > Output offers, in milliseconds.
pub const MAX_DEVICE_DELAY_MS: u32 = 250;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings {
    /// Where sound goes (Setup tab > Output): `output=speakers` (the
    /// default, also for files written before the key existed), `midi` (the
    /// MIDI device `midi_port` gets every track and the live keys) or `both`.
    pub output: engine::Output,
    /// The MIDI device chosen as the output, remembered while the output is
    /// the speakers so choosing it again is one tap.
    pub midi_port: String,
    /// With the device and the speakers both playing, how long the device
    /// waits so they line up: None is the audio buffer (`device_delay=auto`,
    /// the default), Some(ms) a fixed delay of 0..=250 ms (`device_delay=12`;
    /// `0`, the old "off", keeps meaning 0 ms). Setup tab > Output.
    pub device_delay: Option<u32>,
    /// MIDI input: "" none, "all" every input, otherwise a port name.
    pub midi_in_port: String,
    /// MIDI channel 10 plays the song's drum track whatever track is selected.
    pub midi_ch10_drums: bool,
    pub quant_div: u32,
    pub quant_triplet: bool,
    pub metronome: bool,
    /// Snap time (`snap_time=1`, the default): notes move to the grid when written.
    pub snap_time: bool,
    /// Snap key (`snap_key=0`, the default): notes move into the song key when written.
    pub snap_key: bool,
    pub velocity: u8,
    pub octave: i32,
    pub soundfont: String,
    pub last_file: String,
    /// 0 = auto-detect; otherwise a multiplier such as 1.0, 1.5, 2.0.
    pub ui_scale: f32,
    pub recent: Vec<String>,
    pub show_keys: bool,
    pub show_scope: bool,
    /// Finger-sized on-screen piano; defaults to on for touch screens.
    pub big_keys: bool,
    pub tutorials_done: Vec<String>,
    /// Tint the roll rows of the song key's scale (View > Shade scale rows).
    pub key_rows: bool,
    /// Context hints in the status bar (View > Hints).
    pub hints: bool,
    /// Pads tab of the bottom dock (View > Pads); defaults to on for touch
    /// screens.
    pub show_pads: bool,
    /// Pad banks, as written by `Pads::to_setting`.
    pub pads: String,
    /// Track the pads play on: `auto` or a track index.
    pub pads_track: String,
    /// Channels tab of the bottom dock (View > Channels), hidden by default.
    pub show_channels: bool,
    /// Mixer tab of the bottom dock (View > Mixer), hidden by default.
    pub show_mixer: bool,
    /// Piano roll row height in points (0: the platform default).
    pub roll_row_h: f32,
    /// Volume automation lane under the velocity lane (View > Volume lane).
    pub volume_lane: bool,
    /// Pan automation lane under the volume lane (View > Pan lane).
    pub pan_lane: bool,
    /// Check song tab of the bottom dock (View > Check song).
    pub show_check: bool,
    /// The dock's active tab (`dock_tab=pads|channels|check|mixer`); when it is not
    /// shown, the next shown tab is active.
    pub dock_tab: crate::dock::Tab,
    /// The dock shows its active tab (`dock_open=1`) or only its tab row.
    pub dock_open: bool,
    /// Other tracks' notes drawn faintly behind the selected track's (View > Ghost notes).
    pub show_ghosts: bool,
    /// Pitch bend ribbon and mod wheel beside the on-screen piano (View >
    /// Wheels); defaults to on for touch screens.
    pub show_wheels: bool,
    /// Semitones a full pitch bend moves, 1..=12 (Setup tab > Input).
    pub bend_range: u8,
    /// Android audio backend: AAudio by default, `opensles` to ask for the
    /// deprecated OpenSL ES path (Setup tab > Output; applies at the next
    /// start). AAudio falls back to OpenSL ES by itself when it cannot open.
    pub audio_opensles: bool,
    /// File > Export > Normalise audio exports (`normalize_exports=1`, the
    /// default): an audio export peaks at -1 dBFS.
    pub normalize_exports: bool,
    /// The format of the last audio export (`audio_format=flac`): the save
    /// dialog's default extension and the stems' format.
    pub audio_format: crate::encode::AudioFormat,
    /// File > Export > WAV bit depth (`wav_bits=16|24`), for WAV and FLAC.
    pub wav_bits: u16,
    /// File > Export > Quality (`export_quality=low|standard|best`), for MP3 and OGG.
    pub export_quality: crate::encode::Quality,
}

/// `output=` in the settings file.
pub fn output_id(o: engine::Output) -> &'static str {
    match o {
        engine::Output::Local => "speakers",
        engine::Output::Midi => "midi",
        engine::Output::Both => "both",
    }
}

/// Parse `output=`; anything unknown is the speakers.
pub fn output_from_id(v: &str) -> engine::Output {
    match v {
        "midi" => engine::Output::Midi,
        "both" => engine::Output::Both,
        _ => engine::Output::Local,
    }
}

fn path() -> Option<PathBuf> {
    Some(crate::library::base()?.join("settings"))
}

impl Settings {
    /// Settings before the file is read.
    pub fn defaults() -> Settings {
        Settings { quant_div: 4, snap_time: true, velocity: 100, show_keys: true, show_scope: true, big_keys: crate::platform::touch_first(), key_rows: true, hints: true, midi_ch10_drums: true, show_pads: crate::platform::touch_first(), dock_open: true, show_ghosts: true, show_wheels: crate::platform::touch_first(), bend_range: 2, normalize_exports: true, wav_bits: 16, ..Default::default() }
    }

    pub fn load() -> Settings {
        let mut s = Settings::defaults();
        let Some(p) = path() else { return s };
        let Ok(text) = std::fs::read_to_string(p) else { return s };
        s.parse(&text);
        s
    }

    /// Read `key=value` lines over these settings; unknown keys (an older
    /// version's, such as `pads_open`) are ignored, missing ones keep their value.
    pub fn parse(&mut self, text: &str) {
        let s = self;
        let map: BTreeMap<&str, &str> = text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())).collect();
        let get = |k: &str| map.get(k).copied();
        if let Some(v) = get("midi_port") {
            s.midi_port = v.to_string();
        }
        if let Some(v) = get("output") {
            s.output = output_from_id(v);
        }
        if let Some(v) = get("device_delay") {
            s.device_delay = v.trim().parse::<u32>().ok().map(|ms| ms.min(MAX_DEVICE_DELAY_MS));
        }
        if let Some(v) = get("midi_in_port") {
            s.midi_in_port = v.to_string();
        }
        if let Some(v) = get("midi_ch10_drums") {
            s.midi_ch10_drums = v == "1";
        }
        if let Some(v) = get("quant_div").and_then(|v| v.parse().ok()) {
            s.quant_div = v;
        }
        s.quant_triplet = get("quant_triplet") == Some("1");
        s.metronome = get("metronome") == Some("1");
        if let Some(v) = get("snap_time") {
            s.snap_time = v == "1";
        }
        if let Some(v) = get("snap_key") {
            s.snap_key = v == "1";
        }
        if let Some(v) = get("velocity").and_then(|v| v.parse().ok()) {
            s.velocity = v;
        }
        if let Some(v) = get("octave").and_then(|v| v.parse().ok()) {
            s.octave = v;
        }
        if let Some(v) = get("soundfont") {
            s.soundfont = v.to_string();
        }
        if let Some(v) = get("last_file") {
            s.last_file = v.to_string();
        }
        if let Some(v) = get("ui_scale").and_then(|v| v.parse().ok()) {
            s.ui_scale = v;
        }
        if let Some(v) = get("recent") {
            s.recent = v.split('|').filter(|x| !x.is_empty()).map(str::to_string).collect();
        }
        if let Some(v) = get("show_keys") {
            s.show_keys = v == "1";
        }
        if let Some(v) = get("show_scope") {
            s.show_scope = v == "1";
        }
        if let Some(v) = get("big_keys") {
            s.big_keys = v == "1";
        }
        if let Some(v) = get("key_rows") {
            s.key_rows = v == "1";
        }
        if let Some(v) = get("hints") {
            s.hints = v == "1";
        }
        if let Some(v) = get("show_pads") {
            s.show_pads = v == "1";
        }
        if let Some(v) = get("pads") {
            s.pads = v.to_string();
        }
        if let Some(v) = get("pads_track") {
            s.pads_track = v.to_string();
        }
        if let Some(v) = get("show_channels") {
            s.show_channels = v == "1";
        }
        if let Some(v) = get("show_mixer") {
            s.show_mixer = v == "1";
        }
        if let Some(v) = get("roll_row_h") {
            s.roll_row_h = v.parse().unwrap_or(0.0);
        }
        if let Some(v) = get("pan_lane") {
            s.pan_lane = v == "1";
        }
        if let Some(v) = get("volume_lane") {
            s.volume_lane = v == "1";
        }
        if let Some(v) = get("show_check") {
            s.show_check = v == "1";
        }
        if let Some(t) = get("dock_tab").and_then(crate::dock::Tab::from_id) {
            s.dock_tab = t;
        }
        if let Some(v) = get("dock_open") {
            s.dock_open = v == "1";
        }
        if let Some(v) = get("show_ghosts") {
            s.show_ghosts = v == "1";
        }
        if let Some(v) = get("show_wheels") {
            s.show_wheels = v == "1";
        }
        if let Some(v) = get("bend_range").and_then(|v| v.parse::<u8>().ok()) {
            s.bend_range = v.clamp(1, 12);
        }
        if let Some(v) = get("audio_backend") {
            s.audio_opensles = v == "opensles";
        }
        if let Some(v) = get("normalize_exports") {
            s.normalize_exports = v == "1";
        }
        if let Some(f) = get("audio_format").and_then(crate::encode::AudioFormat::from_ext) {
            // a format this build has no encoder for keeps the default
            if f.available() {
                s.audio_format = f;
            }
        }
        if let Some(v) = get("wav_bits") {
            s.wav_bits = if v == "24" { 24 } else { 16 };
        }
        if let Some(q) = get("export_quality").and_then(crate::encode::Quality::parse) {
            s.export_quality = q;
        }
        if let Some(v) = get("tutorials") {
            s.tutorials_done = v.split('|').filter(|x| !x.is_empty()).map(str::to_string).collect();
        }
    }

    pub fn push_recent(&mut self, path: &str) {
        self.recent.retain(|r| r != path);
        self.recent.insert(0, path.to_string());
        self.recent.truncate(8);
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(p, self.to_text());
    }

    /// The settings file's text.
    pub fn to_text(&self) -> String {
        format!(
            "output={}\nmidi_port={}\ndevice_delay={}\nmidi_in_port={}\nmidi_ch10_drums={}\nquant_div={}\nquant_triplet={}\nmetronome={}\nsnap_time={}\nsnap_key={}\nvelocity={}\noctave={}\nsoundfont={}\nlast_file={}\nui_scale={}\nrecent={}\nshow_keys={}\nshow_scope={}\nbig_keys={}\nkey_rows={}\nhints={}\nshow_pads={}\npads={}\npads_track={}\nshow_channels={}\nshow_mixer={}\nroll_row_h={}\nvolume_lane={}\npan_lane={}\nshow_check={}\ndock_tab={}\ndock_open={}\nshow_ghosts={}\nshow_wheels={}\nbend_range={}\naudio_backend={}\nnormalize_exports={}\naudio_format={}\nwav_bits={}\nexport_quality={}\ntutorials={}\n",
            output_id(self.output),
            self.midi_port,
            self.device_delay.map(|ms| ms.to_string()).unwrap_or_else(|| "auto".to_string()),
            self.midi_in_port,
            self.midi_ch10_drums as u8,
            self.quant_div,
            self.quant_triplet as u8,
            self.metronome as u8,
            self.snap_time as u8,
            self.snap_key as u8,
            self.velocity,
            self.octave,
            self.soundfont,
            self.last_file,
            self.ui_scale,
            self.recent.join("|"),
            self.show_keys as u8,
            self.show_scope as u8,
            self.big_keys as u8,
            self.key_rows as u8,
            self.hints as u8,
            self.show_pads as u8,
            self.pads,
            if self.pads_track.is_empty() { "auto" } else { &self.pads_track },
            self.show_channels as u8,
            self.show_mixer as u8,
            self.roll_row_h,
            self.volume_lane as u8,
            self.pan_lane as u8,
            self.show_check as u8,
            self.dock_tab.id(),
            self.dock_open as u8,
            self.show_ghosts as u8,
            self.show_wheels as u8,
            self.bend_range,
            if self.audio_opensles { "opensles" } else { "aaudio" },
            self.normalize_exports as u8,
            self.audio_format.ext(),
            self.wav_bits,
            self.export_quality.key(),
            self.tutorials_done.join("|")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::Tab;

    #[test]
    fn the_snaps_round_trip_and_default_to_time_on_key_off() {
        let d = Settings::defaults();
        assert!(d.snap_time && !d.snap_key);
        // a file from before the snaps keeps the defaults
        let mut old = Settings::defaults();
        old.parse("velocity=90\nmetronome=1\n");
        assert!(old.snap_time && !old.snap_key);
        for (t, k) in [(false, true), (true, true), (false, false)] {
            let mut s = Settings::defaults();
            s.pads_track = "auto".into();
            s.snap_time = t;
            s.snap_key = k;
            let text = s.to_text();
            assert!(text.contains(&format!("snap_time={}\nsnap_key={}\n", t as u8, k as u8)), "{text}");
            let mut back = Settings::defaults();
            back.parse(&text);
            assert_eq!(back, s);
        }
    }

    #[test]
    fn the_dock_tab_and_open_state_round_trip() {
        for (tab, open) in [(Tab::Channels, false), (Tab::Check, true), (Tab::Pads, false)] {
            let mut s = Settings::defaults();
            s.show_channels = true;
            s.pads_track = "auto".into();
            s.dock_tab = tab;
            s.dock_open = open;
            let text = s.to_text();
            assert!(text.contains(&format!("dock_tab={}\n", tab.id())), "{text}");
            let mut back = Settings::defaults();
            back.parse(&text);
            assert_eq!((back.dock_tab, back.dock_open, back.show_channels), (tab, open, true));
            assert_eq!(back, s);
        }
    }

    #[test]
    fn an_old_settings_file_without_the_dock_keys_loads() {
        // written before the dock had tabs: the old per-section keys are ignored
        let old = "show_pads=1\npads_open=0\nshow_channels=1\nchannels_open=0\nshow_check=1\nvelocity=90\n";
        let mut s = Settings::defaults();
        s.parse(old);
        assert!(s.show_pads && s.show_channels && s.show_check);
        assert_eq!((s.dock_tab, s.dock_open, s.velocity), (Tab::Pads, true, 90));
        assert!(!s.to_text().contains("pads_open"));
        // an unknown tab name keeps the default
        s.parse("dock_tab=piano\ndock_open=0\n");
        assert_eq!((s.dock_tab, s.dock_open), (Tab::Pads, false));
    }

    #[test]
    fn the_sound_output_round_trips_and_old_files_play_on_the_speakers() {
        for o in [engine::Output::Local, engine::Output::Midi, engine::Output::Both] {
            let mut s = Settings::defaults();
            s.output = o;
            s.midi_port = "DOREMiDi-FFA4 MIDI 1".into();
            s.pads_track = "auto".into();
            let mut back = Settings::defaults();
            back.parse(&s.to_text());
            assert_eq!(back, s);
        }
        // a file from before the Setup tab: a port but no output key
        let mut s = Settings::defaults();
        s.parse("midi_port=DOREMiDi-FFA4 MIDI 1\nvelocity=90\n");
        assert_eq!((s.output, s.midi_port.as_str()), (engine::Output::Local, "DOREMiDi-FFA4 MIDI 1"));
        s.parse("output=loud\n");
        assert_eq!(s.output, engine::Output::Local);
        assert_eq!(s.device_delay, None, "old files: the device is delayed a buffer in Both");
        s.parse("device_delay=0\n");
        assert_eq!(s.device_delay, Some(0), "the old 0 ms keeps its meaning");
        for d in [None, Some(0), Some(37), Some(250)] {
            s.device_delay = d;
            let mut back = Settings::defaults();
            back.parse(&s.to_text());
            assert_eq!(back.device_delay, d);
        }
        s.parse("device_delay=900\n");
        assert_eq!(s.device_delay, Some(MAX_DEVICE_DELAY_MS), "clamped");
        s.parse("device_delay=auto\n");
        assert_eq!(s.device_delay, None);
    }

    #[test]
    fn the_export_choices_round_trip_and_default_to_16_bit_standard_wav() {
        let d = Settings::defaults();
        assert_eq!((d.audio_format, d.wav_bits, d.export_quality), (crate::encode::AudioFormat::Wav, 16, crate::encode::Quality::Standard));
        let mut s = Settings::defaults();
        s.pads_track = "auto".into();
        s.audio_format = crate::encode::AudioFormat::Flac;
        s.wav_bits = 24;
        s.export_quality = crate::encode::Quality::Best;
        let text = s.to_text();
        assert!(text.contains("audio_format=flac\nwav_bits=24\nexport_quality=best\n"), "{text}");
        let mut back = Settings::defaults();
        back.parse(&text);
        assert_eq!(back, s);
        back.parse("audio_format=aiff\nwav_bits=12\nexport_quality=huge\n");
        assert_eq!((back.audio_format, back.wav_bits, back.export_quality), (crate::encode::AudioFormat::Flac, 16, crate::encode::Quality::Best));
    }
}
