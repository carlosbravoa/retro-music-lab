# Wave B: sampler and NES DPCM

Rules: `docs/plans/overnight-roadmap.md`. Goal: Carlos's own WAV samples on
pads and tracks, and the NES's fifth channel. Orientation:
`crates/chips/src/instrument.rs` (`InstrumentDef`, kits, `poly`),
`crates/chips/src/rack.rs` (units, voices, limiter), the cores in
`crates/chips/src/cores/`, `crates/sf2` (how a sample-based synth is driven
today), pads in `app/src/pads.rs` and `app/src/pads_ui.rs`, the instrument
editor in `app/src/inst_editor.rs`, the file browser in
`app/src/filebrowser.rs` (Android), `rfd` on the desktop.

## Item 1: sample files next to the song

A score may reference samples: `## INSTRUMENT 7 "kick" sample="kick.wav"
root=C4 loop=0 gain=100` (one-shot, pitched from `root`), or a kit:
`## INSTRUMENT 8 "mykit" kit=sample Kick="kick.wav" Snare="snare.wav"
HiHatC="hat.wav"`. Paths are relative to the score file's directory; the
app copies an imported WAV into `<song name>.samples/` beside the score on
save (and into the app's documents folder on Android), so a song folder is
self-contained. `crates/score` only stores the strings; loading lives in a
new `crates/chips/src/sample.rs`: WAV reader (PCM 8/16/24/32-bit and float,
mono or stereo mixed to mono), resampled to the engine rate at load,
`Arc<[f32]>`. Loading happens on the main thread at song load and when the
user imports; missing files produce a checker warning and a silent voice,
never a panic. Tests: WAV formats; path resolution; missing file.

## Item 2: sampler unit in the rack

A `Sampler` unit: `poly` voices (auto 8), linear-interpolation playback at
`2^((key-root)/12)` speed, optional loop (`loop=1` whole sample, or
`loop=start-end` in frames), a short ADSR (`env=` like the chips, default a
2 ms attack and a release that avoids clicks), velocity to gain, note-off
enters release. Kits map drum keys to samples; a kit's `poly` rule follows
the chip kits (`poly.max(3)`). The rack treats a sampler like any unit for
the limiter and `VoiceInfo` (chip name `"sampler"`), the Channels view shows
it. The checker's voice budget treats samplers as unlimited unless
`poly=` is set. Tests: pitch ratio, one-shot ends, loop sustains, release.

## Item 3: NES DPCM voice

`voice=dpcm` on `chip=nes` instruments with `sample="x.wav"` and `rate=0..15`
(the 16 hardware rates, NTSC table), and `voice=pcm` for 7-bit direct PCM
at the sample's own rate. At load, encode the WAV to 1-bit delta (the real
algorithm: 7-bit counter stepping ±2, clamped), store the encoded bytes;
playback decodes at the hardware rate into the `tnd` mixer term the NES core
already has (`crates/chips/src/cores/nes.rs`: "No DPCM yet"). A kit on the
DPCM channel maps drum keys to samples with per-key `rate`. In Hardware
accurate mode DPCM is the fifth channel with one voice; loose mode follows
`poly_limit`. Pitched DPCM: `rate` chooses the nearest table entry for the
key relative to `root`. Tests: encoder round trip (decode(encode(x)) tracks
x within the 7-bit step), the rate table, the voice is counted in accurate
mode.

## Item 4: import and pads

Instrument editor: "Sample…" button (desktop `rfd` open dialog, Android file
browser filtered to `.wav`) creating or replacing the instrument's sample;
for kits a per-drum-key sample list. Pads: a new pad sound kind
`Sample(instrument id)` in the assign menu under "Samples", and the
fixed-pitch `Note(n)` pads that already exist in the model get a menu entry
("Note…" with a pitch picker). A new pad bank "Samples" fills itself with the
song's sample instruments (first 16). Drag-and-drop of a WAV onto the window
(SDL drop file event) imports it as a new instrument on the desktop.
Tests: pad target for Sample pads (`pads::target_track`); import copies the
file beside the score.

## Item 5: docs

Format doc, skill (SKILL.md, `chips.md` gets DPCM and sampler sections,
format copy, an example song using a DPCM kit with a note that the WAVs are
not in the repo), README, F1, Android README (file browser for WAVs), MCP
docs if touched. Then the report under `## Report` here.

## Report

Commits, in order (main, on top of ff5a0ea):

- `e30b4fa` score: unknown blocks and attributes survive a round trip (item 0)
- `3d91dcd` sampler: instruments play WAV files next to the song, on a sampler unit in the rack (items 1 and 2)
- `c8dea1c` nes: the DMC plays samples as 1-bit DPCM or 7-bit PCM on the fifth channel (item 3)
- `6059250` samples: import WAVs from the editor, the File menu or a drop, and play them on pads (item 4)
- `1728108` docs: samples and the NES DMC in the README, the skill and an example song (item 5)
- `d15e715` rack: a note-on shares the instrument and sample path instead of copying them (fix, found in review)
- chipsmith-android `36823e8` docs: samples on the tablet (file browser for WAVs, kit rows, pad menus)

Every commit passed `cargo test --workspace`, clippy `-D warnings`, `cargo
build --release` and the Android `cargo check` + clippy. `./gradlew
assembleRelease -q` builds (APK not installed). Every skill example passes
`--check`; `dpcm-kit.score` says "OK with 2 warning(s)" because its WAVs are
not in the repo.

### Left out, and why

- **Items 1 and 2 share one commit.** The loader and the sampler unit are
  one data path (the defs carry the loaded sample to the voice); splitting
  them would have meant committing a state that loads samples nothing plays.
- **Sample kits get no pads of their own.** The Samples bank holds the
  song's single-file sample sounds (`sample=`, sampler or DMC). A kit of
  WAVs plays from the Drums bank on its drum track, like the chip kits.
- **Samples bank holds 14, not 16.** Pads 3 and 7 are Accent and Soft in
  every bank.
- **No drag and drop on Android.** SDL's drop event only fires on the desktop.

### Decisions where the brief was open

- **Samples stay at their own rate.** Playback resamples with linear
  interpolation anyway, and the Document does not know the engine's rate,
  so a `Sample` is `Arc<[f32]>` plus its rate, not resampled at load. DPCM
  is the exception: it is resampled to the DPCM bit rate and encoded at load.
- **Loading.** `Playable::with_samples` builds the instrument defs (with
  data) on the main thread. The sequencer now takes `p.defs` instead of
  parsing params in `set_song`. `Playable::new` keeps working and leaves
  samples silent. `Document` owns a `SampleBank`, a cache by absolute path
  that also keeps every sample alive on the main thread, so the audio thread
  never frees one.
- **A sample instrument needs no `chip=`.** `sample=` or `kit=sample` is
  enough, and `Instrument::chip()` reports `sampler` for it, so routing,
  section swaps and the checker treat it like a chip. `chip=sampler` also works.
- **`gain=` on a sampler is a percent** (default 100), as the brief wrote
  it. On chips it stays a 0..2 factor. Both are documented.
- **One-shot vs note-off.** A melodic sample enters its release on note-off
  (looped or not). Kit samples ring to their end. Any sample frees its voice
  when it ends (new `ChipCore::voice_done`). The sampler smooths levels with
  a 2 ms one-pole, so starts, releases and steals do not click.
- **Sampler polyphony.** 8 notes by default even with `strict: 1`, units
  are added up to 16 even in strict mode, and the checker leaves samplers
  out of the voice budget. A kit plays more than 3 notes at once unless
  `poly=` is set (then `poly.max(3)`).
- **DMC.** NES cores now have five channels; the Channels view shows DPCM.
  `Kick_rate=` sets the DPCM rate of one kit key. DPCM ignores velocity
  (hardware); PCM, written by software, follows it. `loop=1` sets the DPCM
  loop flag. To avoid a thump on the first hit, a song with a DPCM
  instrument parks the DMC at its start level (64) and moves the DC blocker
  with it, which makes the change itself silent. Songs without DPCM sound
  bit-for-bit as before. With the DMC at 64, triangle and noise get slightly
  quieter through the non-linear mixer, as on the console.
- **Saving.** `Document::save_as` copies every sample that is not already
  beside the score into `<stem>.samples/` and rewrites the path to be
  relative. The same file is copied once, and a different file with the
  same name becomes `name-2.wav`. Missing files are left as they are. An
  import stores the absolute path until then, on Android too (the documents
  folder is where the browser picks from).
- **The checker reads only WAV headers** (`probe_wav`, first 4 KB), because
  the Check panel re-runs on every edit. `check_at(song, base)` adds file
  checks to `check(song)`. It is used by `--check`, the Check panel and MCP
  `song_check`. `--render` and WAV export resolve paths against the score.
- **Forward compatibility.** An unknown `## BLOCK` keeps its comment lines
  too. It ends the track before it, and the next `##` ends it.
  `key="a b"` now tokenizes as one attribute: the writer already wrote
  spaced values that way, and the parser used to reject them.

### What the brief got wrong about the code

- The NES mixer had no DMC term to feed: `tnd_lut` is indexed by
  triangle and noise only. The DMC term is computed on the fly when its level
  is non-zero.
- `Sequencer::set_song` parsed `InstrumentDef`s on the audio thread, and
  `Rack::note_on` cloned the whole def on every note (allocations in the
  callback). The first moved into `Playable`, the second is fixed by
  `d15e715`. `spawn_unit` still boxes a new core on the audio thread when
  a chip runs out of voices, as before this wave.
- `chips` had no dependencies. It now depends on `score`, for drum names
  and `root=C4`.
- The pad model had no Samples bank slot to fill: banks were fixed at three.
  Saved settings with three banks still load, and the fourth bank is added.
- `kit=` meant only `basic` for chips, and `presets::kit` returns None for
  anything else. `kit=sample` is handled before that.

### What to try (desktop and tablet)

1. File > Import sample… (desktop: drop a WAV on the window): a new track
   named after the file. Play C4 (the file as recorded), then C5 and C3.
2. Sound tab: tick Loop while held on a sustained WAV and hold a key; drag
   the release slider and listen to the tail. Save the song somewhere new
   and look for `<song>.samples/` next to it.
3. Sound tab > + New sound > Sampler > Kit of WAVs, `+ Drum…` > Kick and
   Snare, pick two WAVs, and play them from a drum track (and the Drums pads).
4. Copy `skills/chipsmith-score/examples/dpcm-kit.score` somewhere with a
   `dpcm-kit.samples/kick.wav` and `snare.wav`, play it with Hardware
   accurate on, and watch the DPCM column in View > Channels. Try Rate 15
   against 7 in the editor to hear the grit.
5. NES DMC sample (DPCM)… on a melodic track with a bass WAV, `rate=9`:
   play up and down the octave; the pitch moves in the hardware's coarse steps.
6. Pads: the Samples bank lists your sample sounds; Edit, then a pad >
   Note… and Sample. On the tablet check that the seven left-column rows
   (four banks, octave, Repeat, Edit) still fit.
7. Rename or move a WAV away and open the song: the editor shows the name
   in red and Check song lists "will be silent"; nothing crashes.
8. Open a song from this build in the build from before tonight's run: it
   now fails on `sample=` instruments. In the other direction, a file with a
   made-up `## LYRICS` block or `colour=red` on a SECTION survives a save.
