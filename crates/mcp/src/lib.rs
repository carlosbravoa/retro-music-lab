//! MCP server for Chipsmith. The server runs on its own thread (tokio) and
//! talks to the UI thread through a channel of [`Call`]s: every tool
//! invocation becomes one [`Request`], the app answers with JSON.
//!
//! Transport: streamable HTTP on 127.0.0.1:7878/mcp (set with `CHIPSMITH_MCP_PORT`).
//! Register in Claude Code once:
//! `claude mcp add --transport http chipsmith http://127.0.0.1:7878/mcp`

use serde::{Deserialize, Serialize};
use std::sync::mpsc;

/// A note as agents write it: `.score` vocabulary, not ticks.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NoteSpec {
    /// `bar:beat`, 1-based, e.g. "005:02.50".
    pub pos: String,
    /// Pitch name (`C4`, `F#3`), `n60`, or a drum name on percussion tracks (`Kick`).
    pub note: String,
    /// Duration in beats.
    pub dur: f64,
    /// 1..127, default 100.
    #[serde(default)]
    pub vel: Option<u8>,
    /// Per-note effects, e.g. `[["arp","0,4,7"]]`.
    #[serde(default)]
    pub effects: Vec<(String, String)>,
}

/// What a tool asks the app to do. The app (UI thread) is the only place that
/// owns the song, so every variant is handled there.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Request {
    /// Summary: title, key, tempo, time signature, length, tracks, instruments, sections.
    SongInfo,
    /// Full `.score` text, or one track, or a bar range (1-based inclusive).
    SongGet { track: Option<usize>, bars: Option<(u32, u32)> },
    /// Replace the whole song with `.score` text. Validated; errors carry line numbers.
    SongReplace { text: String },
    /// Replace one track's notes from `.score` note lines (a `## TRACK` header line is optional).
    TrackReplace { track: usize, text: String },
    /// Add notes to a track.
    NotesAdd { track: usize, notes: Vec<NoteSpec> },
    /// Remove notes starting inside a bar range, optionally only these pitches/drum names.
    NotesRemove { track: usize, bars: (u32, u32), pitches: Option<Vec<String>> },
    /// New track; `instrument` is a song instrument id, else General MIDI `program`.
    TrackAdd { name: String, instrument: Option<u32>, channel: Option<u8>, program: Option<u8> },
    TrackSetInstrument { track: usize, instrument: Option<u32> },
    /// Song instruments and the built-in templates per chip.
    InstrumentList,
    /// Add an instrument from params (`[["chip","nes"],["voice","pulse"],["duty","25"]]`)
    /// or from a template (`template: ("nes", "Lead 25%")`). Returns the new id.
    InstrumentAdd { name: String, params: Vec<(String, String)>, template: Option<(String, String)> },
    InstrumentSet { id: u32, name: Option<String>, params: Vec<(String, String)> },
    SectionsSet { sections: Vec<(String, u32, u32, u32)> },
    SetTempo { bpm: f64 },
    SetKey { key: String },
    TransportPlay { bars: Option<(u32, u32)> },
    TransportStop,
    TransportLocate { bar: u32 },
    TransportLoop { bars: Option<(u32, u32)> },
    /// Render bars (default: whole song) to a WAV file and return its path.
    RenderPreview { bars: Option<(u32, u32)>, path: Option<String> },
    ExportMidi { path: String },
    FileSave { path: Option<String> },
    FileOpen { path: String },
    /// Selected track, selected notes, playhead, view.
    UiSelection,
    Undo,
    Redo,
}

/// One tool call in flight: the request and where to send the JSON answer.
pub struct Call {
    pub req: Request,
    pub reply: mpsc::Sender<Result<serde_json::Value, String>>,
}

/// UI-side receiver; the server holds the matching sender.
pub type Bridge = mpsc::Sender<Call>;

/// Send a request and wait for the app's answer (used by the server task).
pub fn call(bridge: &Bridge, req: Request) -> Result<serde_json::Value, String> {
    let (tx, rx) = mpsc::channel();
    bridge.send(Call { req, reply: tx }).map_err(|_| "app is gone".to_string())?;
    rx.recv().map_err(|_| "app did not answer".to_string())?
}

/// Where the server listens. Filled in by the server implementation.
#[derive(Debug, Clone)]
pub struct ServerInfo {
    pub url: String,
}

/// Start the MCP server on a background thread. Implemented in `server.rs`.
pub fn start(bridge: Bridge) -> anyhow::Result<ServerInfo> {
    server::start(bridge)
}

pub mod server;
pub mod tools;
