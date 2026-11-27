# Retro Music Lab MCP server

Retro Music Lab runs an MCP server next to the UI so a coding agent (Claude Code or
any MCP client) can read and edit the song that is open in the app. Every tool
call becomes one request handled on the UI thread; edits land as named undo
steps, so the user can always step back.

## Endpoint

| Setting | Value |
|---|---|
| Transport | MCP streamable HTTP (POST/GET, JSON or SSE responses) |
| URL | `http://127.0.0.1:7878/mcp` |
| Port | `RML_MCP_PORT` (default `7878`); binds to `127.0.0.1` only |
| Auth | none unless `RML_MCP_TOKEN` is set, then `Authorization: Bearer <token>` is required on every request (401 otherwise) |

The server starts with the app on its own thread; `mcp::start(bridge)` returns
the URL immediately.

### Register in Claude Code

Without a token:

```
claude mcp add --transport http retromusiclab http://127.0.0.1:7878/mcp
```

With `RML_MCP_TOKEN=s3cret` exported before launching Retro Music Lab:

```
claude mcp add --transport http retromusiclab http://127.0.0.1:7878/mcp \
  --header "Authorization: Bearer s3cret"
```

Check with `claude mcp list`; the tools appear as `mcp__retromusiclab__<name>`.

### Quick check with curl

```
curl -s http://127.0.0.1:7878/mcp \
  -H 'Content-Type: application/json' -H 'Accept: application/json, text/event-stream' \
  -d '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"curl","version":"0"}}}'
```

A `Mcp-Session-Id` header comes back; send it on later requests.

## Vocabulary

Tools speak `.score` v2 (see `docs/score-format-v2.md`):

- Positions are `bar:beat`, 1-based: `001:01.00` is the first downbeat,
  `005:02.50` is bar 5 halfway through beat 2.
- Pitches are names like `C4` (MIDI 60), `F#3`, `Db3`, or raw `n60`. On
  percussion tracks (channel 9) use GM drum names: `Kick Snare Clap HiHatC
  HiHatP HiHatO TomLo TomMid TomHi Crash Ride Cowbell Tamb ...`.
- Durations are beats (quarter notes): `0.25`, `0.5`, `1`, `2`.
- Velocity is 1..127 (default 100). Effects are `key=value` tokens
  (`arp=0,4,7`, `slide=+2`, `duty=25`, `vib=4/0.3`, `cut=0.5`).
- Note names in every result (`song_get`, `notes_get`, `song_info`, the
  assist reports, `song_check`) are spelled for the song's `key:` (or the
  section's `key=`) and keep
  the spelling a note was written with (see the format's "Note lines").
- Tracks are referred to by their 0-based index (`## TRACK n`); bar ranges are
  `[first, last]`, 1-based inclusive. Instruments by their id (`## INSTRUMENT id`).

Results: tools that return text (`song_get`) return it verbatim; the rest return
pretty-printed JSON. When the app rejects a request (bad syntax, unknown track,
nothing to undo) the tool result is flagged `isError` and carries the message,
with line numbers for `.score` parse errors.

## Tools

| Tool | Parameters | Returns |
|---|---|---|
| `song_info` | none | JSON summary: title, key, tempo, time signature, length (`length_bars`, `duration_seconds` as written; `played_seconds` and `played_bars` too when a section has `repeat=` > 1 or the song has a play order, the length as it plays), `play` (the play order's entries as written: `["Intro", "Chorus+2 x2"]`, when it has one), tracks (each with its `range`, spelled for the key: `["D4", "Eb5"]` in G minor, and its mix: `vol`, `pan`, `reverb`, `chorus` in percent), `master` (percent), `reverb_type` (`room`, `hall`, `plate`), `reverb_time` (seconds), instruments, sections (each with its `transpose` and its own `key` when it has them); `time_signature` is bar 1's, and a song with `## TIME` lines also has `time_changes` (`[{"bar": 9, "time_signature": "6/8"}]`) and, when bar 1 is an upbeat, `pickup_beats`. Positions in every tool are `bar:beat` of written bars, each bar in its own signature |
| `song_get` | `track?: int`, `bars?: [first, last]` | `.score` text of the song, one track, or a bar range |
| `song_replace` | `text: string` (full `.score`) | validation diagnostics / ok |
| `song_check` | `text?: string` (full `.score`; omit to check the open song), `all?: bool` | plain-text report: parse errors with line numbers, unknown params, out-of-key notes (one line per track and section, each judged in its section's key; the first four named, every one with `all: true`), chip voice budget, overlaps, sample files that are missing (relative paths start at the open song's folder); ends `OK` / `OK with N warning(s)` / `FAIL` |
| `track_replace` | `track: int`, `text: string` (note lines; `## TRACK` header optional) | ok, note count |
| `notes_add` | `track: int`, `notes: [{pos, note, dur, vel?, effects?}]` | ok, note count |
| `notes_remove` | `track: int`, `bars: [first, last]`, `pitches?: [string]` | removed count |
| `track_add` | `name: string`, `instrument?: int`, `channel?: int`, `program?: int` | new track index |
| `track_set_instrument` | `track: int`, `instrument?: int` (null = GM program) | ok |
| `instrument_list` | none | JSON: song instruments and built-in templates per chip |
| `instrument_add` | `name: string`, `params?: [[key, value]]`, `template?: [chip, name]` | new instrument id |
| `instrument_set` | `id: int`, `name?: string`, `params?: [[key, value]]` | ok |
| `sections_set` | `sections: [[name, first_bar, last_bar, repeat]]` | ok |
| `set_tempo` | `bpm: number` | ok |
| `set_key` | `key: string` (e.g. `A minor`) | ok |
| `mix_set` | `track?: int`, `vol?` (0..150), `pan?` (-100..100), `reverb?` (0..100), `chorus?` (0..100) for that track; `master?` (0..200), `reverb_type?` (`room`/`hall`/`plate`), `reverb_time?` (seconds, 0.2..10; 0 = the room's own) for the song | the `song_info` summary; only the fields given change, one undo step. Writes the same keys as the score text (`reverb=20` on the TRACK line, `master: 80` in the header) |
| `transport_play` | `bars?: [first, last]` (written bars) | `playing`; with bars in a song with repeats or a play order, which pass the loop started: `played_bar`, `section`, `pass`, `passes`, `transpose` (the pass the playhead is in, else the next that plays them) |
| `transport_stop` | none | ok |
| `transport_locate` | `bar: int` (a written bar) | `bar`, and the pass it went to as for `transport_play`; `played: false` when a play order leaves the bar out (nothing moves) |
| `transport_loop` | `bars?: [first, last]` (written bars; omit to clear) | `loop`, `bars`, and the pass the loop covers |
| `play_set` | `order: string`: a `## PLAY` line's body, `Intro Verse Chorus+2 x2` (`+n` transposes that pass, `xN` repeats it, quote names with spaces); empty removes the order | the `song_info` summary (with `play`, `played_bars`, `played_seconds`); an unknown section name is an error and nothing changes; one undo step |
| `render_preview` | `bars?: [first, last]`, `path?: string` | path of the rendered WAV |
| `export_midi` | `path: string` | ok; the file plays as a MIDI device would: `vol=`/`pan=` and lanes as CC 7/CC 10, section swaps as program changes, `key:` as a key signature, `slide=` as pitch bend |
| `export_audio` | `path?: string`, `stems?: string` (a folder), `format?: wav\|flac\|mp3\|ogg`, `normalize?: bool`, `bits?: 16\|24`, `quality?: low\|standard\|best` | `path`'s extension picks the format (`.wav .flac .mp3 .ogg`; the error says which this build lacks); `stems` writes `NN Track name.ext` per playing track (muted ones skipped), all the mix's length, in `format` (default: `path`'s, else WAV); tags from `title:`, `artist:`, `album:`. `normalize` omitted: the app's File > Export setting. Returns seconds, peak, `normalised_db`, bytes, and for stems the files. Runs in the app's thread: a long song takes a few seconds |
| `file_save` | `path?: string` | saved path; a `.mid`/`.midi` path writes a MIDI file instead (as `export_midi`), the song keeps its own file |
| `file_open` | `path: string` | ok |
| `ui_selection` | none | JSON: selected track, selected notes, visible bars, playhead |
| `undo` | none | ok / error when nothing to undo |
| `redo` | none | ok / error when nothing to redo |
| `assist_drums` | `style`, `bars: [first, last]` | writes a kick/snare/hat pattern into the drum track (created if missing); 3/4 and 6/8 bars get the style's own pattern, other signatures the 4/4 one cut or run on (then the result has a `note` saying so) |
| `assist_fill` | `bar`, `style?`, `variant?: 0..2` | one-bar drum fill |
| `assist_accompany` | `progression`, `bars`, `bass_style?`, `comp_style?` | Bass + Comp tracks from chord names or roman numerals |
| `assist_timing` | `track`, `bars?`, `strength?`, `swing?`, `humanize_ticks?`, `humanize_vel?`, `strict?` | quantize / humanize / strict chiptune |
| `assist_harmony` | `track?` | report: key, `scale` and `also_in_key` (minor's raised sixth and seventh), `section_keys`, chord per bar (in its section's key), out-of-key notes, strong-beat clashes (note, chord and scale names spelled for the key: `Bb`, `Eb` in G minor) |
| `assist_snap_strong_beats` | `track` | moves strong-beat non-chord notes to chord tones |
| `arrange_vary` | `track`, `bars`, `variation` (`diatonic:+2`, `octave:-1`, `transpose:3`, `invert`, `thin`, `retrograde`, `accent`) | one-click variation |
| `arrange_counter_line` | `track`, `bars` | counter-line into a new track |
| `arrange_duplicate_bars` | `bars`, `to_bar` | copies bars of every track, later material moves right |
| `arrange_insert_bars` | `at_bar`, `count` | inserts empty bars (in the signature of the bar before them) |
| `arrange_delete_bars` | `bars` | deletes bars, closing the gap (the bars after keep their signatures) |

Every tool maps 1:1 onto a `mcp::Request` variant (`crates/mcp/src/lib.rs`);
parameter names and shapes mirror the variant fields.

## Resources

| URI | MIME | Content |
|---|---|---|
| `retromusiclab://song` | `text/plain` | the live `.score` text (same as `song_get` with no filters) |
| `retromusiclab://info` | `application/json` | the song summary (same as `song_info`) |

## Example workflows

### Add a bass line under the user's selection

1. `ui_selection` → the user has track 0 (`Lead`) selected, bars 5–12 visible.
2. `song_get { bars: [5, 12] }` → read the lead and the chord implied per bar.
3. `instrument_list` → there is a `nes` template `Bass Tri`.
4. `instrument_add { name: "bass", template: ["nes", "Bass Tri"] }` → id `4`.
5. `track_add { name: "Bass", instrument: 4 }` → track `2`.
6. `track_replace { track: 2, text: "005:01.00 A2 1 v100\n005:02.00 A2 1 v90\n..." }`.
7. `transport_loop { bars: [5, 12] }`, `transport_play { bars: [5, 12] }`; the
   user listens, asks for changes; `notes_remove` / `notes_add` for small fixes.
8. `transport_stop`, then `file_save` when they are happy. Each step 4–7 is one
   undo entry in the app.

### Load a song generated outside the app and tweak it

1. Generate a score with the Python tools, e.g. `rmm.py homage ... -o out.score`.
2. `file_open { path: "/abs/path/out.score" }` (or `song_replace` with the text
   if the agent built it in memory).
3. `song_info` → check tempo and sections; `set_tempo { bpm: 160 }` if needed.
4. `render_preview { bars: [1, 8] }` → inspect the WAV offline, or
   `transport_play` for the user.
5. `export_midi { path: "/abs/path/out.mid" }` to hand the result to other tools.
6. `export_audio { path: "/abs/path/out.flac" }` for the finished audio
   (`.mp3`/`.ogg` to share), or `export_audio { stems: "/abs/path/stems", format: "flac" }`
   for one file per track to mix elsewhere.

## Implementation notes

- Crate: `crates/mcp`, built on [`rmcp`](https://crates.io/crates/rmcp) 3.x
  (`transport-streamable-http-server`) served by `axum` on a dedicated std
  thread with a current-thread tokio runtime.
- `server::start_with(bridge, port, token)` is the testable entry point
  (`port = 0` picks a free port and returns it in the URL); `start` reads the
  environment and calls it.
- Tool handlers run the blocking channel round trip in `spawn_blocking`, so a
  slow UI thread never stalls other HTTP requests.
- Tests: `cargo test -p mcp` starts a server on a random port, fakes the app on
  the bridge, and drives it with rmcp's streamable-HTTP client.
