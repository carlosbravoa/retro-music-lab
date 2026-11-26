//! `.score` v2: the plain-text song format Retro Music Lab edits, plus MIDI I/O.
//!
//! Positions are ticks at [`PPQ`] ticks per quarter note internally; the text
//! form shows `bar:beat` with a stated grid. See `docs/score-format-v2.md`.

pub mod model;
pub mod notes;
pub mod parse;
pub mod write;
pub mod midi;
pub mod expand;

pub use model::*;
pub use parse::{parse_score, ParseError};
pub use write::write_score;

/// Load a song from a `.score` or `.mid`/`.midi` file, picking by extension.
pub fn load_path(path: &std::path::Path) -> Result<Song, LoadError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let bytes = std::fs::read(path).map_err(|e| LoadError::Io(path.display().to_string(), e))?;
    let mut song = match ext.as_str() {
        "mid" | "midi" | "smf" => midi::import_midi(&bytes)?,
        _ => {
            let text = String::from_utf8_lossy(&bytes);
            parse_score(&text)?
        }
    };
    if song.source.is_empty() {
        song.source = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
    }
    Ok(song)
}

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("cannot read {0}: {1}")]
    Io(String, std::io::Error),
    #[error(transparent)]
    Parse(#[from] ParseError),
    #[error(transparent)]
    Midi(#[from] midi::MidiError),
}

/// The song's reverb room (`reverb_type:` in the header; `hall` when absent
/// or unknown).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReverbType {
    Room,
    #[default]
    Hall,
    Plate,
}

impl ReverbType {
    pub const ALL: [ReverbType; 3] = [ReverbType::Room, ReverbType::Hall, ReverbType::Plate];
    pub fn name(self) -> &'static str {
        match self {
            ReverbType::Room => "room",
            ReverbType::Hall => "hall",
            ReverbType::Plate => "plate",
        }
    }
    pub fn parse(s: &str) -> Option<ReverbType> {
        ReverbType::ALL.into_iter().find(|t| t.name().eq_ignore_ascii_case(s.trim()))
    }
    /// Decay time (seconds to fall 60 dB) when `reverb_time:` is absent.
    pub fn default_time(self) -> f32 {
        match self {
            ReverbType::Room => 0.8,
            ReverbType::Hall => 2.2,
            ReverbType::Plate => 1.6,
        }
    }
}

/// `reverb_type:` in the header (hall when absent or not one of room, hall, plate).
pub fn reverb_type(song: &model::Song) -> ReverbType {
    attr(&song.extra_header, "reverb_type").and_then(ReverbType::parse).unwrap_or_default()
}

/// Shortest and longest `reverb_time:` in seconds.
pub const REVERB_TIME_RANGE: (f32, f32) = (0.2, 10.0);

/// `reverb_time:` in seconds (the type's own time when absent; clamped to
/// [`REVERB_TIME_RANGE`]).
pub fn reverb_time(song: &model::Song) -> f32 {
    let t = reverb_type(song);
    attr(&song.extra_header, "reverb_time")
        .and_then(|v| v.trim().trim_end_matches('s').trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(REVERB_TIME_RANGE.0, REVERB_TIME_RANGE.1))
        .unwrap_or_else(|| t.default_time())
}

/// `master:` in the header as a gain factor: percent / 100, 0 to 2 (1 when absent).
pub fn master(song: &model::Song) -> f32 {
    master_percent(song) / 100.0
}

/// `master:` in percent, 0 to 200 (100 when absent or unreadable).
pub fn master_percent(song: &model::Song) -> f32 {
    attr(&song.extra_header, "master")
        .and_then(|v| v.trim().trim_end_matches('%').trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 200.0))
        .unwrap_or(100.0)
}

/// Set `master:` to `percent` (0..200, rounded); 100 removes the line.
pub fn set_master(song: &mut model::Song, percent: f32) {
    let v = percent.clamp(0.0, 200.0).round();
    if v == 100.0 {
        song.extra_header.retain(|(k, _)| k != "master");
    } else {
        set_attr(&mut song.extra_header, "master", format!("{v:.0}"));
    }
}

/// Set `reverb_type:` (hall, the default, removes the line).
pub fn set_reverb_type(song: &mut model::Song, t: ReverbType) {
    if t == ReverbType::Hall {
        song.extra_header.retain(|(k, _)| k != "reverb_type");
    } else {
        set_attr(&mut song.extra_header, "reverb_type", t.name());
    }
}

/// Set `reverb_time:` in seconds (None: the room's own time, no line).
pub fn set_reverb_time(song: &mut model::Song, secs: Option<f32>) {
    match secs {
        Some(t) => {
            let t = t.clamp(REVERB_TIME_RANGE.0, REVERB_TIME_RANGE.1);
            set_attr(&mut song.extra_header, "reverb_time", format!("{}", (t * 10.0).round() / 10.0));
        }
        None => song.extra_header.retain(|(k, _)| k != "reverb_time"),
    }
}

/// `artist:` in the header (empty when absent): who made the song, for the
/// tags of an audio export.
pub fn artist(song: &model::Song) -> &str {
    attr(&song.extra_header, "artist").map(str::trim).unwrap_or("")
}

/// `album:` in the header (empty when absent), for the tags of an audio export.
pub fn album(song: &model::Song) -> &str {
    attr(&song.extra_header, "album").map(str::trim).unwrap_or("")
}

/// Set a free-text header line such as `artist:` or `album:` (an empty or
/// blank value removes the line). A line break in `value` becomes a space,
/// since a header value is one line.
pub fn set_header_text(song: &mut model::Song, key: &str, value: &str) {
    let v: String = value.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    if v.trim().is_empty() {
        song.extra_header.retain(|(k, _)| k != key);
    } else {
        set_attr(&mut song.extra_header, key, v);
    }
}

/// Any track sends to the reverb or the chorus.
pub fn has_sends(song: &model::Song) -> bool {
    song.tracks.iter().any(|t| t.reverb() > 0.0 || t.chorus() > 0.0)
}

/// `strict: 1` in the header: hardware-accurate playback (one real chip per
/// type, drums cut each other) and a checker that treats overflow as an error.
pub fn is_strict(song: &model::Song) -> bool {
    matches!(attr(&song.extra_header, "strict"), Some("1") | Some("true") | Some("yes"))
}
