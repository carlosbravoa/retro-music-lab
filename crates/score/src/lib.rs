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

/// `strict: 1` in the header: hardware-accurate playback (one real chip per
/// type, drums cut each other) and a checker that treats overflow as an error.
pub fn is_strict(song: &model::Song) -> bool {
    matches!(attr(&song.extra_header, "strict"), Some("1") | Some("true") | Some("yes"))
}
