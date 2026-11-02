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
