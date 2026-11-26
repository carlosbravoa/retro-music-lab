# Wave Q: FLAC, OGG and MP3 export, stems, and tags

Written 2026-11-26. Ground rules: `docs/plans/product-round.md`. Waves O
and P are done; read wave P's report for the render path (reverb tail,
master level, normalise).

## Why

The only audio the app writes is a 16-bit WAV. Nobody shares a WAV: a
song goes to a phone, a chat or a video as MP3 or OGG, to an archive as
FLAC, and to another program as one file per track. Carlos renders FLAC
outside the app today (`~/Music/render-flac.sh` through FluidSynth).

## What to build

1. **One audio export with a format.** File > Export > Audio… replaces
   WAV audio. The format follows the file name's extension in the save
   dialog (filters: FLAC, MP3, OGG Vorbis, WAV; the last one used is
   remembered and is the default name's extension). The render stays in
   the background with the percent in the status bar, then the status
   line gives the length, the peak, the normalise gain and the file size.
   - **WAV**: 16-bit as today, and 24-bit (a persisted choice in the
     Export menu, *WAV bit depth*).
   - **FLAC**: 16 or 24-bit by the same choice. `flacenc` is pure Rust;
     verify its licence and that it builds for Android.
   - **MP3**: constant quality around 190 kbit/s (LAME V2) by default.
   - **OGG Vorbis**: quality around 160 kbit/s (q5) by default.
   - A persisted *Quality* choice in the Export menu with three steps
     (smaller, standard, best) that maps to each lossy encoder's setting.
   - Encoders: follow the crate rule of the ground rules (pure Rust when
     one works, else vendored C built by `cc`, behind
     `cfg(not(target_os = "android"))` when the Android check cannot build
     it). On a platform without an encoder its format is left out of the
     dialog and `--render` says the format is not in this build. Decode
     each format back in a test (a dev-dependency decoder such as
     `symphonia` or `claxon` is fine) to prove the files are valid. Write
     the encoders' licences into `docs/licenses.md`, and the build needs
     into `snap/snapcraft.yaml` and `docs/packaging.md`.
   - If no MP3 or no Vorbis encoder meets the rule, ship the others and
     say exactly what was tried.

2. **Tags.** Title from the song, and new optional header keys `artist:`
   and `album:` (Song tab fields beside Title) go into FLAC and OGG
   comments, ID3v2 in MP3 and a LIST/INFO chunk in WAV, with the year and
   `Retro Music Lab` as the encoder.

3. **Stems.** File > Export > Stems… asks for a folder and writes one
   file per track in the chosen format, named `NN Track name.ext`, each
   the song rendered with that track soloed, all the same length so they
   line up at zero in any editor. Muted tracks are skipped (say so in the
   status line). Reverb and chorus returns: each stem carries its own
   track's share (the simple way is a full render per track; fine).
   Normalise is not applied per stem: one gain for all of them, taken
   from the full mix, so the stems sum to the normalised mix. The limiter
   acts on the sum in the full mix and cannot be split; stems are written
   without it and the manual says the sum can differ where the limiter
   worked.

4. **Command line.** `--render out.<ext>` picks the format by extension
   (`.wav .flac .mp3 .ogg`), with `--bits 16|24`, `--quality
   low|standard|best`, `--normalize` (wave P) and `--stems DIR`
   (with `--format ext`, default wav). The usage text, the manual's
   command line section and the skill.

5. **MCP.** An `export_audio` tool (path, format by extension, normalise,
   stems folder) next to `export_midi`, documented in `docs/mcp-tools.md`
   and the skill's `mcp.md`. `render.preview` stays WAV.

6. **Android.** The export goes through the in-app file browser as the
   WAV export does today; the formats the Android build has are the ones
   it offers.

7. **Docs.** Manual (Saving and exporting), README (the formats list in
   the first paragraph and the Run block), F1 list if a shortcut is
   added, SCOPE.md's status paragraph gets one dated line for this round.

## Tests

- Each format: export a two-bar song, decode it, compare with the WAV
  render (FLAC exactly; MP3 and OGG by length within the encoder's
  padding and an rms within 1 dB).
- Tags read back from each format.
- 24-bit WAV and FLAC carry 24-bit samples (the low byte is not always
  zero for a quiet fade).
- Stems: N unmuted tracks give N files of equal length whose sum equals
  the unnormalised, unlimited mix within rounding.
- `--render` to each extension from the command line; an unknown
  extension is an error that lists the known ones.
- Timing: how long `~/Music/apex-overdrive.score` takes to export in each
  format, in the report.

## Not in this wave

Opus, AAC, video, uploading or sharing to a service, chip formats (GBS,
SID, SAP, VGM).

## Report
