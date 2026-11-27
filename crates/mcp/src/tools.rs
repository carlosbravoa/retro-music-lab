//! The MCP tool surface: one tool per [`Request`] variant, plus the
//! `retromusiclab://song` and `retromusiclab://info` resources.
//!
//! Every handler builds a `Request`, hands it to the app through the bridge
//! (a blocking std channel, so it runs inside `spawn_blocking`) and turns the
//! JSON answer into tool content. An `Err(String)` from the app becomes a tool
//! result with `is_error = true`, never a JSON-RPC protocol failure.

use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{
        CallToolResult, ContentBlock, ErrorData, ListResourcesResult, PaginatedRequestParams,
        ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
        ResourceContents, ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
    tool, tool_handler, tool_router, RoleServer, ServerHandler,
};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::{call, Bridge, NoteSpec, Request};

/// URI of the live `.score` text resource.
pub const SONG_URI: &str = "retromusiclab://song";
/// URI of the song summary resource.
pub const INFO_URI: &str = "retromusiclab://info";

/// Instructions sent to the client at `initialize`.
pub const INSTRUCTIONS: &str = "Retro Music Lab is a retro (chiptune / General MIDI) music maker; the \
user has a song open in the app and you edit it live. Workflow: call `song_get` first and read \
the `.score` text (one note per line: `bar:beat note dur vNN [effects]`, positions 1-based like \
`005:02.50`, pitches like `C4`/`F#3`, durations in beats, GM drum names such as `Kick`/`Snare`/\
`HiHatC` on percussion tracks). Call `ui_selection` to see which track and bars the user is \
looking at and work there. Edit with `track_replace` (rewrite one track) or `notes_add` / \
`notes_remove` (small changes); use `song_replace` only for a whole new song. Listen with \
`transport_play` (optionally a bar range) and stop with `transport_stop`; `render_preview` \
writes a WAV you can analyse, `export_audio` the finished FLAC/MP3/OGG/WAV file or stems. Every edit tool is one undo step in the app (`undo` / `redo` \
mirror the user's history), so prefer a few meaningful edits over many tiny ones.";

/// A note as agents write it (mirrors `mcp::NoteSpec`, `.score` vocabulary).
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct NoteParam {
    /// Start position `bar:beat`, 1-based, e.g. `005:02.50` (bar 5, halfway through beat 2).
    pub pos: String,
    /// Pitch name (`C4` = MIDI 60, `F#3`, `Db3`), raw `n60`, or a GM drum name on percussion tracks (`Kick`, `Snare`, `HiHatC`).
    pub note: String,
    /// Duration in beats (quarter notes), e.g. 0.25, 0.5, 1, 2.
    pub dur: f64,
    /// Velocity 1..127 (default 100).
    #[serde(default)]
    pub vel: Option<u8>,
    /// Per-note effects as `[key, value]` pairs, e.g. `[["arp","0,4,7"],["slide","+2"],["duty","25"]]`.
    #[serde(default)]
    pub effects: Vec<(String, String)>,
}

impl From<NoteParam> for NoteSpec {
    fn from(n: NoteParam) -> Self {
        NoteSpec {
            pos: n.pos,
            note: n.note,
            dur: n.dur,
            vel: n.vel,
            effects: n.effects,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AssistDrumsParams {
    /// One of: rock, funk, breakbeat, halftime, four, march, shuffle.
    pub style: String,
    /// Bars `[first, last]`, 1-based inclusive.
    pub bars: (u32, u32),
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AssistFillParams {
    /// The bar to fill (1-based).
    pub bar: u32,
    /// Drum style (default rock).
    #[serde(default)]
    pub style: Option<String>,
    /// 0 = snare build, 1 = tom descent, 2 = syncopated + crash.
    #[serde(default)]
    pub variant: Option<u8>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AssistAccompanyParams {
    /// Chord names or roman numerals, `|` separates bars: "Am F C G", "i VI III VII", "Am | F G".
    pub progression: String,
    pub bars: (u32, u32),
    /// eighths (default), walking, octaves.
    #[serde(default)]
    pub bass_style: Option<String>,
    /// arp16 (default), stabs, pad.
    #[serde(default)]
    pub comp_style: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AssistTimingParams {
    pub track: usize,
    #[serde(default)]
    pub bars: Option<(u32, u32)>,
    /// Quantize strength 0..1 to the song grid (omit to skip quantizing).
    #[serde(default)]
    pub strength: Option<f32>,
    /// Swing percent 0..100 applied with the quantize.
    #[serde(default)]
    pub swing: Option<f32>,
    /// Random timing offset in ticks (960 per beat).
    #[serde(default)]
    pub humanize_ticks: Option<u32>,
    /// Random velocity offset.
    #[serde(default)]
    pub humanize_vel: Option<u8>,
    /// Strict chiptune: full quantize, 4 velocity levels, no doubled notes.
    #[serde(default)]
    pub strict: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AssistHarmonyParams {
    /// Track to analyse for out-of-key notes and clashes (default: selected track).
    #[serde(default)]
    pub track: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TrackParams {
    pub track: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ArrangeVaryParams {
    pub track: usize,
    pub bars: (u32, u32),
    /// "diatonic:+2" (scale steps), "octave:-1", "transpose:3" (semitones), "invert", "thin", "retrograde", "accent".
    pub variation: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TrackBarsParams {
    pub track: usize,
    pub bars: (u32, u32),
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DuplicateBarsParams {
    pub bars: (u32, u32),
    /// Destination bar (1-based); later material moves right.
    pub to_bar: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct InsertBarsParams {
    pub at_bar: u32,
    pub count: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BarsParams {
    pub bars: (u32, u32),
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SongGetParams {
    /// Only this track (0-based index as in `## TRACK n`). Omit for all tracks.
    #[serde(default)]
    pub track: Option<usize>,
    /// Only bars `[first, last]`, 1-based inclusive. Omit for the whole song.
    #[serde(default)]
    pub bars: Option<(u32, u32)>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SongReplaceParams {
    /// Complete `.score` v2 text (header, `## INSTRUMENT`, `## SECTION`, `## TRACK` blocks, note lines).
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PlaySetParams {
    /// Section names in play order, as on a `## PLAY` line: `Intro Verse Chorus Verse Chorus+2 x2`
    /// (`+n`/`-n` transposes that pass, `xN` plays it N times, quote names with spaces:
    /// `"Verse 1"`). Empty: remove the order, the song plays bar 1 to the end.
    pub order: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SongCheckParams {
    /// Optional complete `.score` v2 text to check instead of the open song. Nothing is loaded.
    pub text: Option<String>,
    /// List every out-of-key note (default: the first four of each track and section).
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TrackReplaceParams {
    /// Track index (0-based, as in `## TRACK n`).
    pub track: usize,
    /// `.score` note lines for the whole track (`bar:beat note dur vNN [effects]`); a leading `## TRACK` header line is optional.
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NotesAddParams {
    /// Track index (0-based).
    pub track: usize,
    /// Notes to add.
    pub notes: Vec<NoteParam>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NotesRemoveParams {
    /// Track index (0-based).
    pub track: usize,
    /// Bar range `[first, last]`, 1-based inclusive; notes starting inside it are removed.
    pub bars: (u32, u32),
    /// Only remove these pitches / drum names (e.g. `["C4","E4"]` or `["HiHatC"]`). Omit to remove everything in the range.
    #[serde(default)]
    pub pitches: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TrackAddParams {
    /// Track name shown in the UI, e.g. `Bass`.
    pub name: String,
    /// Song instrument id (`## INSTRUMENT id`) to play with; takes precedence over `program`.
    #[serde(default)]
    pub instrument: Option<u32>,
    /// MIDI channel 0..15; 9 is percussion (drum names allowed). Default: next free.
    #[serde(default)]
    pub channel: Option<u8>,
    /// General MIDI program 0..127 when no `instrument` is given (e.g. 33 = Electric Bass (finger)).
    #[serde(default)]
    pub program: Option<u8>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TrackSetInstrumentParams {
    /// Track index (0-based).
    pub track: usize,
    /// Song instrument id, or omit/null to fall back to the track's General MIDI program.
    #[serde(default)]
    pub instrument: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct InstrumentAddParams {
    /// Instrument name, e.g. `lead`.
    pub name: String,
    /// Synth parameters as `[key, value]` pairs: `[["chip","nes"],["voice","pulse"],["duty","25"]]` or `[["sf2","gm"],["program","80"]]`.
    #[serde(default)]
    pub params: Vec<(String, String)>,
    /// Start from a built-in template `[chip, template_name]`, e.g. `["nes","Lead 25%"]` (see `instrument_list`); `params` override it.
    #[serde(default)]
    pub template: Option<(String, String)>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct InstrumentSetParams {
    /// Instrument id (`## INSTRUMENT id`).
    pub id: u32,
    /// New name, if renaming.
    #[serde(default)]
    pub name: Option<String>,
    /// Parameters to set as `[key, value]` pairs, e.g. `[["duty","50"],["env","fast-decay"]]`.
    #[serde(default)]
    pub params: Vec<(String, String)>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SectionsSetParams {
    /// Full section list replacing the current one: `[name, first_bar, last_bar, repeat]`, bars 1-based inclusive, repeat >= 1.
    pub sections: Vec<(String, u32, u32, u32)>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetTempoParams {
    /// Initial tempo in beats per minute, e.g. 150.
    pub bpm: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MixSetParams {
    /// Track index (0-based) for `vol`, `pan`, `reverb` and `chorus`.
    #[serde(default)]
    pub track: Option<usize>,
    /// Track volume in percent, 0..150 (100 = as written).
    #[serde(default)]
    pub vol: Option<f32>,
    /// Track pan, -100 (left) .. 100 (right).
    #[serde(default)]
    pub pan: Option<f32>,
    /// Reverb send 0..100 (0 = dry; 20 is a little room).
    #[serde(default)]
    pub reverb: Option<f32>,
    /// Chorus send 0..100.
    #[serde(default)]
    pub chorus: Option<f32>,
    /// Song master level in percent, 0..200 (100 = unchanged), before the limiter.
    #[serde(default)]
    pub master: Option<f32>,
    /// The song's reverb room: `room`, `hall` (default) or `plate`.
    #[serde(default)]
    pub reverb_type: Option<String>,
    /// Reverb decay in seconds, 0.2..10 (0 = the room's own time).
    #[serde(default)]
    pub reverb_time: Option<f32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetKeyParams {
    /// Key as free text, e.g. `A minor`, `C major`.
    pub key: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct BarRangeParams {
    /// Bar range `[first, last]`, 1-based inclusive. Omit for the whole song.
    #[serde(default)]
    pub bars: Option<(u32, u32)>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TransportLocateParams {
    /// Bar to move the playhead to (1-based).
    pub bar: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenderPreviewParams {
    /// Bar range `[first, last]`, 1-based inclusive. Omit for the whole song.
    #[serde(default)]
    pub bars: Option<(u32, u32)>,
    /// Output WAV path; omit to let the app choose a temporary file.
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExportAudioParams {
    /// Output file for the whole mix; the extension picks the format: `.wav`, `.flac`, `.mp3` or `.ogg` (the reply says if this build lacks one).
    #[serde(default)]
    pub path: Option<String>,
    /// A folder for stems: one file per playing track (`NN Track name.ext`), all the song's length; muted tracks are skipped.
    #[serde(default)]
    pub stems: Option<String>,
    /// The stems' format (`wav`, `flac`, `mp3`, `ogg`); default: the extension of `path`, else `wav`.
    #[serde(default)]
    pub format: Option<String>,
    /// Scale to a -1 dBFS peak (stems: all by the full mix's gain). Omit to follow the app's File > Export setting.
    #[serde(default)]
    pub normalize: Option<bool>,
    /// WAV / FLAC bit depth, 16 (default) or 24.
    #[serde(default)]
    pub bits: Option<u16>,
    /// MP3 / OGG quality: `low`, `standard` (default; MP3 ~190 kbit/s, OGG ~160) or `best`.
    #[serde(default)]
    pub quality: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PathParams {
    /// File path.
    pub path: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct FileSaveParams {
    /// Where to save (`.score`); omit to save to the song's current path.
    #[serde(default)]
    pub path: Option<String>,
}

/// The rmcp server handler. One instance per MCP session; all share the bridge.
#[derive(Clone)]
pub struct RetroMusicLabServer {
    bridge: Bridge,
    tool_router: ToolRouter<Self>,
}

impl RetroMusicLabServer {
    pub fn new(bridge: Bridge) -> Self {
        Self {
            bridge,
            tool_router: Self::tool_router(),
        }
    }

    /// Send `req` to the app without stalling the async runtime.
    async fn ask(&self, req: Request) -> Result<Result<serde_json::Value, String>, ErrorData> {
        let bridge = self.bridge.clone();
        tokio::task::spawn_blocking(move || call(&bridge, req))
            .await
            .map_err(|e| ErrorData::internal_error(format!("bridge task failed: {e}"), None))
    }

    /// Run a request and convert the app's answer into a tool result.
    async fn run(&self, req: Request) -> Result<CallToolResult, ErrorData> {
        Ok(match self.ask(req).await? {
            Ok(value) => CallToolResult::success(vec![ContentBlock::text(value_to_text(&value))]),
            Err(msg) => CallToolResult::error(vec![ContentBlock::text(msg)]),
        })
    }
}

/// Strings pass through verbatim (that is how `song_get` returns `.score`
/// text); everything else is pretty-printed JSON.
fn value_to_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_else(|_| other.to_string()),
    }
}

#[tool_router]
impl RetroMusicLabServer {
    /// Write a drum pattern (kick, snare, hats) in a style into the song's drum track
    /// for a bar range, replacing drums there. Creates a drum track with a kit if none.
    /// Styles: rock, funk, breakbeat, halftime, four, march, shuffle.
    #[tool(name = "assist_drums")]
    async fn assist_drums(&self, Parameters(p): Parameters<AssistDrumsParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::AssistDrums { style: p.style, bars: p.bars }).await
    }

    /// Replace one bar of the drum track with a fill (use it on the last bar before a section change).
    #[tool(name = "assist_fill")]
    async fn assist_fill(&self, Parameters(p): Parameters<AssistFillParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::AssistFill { bar: p.bar, style: p.style, variant: p.variant }).await
    }

    /// Generate Bass and Comp tracks from a chord progression over a bar range
    /// (tracks are created if missing, notes in the range replaced). Roman numerals use the song key.
    #[tool(name = "assist_accompany")]
    async fn assist_accompany(&self, Parameters(p): Parameters<AssistAccompanyParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::AssistAccompany { progression: p.progression, bars: p.bars, bass_style: p.bass_style, comp_style: p.comp_style }).await
    }

    /// Quantize (strength, swing), humanize (random ticks/velocity) or strict-chiptune a track, optionally only a bar range.
    #[tool(name = "assist_timing")]
    async fn assist_timing(&self, Parameters(p): Parameters<AssistTimingParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::AssistTiming { track: p.track, bars: p.bars, strength: p.strength, swing: p.swing, humanize_ticks: p.humanize_ticks, humanize_vel: p.humanize_vel, strict: p.strict }).await
    }

    /// Harmony report (no edit): detected key with confidence, chord per bar with roman numerals,
    /// out-of-key notes and strong-beat clashes (with suggested pitches) for a track. Read it before
    /// writing a melody so your notes fit the song.
    #[tool(name = "assist_harmony")]
    async fn assist_harmony(&self, Parameters(p): Parameters<AssistHarmonyParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::AssistHarmony { track: p.track }).await
    }

    /// Move a track's notes that land on beats 1 and 3 but are not chord tones to the nearest chord tone.
    #[tool(name = "assist_snap_strong_beats")]
    async fn assist_snap_strong_beats(&self, Parameters(p): Parameters<TrackParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::AssistSnapStrongBeats { track: p.track }).await
    }

    /// Apply a one-click variation to a track's bar range: "diatonic:+2", "octave:-1",
    /// "transpose:3", "invert", "thin", "retrograde", "accent".
    #[tool(name = "arrange_vary")]
    async fn arrange_vary(&self, Parameters(p): Parameters<ArrangeVaryParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::ArrangeVary { track: p.track, bars: p.bars, variation: p.variation }).await
    }

    /// Write a counter-line (diatonic 3rds/6ths below the lead on each beat) for a track's bar range into a new track.
    #[tool(name = "arrange_counter_line")]
    async fn arrange_counter_line(&self, Parameters(p): Parameters<TrackBarsParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::ArrangeCounterLine { track: p.track, bars: p.bars }).await
    }

    /// Copy a bar range of every track so it starts at `to_bar`; later material moves right.
    #[tool(name = "arrange_duplicate_bars")]
    async fn arrange_duplicate_bars(&self, Parameters(p): Parameters<DuplicateBarsParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::ArrangeDuplicateBars { bars: p.bars, to_bar: p.to_bar }).await
    }

    /// Insert empty bars before `at_bar`.
    #[tool(name = "arrange_insert_bars")]
    async fn arrange_insert_bars(&self, Parameters(p): Parameters<InsertBarsParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::ArrangeInsertBars { at_bar: p.at_bar, count: p.count }).await
    }

    /// Delete a bar range (all tracks), closing the gap; the bars after keep their time signatures.
    #[tool(name = "arrange_delete_bars")]
    async fn arrange_delete_bars(&self, Parameters(p): Parameters<BarsParams>) -> Result<CallToolResult, ErrorData> {
        self.run(Request::ArrangeDeleteBars { bars: p.bars }).await
    }

    /// Summary of the open song: title, key, tempo, time signature (bar 1's; with `## TIME`
    /// lines also `time_changes`: `[{"bar": 9, "time_signature": "6/8"}]`, and `pickup_beats`
    /// when bar 1 is an upbeat), length in bars, tracks (index, name, channel, instrument,
    /// note count), instruments and sections. Positions everywhere are `bar:beat` of written
    /// bars, each bar in its own signature (beats are quarter notes).
    /// Cheap; call it to orient yourself before reading or editing, or after the user
    /// changed something. Returns JSON.
    #[tool(name = "song_info")]
    async fn song_info(&self) -> Result<CallToolResult, ErrorData> {
        self.run(Request::SongInfo).await
    }

    /// Read the open song as `.score` v2 text: header (`tempo`, `key`, `time_signature`),
    /// `## INSTRUMENT`, `## SECTION` and `## TRACK` blocks, then one note per line
    /// `bar:beat note dur vNN [effect=value ...]` (positions 1-based like `005:02.50`,
    /// pitches like `C4`, durations in beats, drum names on percussion tracks). Call this
    /// before editing. Narrow it with `track` (0-based) and/or `bars` `[first, last]`.
    #[tool(name = "song_get")]
    async fn song_get(
        &self,
        Parameters(p): Parameters<SongGetParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::SongGet {
            track: p.track,
            bars: p.bars,
        })
        .await
    }

    /// Replace the whole song with new `.score` text (header, instruments, sections,
    /// all tracks). Use it to load a composition you wrote from scratch; for changes to
    /// an existing song prefer `track_replace` or `notes_add`. The text is validated and
    /// errors carry line numbers. One undo step.
    #[tool(name = "song_replace")]
    async fn song_replace(
        &self,
        Parameters(p): Parameters<SongReplaceParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::SongReplace { text: p.text }).await
    }

    /// Static checks on the open song, or on `.score` text passed in `text` (parse errors
    /// with line numbers, unknown instrument parameters, undefined instruments, notes outside
    /// the key, chip voice budget, overlapping notes on mono voices, bad drum names). Returns
    /// a plain-text report ending in `OK`, `OK with N warning(s)` or `FAIL`. Call it after
    /// writing a song and fix what it reports before playing it to the user.
    #[tool(name = "song_check")]
    async fn song_check(
        &self,
        Parameters(p): Parameters<SongCheckParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::SongCheck { text: p.text, all: p.all }).await
    }

    /// Replace all notes of one track (0-based index) with `.score` note lines
    /// (`bar:beat note dur vNN [effects]`, one per line; a `## TRACK` header line is
    /// optional and ignored). The track's name, channel and instrument stay. This is the
    /// main editing tool when you rewrite a part; one undo step.
    #[tool(name = "track_replace")]
    async fn track_replace(
        &self,
        Parameters(p): Parameters<TrackReplaceParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::TrackReplace {
            track: p.track,
            text: p.text,
        })
        .await
    }

    /// Add notes to a track (0-based index) without resending its other notes. Each note
    /// has `pos` (`bar:beat`, 1-based, e.g. `003:02.50`), `note` (`C4`, `F#3`, `n60`, or a
    /// drum name like `Kick` on percussion tracks), `dur` in beats, optional `vel` 1..127
    /// and `effects` pairs like `["arp","0,4,7"]`. One undo step.
    #[tool(name = "notes_add")]
    async fn notes_add(
        &self,
        Parameters(p): Parameters<NotesAddParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let notes = p.notes.into_iter().map(NoteSpec::from).collect();
        self.run(Request::NotesAdd {
            track: p.track,
            notes,
        })
        .await
    }

    /// Remove notes from a track (0-based) that start inside bars `[first, last]`
    /// (1-based inclusive). With `pitches` only those pitch names / drum names are
    /// removed (e.g. `["HiHatC"]` to thin out hi-hats), otherwise everything in the
    /// range. One undo step.
    #[tool(name = "notes_remove")]
    async fn notes_remove(
        &self,
        Parameters(p): Parameters<NotesRemoveParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::NotesRemove {
            track: p.track,
            bars: p.bars,
            pitches: p.pitches,
        })
        .await
    }

    /// Create a new empty track and return its index. Give it a `name`, and either a
    /// song `instrument` id (chip synth, see `instrument_list`) or a General MIDI
    /// `program` 0..127. Use `channel` 9 for a percussion track so drum names work.
    /// Then fill it with `track_replace` or `notes_add`. One undo step.
    #[tool(name = "track_add")]
    async fn track_add(
        &self,
        Parameters(p): Parameters<TrackAddParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::TrackAdd {
            name: p.name,
            instrument: p.instrument,
            channel: p.channel,
            program: p.program,
        })
        .await
    }

    /// Change which instrument a track (0-based) plays: a song instrument id from
    /// `instrument_list` / `instrument_add`, or null to fall back to the track's General
    /// MIDI program. Use it to move a part from GM to a chip voice or vice versa. One undo step.
    #[tool(name = "track_set_instrument")]
    async fn track_set_instrument(
        &self,
        Parameters(p): Parameters<TrackSetInstrumentParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::TrackSetInstrument {
            track: p.track,
            instrument: p.instrument,
        })
        .await
    }

    /// List the song's instruments (id, name, params such as `chip=nes voice=pulse duty=25`)
    /// and the built-in templates available per chip (`nes`, `c64`, `atari`, `gameboy`, plus
    /// `gm` SoundFont programs). Read it before `instrument_add` / `track_set_instrument`.
    /// Returns JSON.
    #[tool(name = "instrument_list")]
    async fn instrument_list(&self) -> Result<CallToolResult, ErrorData> {
        self.run(Request::InstrumentList).await
    }

    /// Add an instrument and return its new id. Either start from a `template`
    /// `[chip, name]` (e.g. `["nes","Lead 25%"]`, see `instrument_list`) or give explicit
    /// `params` pairs such as `[["chip","nes"],["voice","pulse"],["duty","25"],["env","fast-decay"]]`
    /// or `[["sf2","gm"],["program","80"]]`; params override the template. One undo step.
    #[tool(name = "instrument_add")]
    async fn instrument_add(
        &self,
        Parameters(p): Parameters<InstrumentAddParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::InstrumentAdd {
            name: p.name,
            params: p.params,
            template: p.template,
        })
        .await
    }

    /// Edit an existing instrument by id: rename it and/or set synth parameters as
    /// `[key, value]` pairs (`duty`, `env`, `vib`, `sweep`, `wave`, `filter`, `program`...;
    /// keys depend on the chip, see `instrument_list`). Tracks using it change sound at
    /// once. One undo step.
    #[tool(name = "instrument_set")]
    async fn instrument_set(
        &self,
        Parameters(p): Parameters<InstrumentSetParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::InstrumentSet {
            id: p.id,
            name: p.name,
            params: p.params,
        })
        .await
    }

    /// Replace the arrangement labels (`## SECTION` blocks) with this list of
    /// `[name, first_bar, last_bar, repeat]` entries, bars 1-based inclusive, repeat
    /// usually 1. Sections are labels for navigation and looping; they do not move notes.
    /// One undo step.
    #[tool(name = "sections_set")]
    async fn sections_set(
        &self,
        Parameters(p): Parameters<SectionsSetParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::SectionsSet {
            sections: p.sections,
        })
        .await
    }

    /// Set the song's initial tempo in beats per minute (typical chiptune range
    /// 120-180). Mid-song changes are `## TEMPO` lines in the score text instead.
    /// One undo step.
    #[tool(name = "set_tempo")]
    async fn set_tempo(
        &self,
        Parameters(p): Parameters<SetTempoParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::SetTempo { bpm: p.bpm }).await
    }

    /// Set the song's key as free text (`A minor`, `C major`, `F# minor`). It is used by
    /// the harmony helpers and shown in the UI; it does not transpose notes. One undo step.
    #[tool(name = "set_key")]
    async fn set_key(
        &self,
        Parameters(p): Parameters<SetKeyParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::SetKey { key: p.key }).await
    }

    /// The mixer: set a track's `vol`, `pan`, `reverb` and `chorus` sends (give
    /// `track`), and/or the song's `master` level, `reverb_type` (room, hall, plate)
    /// and `reverb_time` (seconds). Values are percent like the score keys
    /// (`reverb=20` is a little room). Only the fields given change; one undo step.
    #[tool(name = "mix_set")]
    async fn mix_set(
        &self,
        Parameters(p): Parameters<MixSetParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::MixSet { track: p.track, vol: p.vol, pan: p.pan, reverb: p.reverb, chorus: p.chorus, master: p.master, reverb_type: p.reverb_type, reverb_time: p.reverb_time }).await
    }

    /// Start playback in the app so the user hears the result. Optional `bars`
    /// `[first, last]` (1-based inclusive) plays just that range from its first bar;
    /// omit to play from the current playhead. Returns at once; use `transport_stop` to stop.
    #[tool(name = "transport_play")]
    async fn transport_play(
        &self,
        Parameters(p): Parameters<BarRangeParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::TransportPlay { bars: p.bars }).await
    }

    /// Stop playback in the app; the playhead stays where it stopped so `transport_play` resumes there.
    #[tool(name = "transport_stop")]
    async fn transport_stop(&self) -> Result<CallToolResult, ErrorData> {
        self.run(Request::TransportStop).await
    }

    /// Move the playhead to the start of `bar` (1-based, a written bar) without starting
    /// playback, so the next `transport_play` or the user's space bar starts there. With
    /// repeats or a play order the result says which pass it went to (`section`, `pass`,
    /// `passes`, `played_bar`; the pass the playhead is in, else the next that plays it).
    #[tool(name = "transport_locate")]
    async fn transport_locate(
        &self,
        Parameters(p): Parameters<TransportLocateParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::TransportLocate { bar: p.bar }).await
    }

    /// Set the order the sections play in (the song's `## PLAY` line), one undo step:
    /// `Intro Verse Chorus Verse Chorus+2 x2`. Names must be section names; a pass can be
    /// transposed (`+2`) and repeated (`x2`); sections left out and bars outside sections
    /// do not play. Empty `order` removes it. Returns the `song_info` summary (with `play`,
    /// `played_bars`, `played_seconds`).
    #[tool(name = "play_set")]
    async fn play_set(
        &self,
        Parameters(p): Parameters<PlaySetParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::PlaySet { order: p.order }).await
    }

    /// Set the loop range to bars `[first, last]` (1-based inclusive) so playback repeats
    /// that part while you iterate on it; omit `bars` to clear the loop.
    #[tool(name = "transport_loop")]
    async fn transport_loop(
        &self,
        Parameters(p): Parameters<BarRangeParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::TransportLoop { bars: p.bars }).await
    }

    /// Render bars `[first, last]` (default: whole song) offline to a WAV file and return
    /// its path, so you can listen or analyse the audio without touching playback. Give
    /// `path` to choose the output file, else a temporary file is used.
    #[tool(name = "render_preview")]
    async fn render_preview(
        &self,
        Parameters(p): Parameters<RenderPreviewParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::RenderPreview {
            bars: p.bars,
            path: p.path,
        })
        .await
    }

    /// Export the song as a Standard MIDI File to `path` (`.mid`). Chip effects are
    /// approximated; tracks keep their channels and programs.
    #[tool(name = "export_midi")]
    async fn export_midi(
        &self,
        Parameters(p): Parameters<PathParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::ExportMidi { path: p.path }).await
    }

    /// Render the whole song to an audio file and/or stems, offline (playback is not
    /// touched). `path`'s extension picks the format: `.wav`, `.flac`, `.mp3`, `.ogg`.
    /// `stems` is a folder for one file per playing track. Tags: the song's title,
    /// `artist:` and `album:`. Returns the length, peak, normalise gain, sizes and files.
    /// For a quick listen use `render_preview` (always WAV).
    #[tool(name = "export_audio")]
    async fn export_audio(
        &self,
        Parameters(p): Parameters<ExportAudioParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::ExportAudio { path: p.path, stems: p.stems, format: p.format, normalize: p.normalize, bits: p.bits, quality: p.quality }).await
    }

    /// Save the song as `.score` text. Omit `path` to save to the file the song was opened
    /// from (fails if it has none). Ask the user before overwriting a file you did not create.
    #[tool(name = "file_save")]
    async fn file_save(
        &self,
        Parameters(p): Parameters<FileSaveParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::FileSave { path: p.path }).await
    }

    /// Open a `.score` (or `.mid`) file from `path` in the app, replacing the current song.
    /// Unsaved user edits are kept in the undo history, but check `song_info` / ask before
    /// discarding work.
    #[tool(name = "file_open")]
    async fn file_open(
        &self,
        Parameters(p): Parameters<PathParams>,
    ) -> Result<CallToolResult, ErrorData> {
        self.run(Request::FileOpen { path: p.path }).await
    }

    /// What the user is looking at right now: selected track, selected notes, visible bar
    /// range and playhead position. Call it before editing so your changes land where the
    /// user is working (e.g. the request "make this better" refers to the selection).
    /// Returns JSON.
    #[tool(name = "ui_selection")]
    async fn ui_selection(&self) -> Result<CallToolResult, ErrorData> {
        self.run(Request::UiSelection).await
    }

    /// Undo the last edit in the app (yours or the user's); each edit tool is one step.
    #[tool(name = "undo")]
    async fn undo(&self) -> Result<CallToolResult, ErrorData> {
        self.run(Request::Undo).await
    }

    /// Redo the last undone edit in the app (the inverse of `undo`); no-op when there is nothing to redo.
    #[tool(name = "redo")]
    async fn redo(&self) -> Result<CallToolResult, ErrorData> {
        self.run(Request::Redo).await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for RetroMusicLabServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(rmcp::model::Implementation::new(
            "retromusiclab",
            env!("CARGO_PKG_VERSION"),
        ))
        .with_instructions(INSTRUCTIONS)
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult::with_all_items(vec![
            Resource::new(SONG_URI, "song")
                .with_title("Open song (.score text)")
                .with_description("The live song as `.score` v2 text, same as `song_get` with no filters.")
                .with_mime_type("text/plain"),
            Resource::new(INFO_URI, "info")
                .with_title("Song summary")
                .with_description("Title, key, tempo, time signature, length, tracks, instruments, sections (same as `song_info`).")
                .with_mime_type("application/json"),
        ]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let (req, mime) = match request.uri.as_str() {
            SONG_URI => (
                Request::SongGet {
                    track: None,
                    bars: None,
                },
                "text/plain",
            ),
            INFO_URI => (Request::SongInfo, "application/json"),
            other => {
                return Err(ErrorData::resource_not_found(
                    format!("unknown resource {other}"),
                    Some(serde_json::json!({ "uri": other })),
                ))
            }
        };
        let value = self
            .ask(req)
            .await?
            .map_err(|msg| ErrorData::internal_error(msg, None))?;
        Ok(ReadResourceResult::new(vec![ResourceContents::text(
            value_to_text(&value),
            request.uri,
        )
        .with_mime_type(mime)])
        .into())
    }
}
