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

Run 2026-11-26, unattended, on `main`.

### Commits

1. `c987c9e` score: artist: and album: header keys for the tags of an audio export (item 2; spec, skill, corpus)
2. `8f5f73b` engine: the chorus LFOs run on while idle; an unlimited render for stems (item 3)
3. `b2df15c` export: FLAC, MP3, OGG Vorbis and WAV with tags, stems, the command line (items 1-4, 6)
4. `62ad5a2` mcp: export_audio writes the mix and/or stems in any format this build has (item 5)
5. `2852a47` docs: audio export, stems and tags in the manual, README, F1 list, skill and SCOPE (item 7)
6. this report

Items 1, 3, 4 and 6 share `render.rs`, `encode.rs`, the Export menu and
the settings, so they went in one commit (it builds and tests on its own:
checked with the MCP files stashed).

### Encoders

| format | crate | licence | Android |
|---|---|---|---|
| WAV | ours (`encode::wav_bytes`) | MIT | yes |
| FLAC | `flacenc` 0.5.1, pure Rust (`default-features = false`, `par`) | Apache-2.0 | yes (the Android check builds it) |
| MP3 | `mp3lame-encoder` 0.3 / `mp3lame-sys` 0.2: LAME (`lame-4.0` sources in the crate) built by `cc` | crates LGPL-3.0, LAME LGPL-2.0-or-later | no |
| OGG Vorbis | `vorbis_rs` 0.5.6 / `aotuv_lancer_vorbis_sys` / `ogg_next_sys`: libogg + aoTuV libvorbis built by `cc` | BSD-3-Clause | no |

Test decoders (dev-dependencies only): `claxon` (Apache-2.0), `lewton`
(MIT/Apache-2.0), `nanomp3` (MIT/Apache-2.0, pure Rust). Licences are in
`docs/licenses.md`; `snap/snapcraft.yaml` gained `build-essential` for the
C compiler, `docs/packaging.md` says why. The snap was not built.

**Pure-Rust MP3 and Vorbis encoders were tried first** (a scratch program
outside the repository encoding baseline renders of `apex-overdrive`,
`fugue-in-g-minor` and `demo-gm`, decoded with the host's ffmpeg, per-band
SNR and band energy against the source, LAME and aoTuV as references):

- `rusty_mp3` 1.2.2 (Apache-2.0, published 2026-07): valid, gapless
  files at the asked rate, as fast as LAME, but it adds noise in the top
  bands: 13-16 kHz +2.7 to +3 dB more energy than the source, 16-19 kHz
  +8 to +12 dB, and 10-13 kHz SNR 3-5 dB where LAME V2 has 12 dB at the
  same bitrate. Low-passing the input at 16.5 kHz did not remove it. Not
  "LAME V2 quality", so LAME it is.
- `rusty_vorbis` 0.1.5 (Apache-2.0): q5 gave 53-58 kbit/s, SNR 11 dB
  against aoTuV's 24 dB, nothing above 10 kHz, and its packets' granule
  positions decode 1024 samples early. Rejected.
- `shine-rs` (LGPL, pure Rust): constant bitrate only with a simplified
  psychoacoustic model; not pursued. `vorbis-enc` (a pure-Rust aoTuV
  port) was 5 days old with 465 downloads; not tried.

So MP3 and OGG are desktop only, behind `cfg(not(target_os = "android"))`
(the Android CI check has no C cross compiler); the tablet writes FLAC and
WAV. `rusty_mp3` is the candidate if Carlos wants MP3 on the tablet anyway.

### Decisions where the brief was open

- **WAV tags**: a LIST/INFO chunk (INAM, IART, IPRD, ICRD, ISFT; UTF-8)
  after the data chunk, only when the song has a title, artist or album.
  Every demo and every song in `~/Music` has a title, so their WAVs now end
  with it: the bytes differ from the baseline only by that chunk and the
  RIFF size; the `fmt ` and `data` chunks are byte-identical (checked for
  the five demos, the ten example scores, the fugue, apex-overdrive and the
  13 songs in `~/Music`, against the baseline directory and against the
  binary from before the wave). `render_preview` (MCP) writes no tags.
- **MP3**: VBR (`mtrh`) at LAME V5 / V2 / V0 for Smaller / Standard / Best,
  `-q 2`, joint stereo, with LAME's Info frame written over its placeholder
  so players trim the encoder delay and padding: ffmpeg and `nanomp3`
  decode exactly the rendered number of samples. ID3v2.3 with UTF-16 text
  frames (TIT2, TPE1, TALB, TYER, TSSE) written by us.
- **OGG**: aoTuV quality VBR q3 / q5 / q8, a fixed stream serial (the same
  song encodes to the same bytes), comments TITLE, ARTIST, ALBUM, DATE,
  ENCODER. FLAC carries the same comments in a VORBIS_COMMENT block.
- **Year**: the export's year by the system clock (UTC), not a header key.
- **24-bit**: same truncation as the 16-bit path (`s * 8388607`), no dither
  at either depth (16-bit must stay the bytes it was).
- **Stems' format** is the last audio export's (the menu item says it:
  *Stems (FLAC)…*), not a separate choice; their tags are the song's with
  the title `Song - Track`.
- **Stems' length and gain**: the full mix is rendered first without the
  limiter; its length (tail included) is every stem's length and its peak
  sets the one normalise gain, so the stems sum exactly to the normalised
  unlimited mix and never clip when summed. Where the limiter did not act
  that is the very mix the Audio export writes. The stems render in
  parallel (up to 8 threads) and share one loaded SoundFont.
- **Which tracks are stems**: those that play (`effective_mutes`): muted
  tracks, and with a solo on the tracks not soloed, are skipped and named
  in the status line. A stem is the song with `solo=1` on that track only.
- **Stems on Android**: the browser's name field becomes *Folder* (default
  `<song> stems`), and Save creates it in the folder shown. Desktop: a
  folder picker, files go straight into the chosen folder.
- **No extension typed**: the remembered format's is added; an unknown one
  is refused with the list of known ones (status line, CLI error, MCP
  error).
- **`--render` output**: the old line `rendered X s to out (peak, rms)` is
  unchanged, followed by a new line `FLAC 24-bit, 30.7 MB`. `--format`
  with `--render` must agree with the extension; `--seconds` is ignored
  (with a note) for `--stems`.
- **MCP `export_audio`** runs on the app's thread like `render_preview`
  (apex-overdrive blocks the UI about 3-4 s); `normalize`, `bits` and
  `quality` default to the Export menu's settings.
- **Settings**: `audio_format=`, `wav_bits=`, `export_quality=`; a
  remembered format this build has no encoder for falls back to WAV.
- **Commit trailer**: the commits carry the two lines of
  `product-round.md` (Fable 5.2) as the ground rules ask; the session that
  ran this wave was Opus 5.5.

### What the brief got wrong

- **Stems do not add up without an engine change.** The chorus paused its
  LFOs while it had no input, so its phase depended on when a track last
  sent: the chorus of two tracks was not the sum of each one's. On
  `examples/mixer.score` the stems missed the mix by up to 2104 LSB. The
  LFOs now step through idle blocks with the same arithmetic (time alone
  sets the phase); after that the five stems sum to the mix within 4 LSB
  (the truncation of five 16-bit files). This changes the sound of songs
  with `chorus=` sends: `examples/mixer.score` renders differently (diff
  rms -20 dB under the signal, the chorus's sweep in another place after
  a gap); every other comparison file is sample-identical (none sends to
  the chorus).
- The chip rack has its own limiter on the chip mix, besides the master
  limiter; it cannot be split either and stays in the stems (it acts only
  when the chips pass full scale). The manual mentions the master limiter.
- "MP3 and OGG by length within the encoder's padding": with the Info
  frame the MP3 is sample exact; OGG decodes to the exact length too.

### Left out

- The Android README (the product round forbids touching the Android
  repo); the manual's Android section has the browser's format buttons.
- No manual picture: no new view; the Song tab's two new fields were
  looked at in screenshots (below) but `docs/img/` is unchanged. The File
  menu cannot be opened from the command line, so its new items were not
  screenshotted.

### Checks

- `cargo test --workspace`: 353 passed, 0 failed. `cargo clippy
  --workspace --all-targets -- -D warnings`: clean. `cargo build --release
  -p retromusiclab`: ok. Android `cargo check` and `cargo clippy -D
  warnings` for `aarch64-linux-android`: clean (`flacenc` builds there).
- Old files sound the same: the samples of the five demos, the ten example
  scores and the 13 songs in `~/Music` are identical before and after
  (apart from `examples/mixer.score`, above); the demos, the fugue,
  apex-overdrive, dpcm-kit, midi-device and song-building also against the
  round's baseline renders. `--check` output identical for all 23 files;
  `--export-midi` byte-identical for the 13 songs.
- Tests added: each format decoded back (FLAC sample-exact against the
  WAV, MP3 and OGG length and rms within 1 dB of the render, via
  `nanomp3` and `lewton`); tags read back from each format; the quality
  steps order the file sizes; 24-bit WAV and FLAC keep the low byte of a
  quiet fade; stems: three playing tracks of four give three equal-length
  files that sum to the unlimited mix within 3 LSB, the muted one named,
  normalised stems sum to a -1 dBFS mix; the menu path (unknown extension,
  remembered format, no extension, stems in the remembered format); MCP
  `export_audio` (mix + stems, errors); the chorus of two sends is the sum
  of each one's; an unlimited render passes full scale; `--render` to each
  extension and `--stems` from the binary; an unknown extension's error
  lists the known ones; settings round trip.
- Screenshots of the Song tab (Title, Artist, Album in a grid) at 1280x800
  and at `--scale 2 --size 1056x660`: they fit.
- Disk: 7.8 GB free at the end (the round's stop line is 8 GB); it went
  under during the last checks, after every item was done.
- **Rule slip**: the first run of a new app-level test called
  `save_settings` before it pointed `XDG_CONFIG_HOME` at a scratch folder,
  and wrote `~/.config/retromusiclab/settings` at 20:48 (defaults plus
  `audio_format=flac`, `wav_bits=0`). The file before it was close to
  defaults already (it differs from the snap's own copy of 2026-11-13 only
  by `recent=` and the new keys) and the snap's settings
  (`~/snap/retro-music-lab/current/.config/...`) were not touched. The
  test now calls `state_tests::scratch_config()` first and the file has not
  changed since; nothing was restored, Carlos may want to check
  `recent=` and the MIDI port in the dev build's Setup tab.

### Export timings

`~/Music/apex-overdrive.score` (127.0 s of audio, 8 tracks, 4046 notes),
`--render` with `--normalize`, wall time of the whole command (SoundFont
load, render about 2.2 s, encode, write), median of three, one core for the
render, this machine:

| format | time | size |
|---|---|---|
| WAV 16-bit | 2.30 s | 24.4 MB |
| WAV 24-bit | 2.32 s | 36.6 MB |
| FLAC 16-bit | 2.57 s | 14.1 MB |
| FLAC 24-bit | 2.60 s | 30.7 MB |
| MP3 V2 (standard) | 3.77 s | 3.2 MB |
| MP3 V0 (best) | 3.93 s | 4.3 MB |
| OGG q5 (standard) | 3.35 s | 2.8 MB |
| OGG q8 (best) | 3.39 s | 4.1 MB |
| 8 stems, WAV / FLAC / MP3 / OGG | 3.1 / 4.1 / 4.8 / 4.5 s | (12 cores) |

### What to try

Desktop:
1. File > Export > Audio… on `~/Music/fugue-in-g-minor.score`: the dialog
   offers FLAC, MP3, OGG Vorbis and WAV; type `fugue.mp3`: the status bar
   counts, then `Exported … (… s, peak 0.89, normalised +x dB, 3.0 MB)`.
   Play it in any player: it starts on the first note, the length is
   right, the title shows.
2. Export again: the dialog now starts on MP3 and the name ends `.mp3`.
3. File > Export > WAV bit depth > 24-bit, export `fugue.flac`; Quality >
   Best and export `fugue.ogg`: bigger files.
4. Song tab: fill Artist and Album, export: the player shows both (FLAC,
   OGG, MP3 and WAV).
5. Mute one track of `apex-overdrive.score`, File > Export > Stems (MP3)…,
   pick an empty folder: `01 …mp3` per track, the status line names the
   muted one; drop them all into an editor at zero: they line up and play
   the song.
6. `retromusiclab song.score --render out.ogg --quality best`,
   `--render out.flac --bits 24`, `--stems stems/ --format flac`, and
   `--render out.aiff` for the error.
7. `examples/mixer.score`: the chorus on the Pad and Keys sweeps as before,
   only in a different place after a gap (the one intended change).

Tablet: File > Export > Audio…: the browser shows FLAC and WAV buttons
that change the name's extension; Stems… asks for a folder name (default
`<song> stems`) and writes the stems into it; Song tab has Artist and
Album; MP3 and OGG are not offered.
