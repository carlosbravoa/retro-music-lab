//! Retro Music Lab engine: the UI-side [`Document`] (song + undo), the audio-side
//! [`Sequencer`], and the lock-free command/status plumbing between them.

pub mod arrange;
pub mod assist;
pub mod check;
pub mod document;
pub mod export;
pub mod fx;
pub mod nsf;
pub mod playable;
pub mod presets;
pub mod sequencer;
pub mod theory;

pub use document::{Document, EditSpan};
pub use playable::{effective_mutes, gm_for_sound, track_gain, track_pan, FxSettings, Playable, Route, RouteKind};
pub use sequencer::{create, AudioEngine, Command, Control, EngineHandle, MidiEvent, MidiMsg, Output, Status};
