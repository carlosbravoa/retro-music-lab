# Retro Music Lab chips, instruments and kits

Everything here is read from the Retro Music Lab source (`crates/chips`,
`crates/engine`). Parameter names are exactly what goes on an `## INSTRUMENT`
line. `retromusiclab --check` flags unknown keys and bad values.

## Chips at a glance

| `chip=` | voices per chip | voice kinds | pitch limits | notes |
|---|---|---|---|---|
| `nes` | 5 | 2 × pulse, 1 triangle, 1 noise, 1 DMC | pulse ≥ A1, triangle ≥ A0 | triangle has no volume envelope; noise is the drum channel; the DMC plays samples (DPCM) |
| `gameboy` (alias `gb`) | 4 | 2 × pulse, 1 wave, 1 noise | pulse/wave ≥ C2 | wave channel plays 8 preset tables or a custom one |
| `c64` (alias `sid`) | 3 | any waveform per voice | full range | hardware ADSR, one multimode filter per chip, sync and ring between voices |
| `atari` (alias `pokey`) | 4 | any distortion per channel | 8-bit dividers; `pair=1` for 16-bit precision | distortions are the sound; `clock` changes pitch resolution |
| `sampler` (or just `sample=`) | 8 per unit | WAV playback | none | not hardware: your own WAV files, see Sampler |

A song may use several chips and SoundFont tracks at once. By default it is
not bound to the hardware: when one chip's voices are all busy, Retro Music Lab
starts another copy of that chip (up to 16), and drum hits ring out side by
side. Put `strict: 1` in the header for hardware accuracy: one real chip per
type (extra notes steal voices, the checker reports overflow as an error) and
drums that cut each other on the shared channel.

## Common instrument parameters (all chips)

| key | value | meaning |
|---|---|---|
| `voice` | `pulse` `tri` `noise` (nes), `pulse` `wave` `noise` (gameboy); not used on c64/atari | which channel kind the instrument takes |
| `env` | `lead` `pluck` `bass` `pad` `organ` `short` `hit` `hw`, or `a,d,s,r` (seconds, seconds, 0..1, seconds) | software volume envelope (`hw` = hardware envelope, C64 default) |
| `vib` | `rate/depth[/delay]`, e.g. `5/0.2/0.3` | vibrato in Hz / semitones / seconds before it starts |
| `arp` | `0,4,7` | fast arpeggio over these semitone offsets, one note sounds like a chord |
| `arpspeed` | 1.. | frames per arp step (60 Hz frames) |
| `dutyseq` | `50,25,12` (nes/gb) | cycles the duty per frame; `dutyspeed` frames per step |
| `transpose` | semitones | shifts every note |
| `detune` | cents | slight detune (two pulses detuned = fat lead) |
| `poly` | 1.. | allow this many simultaneous notes (default 1) |
| `gain` | 0..2 | output level |
| `hz` | Hz | fixed pitch regardless of the note (sound effects) |
| `kit` | `basic` | turns the instrument into a drum kit (see Kits) |
| `gm` | 0..127 | on a MIDI device: this General MIDI program instead of the one picked for the chip voice |
| `gmkey` | 0..127 or a drum name (`Snare`) | on a MIDI device: percussion on channel 10, every note this drum |

## NES (`chip=nes`)

| key | values |
|---|---|
| `voice` | `pulse` (default), `tri`, `noise` |
| `duty` | `12` `25` `50` `75` (percent) |
| `timbre` | for noise: `long` (white) or `short` (metallic) |

Templates: `Lead 50%`, `Lead 25%`, `Lead 12.5%`, `Pluck` (dutyseq), `Arp chord`,
`Bass (triangle)`, `Noise`, `Drum kit`.

### NES DMC: DPCM and PCM samples

The 2A03's fifth channel plays samples. `voice=dpcm` encodes a WAV (at load,
with the hardware's algorithm: a 7-bit counter that each bit moves up or down
by 2) at one of 16 NTSC rates and decodes it at that rate, so it sounds as
gritty and as band-limited as on the console. `voice=pcm` writes 7-bit
levels at the WAV's own rate, the way games streamed voices through `$4011`.

| key | values |
|---|---|
| `voice` | `dpcm` or `pcm` |
| `sample` | `"file.wav"`, relative to the score |
| `rate` | 0..15 (NTSC: 0 = 4.2 kHz, 7 = 8.4 kHz, 9 = 11.2 kHz, 12 = 16.9 kHz, 15 = 33.1 kHz; default 15) |
| `root` | the key that plays the sample at `rate` (default C4); other keys pick the nearest table rate |
| `loop` | `1` loops while held |
| `kit=sample` + drum keys | `Kick="kick.wav" Snare="snare.wav"`, per-key rate `Snare_rate=12` |

```
## INSTRUMENT 4 "dmc drums" chip=nes voice=dpcm kit=sample Kick="kick.wav" Snare="snare.wav" Snare_rate=13 rate=11
## INSTRUMENT 5 "dmc bass"  chip=nes voice=dpcm sample="bass.wav" root=C3 rate=9 loop=1
```

DPCM has no volume control: velocity and `env` only start and stop the
sample (PCM follows velocity). Rate 15 is the top, so a pitched DPCM sample
needs a lower `rate` to go up. The DMC level also lowers the triangle and
noise a little through the real non-linear mixer. With `strict: 1` it is one
voice: DMC notes cut each other, as on the console. Classic use: a DPCM kick
and snare under a noise-channel hat, or a sampled bass line.

```
## INSTRUMENT 0 "lead"  chip=nes voice=pulse duty=50 env=lead vib=5/0.15/0.25
## INSTRUMENT 1 "pluck" chip=nes voice=pulse duty=25 env=pluck dutyseq=50,25,12 dutyspeed=2
## INSTRUMENT 2 "chord" chip=nes voice=pulse duty=50 env=organ arp=0,4,7
## INSTRUMENT 3 "bass"  chip=nes voice=tri env=bass
## INSTRUMENT 4 "drums" chip=nes voice=noise kit=basic
```

## Game Boy (`chip=gameboy`)

| key | values |
|---|---|
| `voice` | `pulse` (default), `wave`, `noise` |
| `duty` | `12` `25` `50` `75` |
| `wave` | `saw` `tri` `sine` `square` `organ` `pulse25` `bass` or 32 hex digits (one 4-bit sample each) |
| `timbre` | noise: `long` or `short` |

Templates: `Lead 50%`, `Lead 25%`, `Pluck 12.5%`, `Wave bass`, `Wave organ`,
`Arp chord`, `Noise`, `Drum kit`.

```
## INSTRUMENT 0 "lead"  chip=gameboy voice=pulse duty=50 env=lead vib=5/0.15/0.25
## INSTRUMENT 1 "bass"  chip=gameboy voice=wave wave=bass env=bass
## INSTRUMENT 2 "organ" chip=gameboy voice=wave wave=organ env=organ
## INSTRUMENT 3 "drums" chip=gameboy voice=noise kit=basic
```

## C64 SID (`chip=c64`)

| key | values |
|---|---|
| `wave` | `tri` `saw` `pulse` `noise`, combined with `+` (`tri+pulse`) |
| `pw` | 0..1 pulse width (0.5 = square) |
| `adsr` | four values 0..15, SID hardware envelope (`0,8,10,8`); omit `env` when using it |
| `env` | software envelope instead of the hardware one (then `adsr` is forced open) |
| `filter` | `1` routes this voice through the chip filter |
| `fmode` | `lp` `bp` `hp` (chip-wide) |
| `cutoff` | 0..1 (chip-wide) |
| `res` | 0..1 resonance (chip-wide) |
| `sync` | `1` hard-sync to the previous voice |
| `ring` | `1` ring-modulate with the previous voice (triangle only) |

Templates: `Pulse lead`, `Saw bass`, `Tri pad`, `Arp chord`, `Sync lead`,
`Noise`, `Drum kit`.

```
## INSTRUMENT 0 "lead" chip=c64 wave=pulse pw=0.3 adsr=0,8,10,8 vib=6/0.15/0.3
## INSTRUMENT 1 "bass" chip=c64 wave=saw adsr=0,6,8,6 filter=1 fmode=lp cutoff=0.35 res=0.3
## INSTRUMENT 2 "pad"  chip=c64 wave=tri adsr=8,8,12,10
## INSTRUMENT 3 "drums" chip=c64 wave=noise kit=basic
```

## Atari POKEY (`chip=atari`)

| key | values |
|---|---|
| `dist` | `pure` (clean tone), `poly4` (buzz), `poly5`, `poly17` (noise), `poly5+4`, `poly5+17` |
| `clock` | `64k` (default), `15k` (low, coarse), `1.79m` (fine, high; needs `pair=1` for low notes) |
| `pair` | `1` joins two channels into one 16-bit channel (uses 2 of the 4) |
| `poly9` | `1` shorter noise polynomial |

Templates: `Pure lead`, `Pure 16-bit lead`, `Buzz bass`, `Gritty lead`,
`Arp chord`, `Noise`, `Drum kit`.

```
## INSTRUMENT 0 "lead" chip=atari dist=pure env=lead vib=5/0.15/0.25
## INSTRUMENT 1 "lead16" chip=atari dist=pure clock=1.79m pair=1 env=lead
## INSTRUMENT 2 "bass" chip=atari dist=poly4 env=bass
## INSTRUMENT 3 "drums" chip=atari dist=poly17 kit=basic
```

## Sampler (`sample=`)

Plays WAV files (PCM 8/16/24/32-bit or float, mono or stereo, any rate). No
`chip=` is needed; `chip=sampler` is the same.

| key | values |
|---|---|
| `sample` | `"file.wav"`; relative paths start at the score's folder |
| `root` | key at which the file plays at its own speed (default `C4`) |
| `loop` | `0` once (default), `1` whole file while held, `start-end` frames |
| `gain` | percent, default 100 (unlike the chips' 0..2 factor) |
| `env` | as for chips; default 2 ms attack, full sustain, 50 ms release |
| `poly` | notes at once (default 8, also with `strict: 1`) |
| `vib` `arp` `transpose` `detune` | as for chips (they move the playback speed) |
| `kit=sample` + drum keys | `Kick="k.wav" Snare="s.wav" HiHatC="h.wav"` (any GM drum name, or `n36=`); each plays once to its end |

```
## INSTRUMENT 6 "vox"  sample="vox.wav" root=A3 loop=0
## INSTRUMENT 7 "pad"  sample="pad.wav" root=C4 loop=2400-44100 env=0.3,0,1,0.8
## INSTRUMENT 8 "kit"  kit=sample Kick="kick.wav" Snare="snare.wav" HiHatC="hat.wav"
```

Only reference files the user has. `retromusiclab --check` warns about missing
or unreadable files; those notes are silent. The app copies samples into
`<song>.samples/` when it saves a song.

## SoundFont / General MIDI instruments

A track without `instrument=` plays General MIDI `program=` through the
bundled SoundFont; `channel=9` is the GM drum kit. An explicit SoundFont
instrument is `## INSTRUMENT n "name" sf2=gm bank=0 program=80`; `bank=128`
marks a kit. Playing on a hardware synth is not part of the song: the
app's sound output (Setup tab, or `--midi-out NAME`) sends every track
there, each on its own channel with its GM program (chip voices map to the
nearest one; `gm=N` on a chip sound picks another). Percussion sounds go to
channel 10: a kit's keys as written, a sound with `gmkey=Snare` always that
drum, and a noise sound written at pitches on a drum ladder (below C3 kick,
C3 snare, C4 closed hat, C5 open hat, C6 and up crash). Arpeggios (`arp=`)
step on the device as on the chip; the track volume and the volume lane are
CC 7, the pan and the pan lane CC 10. Older songs may carry `## INSTRUMENT n "name" midi=out
channel=0 program=80`; it still works (that channel and program on the
device, the SoundFont otherwise), but new songs do not need it.

`program=` takes a number or a General MIDI name, on TRACK and
INSTRUMENT lines: `program=68`, `program=Oboe`, `program="Acoustic Grand
Piano"` (case, spaces and punctuation do not matter: `program=acousticgrandpiano`
works too). A saved file keeps the number. The 128 programs, 0-based, in
the sound picker's families:

| programs | family | number and name |
|---|---|---|
| 0–7 | Piano | 0 Acoustic Grand Piano · 1 Bright Acoustic Piano · 2 Electric Grand Piano · 3 Honky-tonk Piano · 4 Electric Piano 1 · 5 Electric Piano 2 · 6 Harpsichord · 7 Clavi |
| 8–15 | Chromatic percussion | 8 Celesta · 9 Glockenspiel · 10 Music Box · 11 Vibraphone · 12 Marimba · 13 Xylophone · 14 Tubular Bells · 15 Dulcimer |
| 16–23 | Organ | 16 Drawbar Organ · 17 Percussive Organ · 18 Rock Organ · 19 Church Organ · 20 Reed Organ · 21 Accordion · 22 Harmonica · 23 Tango Accordion |
| 24–31 | Guitar | 24 Acoustic Guitar (nylon) · 25 Acoustic Guitar (steel) · 26 Electric Guitar (jazz) · 27 Electric Guitar (clean) · 28 Electric Guitar (muted) · 29 Overdriven Guitar · 30 Distortion Guitar · 31 Guitar Harmonics |
| 32–39 | Bass | 32 Acoustic Bass · 33 Electric Bass (finger) · 34 Electric Bass (pick) · 35 Fretless Bass · 36 Slap Bass 1 · 37 Slap Bass 2 · 38 Synth Bass 1 · 39 Synth Bass 2 |
| 40–47 | Strings | 40 Violin · 41 Viola · 42 Cello · 43 Contrabass · 44 Tremolo Strings · 45 Pizzicato Strings · 46 Orchestral Harp · 47 Timpani |
| 48–55 | Ensemble | 48 String Ensemble 1 · 49 String Ensemble 2 · 50 SynthStrings 1 · 51 SynthStrings 2 · 52 Choir Aahs · 53 Voice Oohs · 54 Synth Voice · 55 Orchestra Hit |
| 56–63 | Brass | 56 Trumpet · 57 Trombone · 58 Tuba · 59 Muted Trumpet · 60 French Horn · 61 Brass Section · 62 SynthBrass 1 · 63 SynthBrass 2 |
| 64–71 | Reed | 64 Soprano Sax · 65 Alto Sax · 66 Tenor Sax · 67 Baritone Sax · 68 Oboe · 69 English Horn · 70 Bassoon · 71 Clarinet |
| 72–79 | Pipe | 72 Piccolo · 73 Flute · 74 Recorder · 75 Pan Flute · 76 Blown Bottle · 77 Shakuhachi · 78 Whistle · 79 Ocarina |
| 80–87 | Synth lead | 80 Lead 1 (square) · 81 Lead 2 (sawtooth) · 82 Lead 3 (calliope) · 83 Lead 4 (chiff) · 84 Lead 5 (charang) · 85 Lead 6 (voice) · 86 Lead 7 (fifths) · 87 Lead 8 (bass + lead) |
| 88–95 | Synth pad | 88 Pad 1 (new age) · 89 Pad 2 (warm) · 90 Pad 3 (polysynth) · 91 Pad 4 (choir) · 92 Pad 5 (bowed) · 93 Pad 6 (metallic) · 94 Pad 7 (halo) · 95 Pad 8 (sweep) |
| 96–103 | Synth effects | 96 FX 1 (rain) · 97 FX 2 (soundtrack) · 98 FX 3 (crystal) · 99 FX 4 (atmosphere) · 100 FX 5 (brightness) · 101 FX 6 (goblins) · 102 FX 7 (echoes) · 103 FX 8 (sci-fi) |
| 104–111 | Ethnic | 104 Sitar · 105 Banjo · 106 Shamisen · 107 Koto · 108 Kalimba · 109 Bagpipe · 110 Fiddle · 111 Shanai |
| 112–119 | Percussive | 112 Tinkle Bell · 113 Agogo · 114 Steel Drums · 115 Woodblock · 116 Taiko Drum · 117 Melodic Tom · 118 Synth Drum · 119 Reverse Cymbal |
| 120–127 | Sound effects | 120 Guitar Fret Noise · 121 Breath Noise · 122 Seashore · 123 Bird Tweet · 124 Telephone Ring · 125 Helicopter · 126 Applause · 127 Gunshot |

## Kits and drum names

Every chip has `kit=basic`, laid out on GM drum keys so the same drum track
plays on any chip or on the SoundFont. Names accepted on `channel=9` tracks:

| name | key | | name | key |
|---|---|---|---|---|
| `Kick` | 36 | | `KickAc` | 35 |
| `Snare` | 38 | | `Snare2` | 40 |
| `Stick` | 37 | | `Clap` | 39 |
| `HiHatC` | 42 | | `HiHatP` | 44 |
| `HiHatO` | 46 | | `Crash` | 49 |
| `Ride` | 51 | | `Cowbell` | 56 |
| `TomLo` | 43 | | `TomLo2` | 41 |
| `TomMid` | 47 | | `TomMid2` | 45 |
| `TomHi` | 50 | | `TomHi2` | 48 |

The chip kits implement exactly these (35–51 and 56). The GM kit also knows
`China Splash Tamb RideBell Crash2 Ride2 BongoHi BongoLo CongaHi CongaLo
CongaMute TimbaleHi TimbaleLo AgogoHi AgogoLo Cabasa Maracas Claves WoodHi
WoodLo TriMute TriOpen` and more (`crates/score/src/notes.rs`).

On NES and Game Boy every kit sound except the cowbell is on the noise channel,
so with `strict: 1` a hit cuts the previous one; hits on the same tick are
resolved by priority (kick/snare/toms beat cymbals, cymbals beat hats, then
the louder hit), so a hat under a kick is simply dropped. Without `strict`
every hit gets its own voice; only a closed or pedal hat chokes the open hat.
On C64 and POKEY kicks and toms are pitched sweeps and need a free voice each.

## Note effects

| effect | chips | meaning |
|---|---|---|
| `arp=0,4,7` | all chips | arpeggio for this note only |
| `arpspeed=1` | all chips | 60 Hz frames per arpeggio step for this note (the note's `arp=` or the sound's), over the sound's `arpspeed=`; a MIDI device steps at the same speed |
| `slide=+2` / `slide=-5` | all chips | portamento of that many semitones over the note |
| `duty=25` | nes, gameboy | duty for this note |
| `wave=saw` / `dist=poly4` | c64 / atari | waveform or distortion for this note |
| `vib=5/0.3` | all chips | vibrato for this note |
| `vol=0.5` | all chips | gain for this note |
| `cut=0.5` | all | stop the note after this many beats |

On a GM track the app's SoundFont plays `cut` and ignores the other
effects. A MIDI device and a MIDI file export get more: `vib=` as the mod
wheel (CC 1, from its depth), `slide=` as pitch bend (the bend range is
set first with RPN 0, the glide takes the chip's 0.12 s, and the bend
returns to the centre at the note-off) and `duty=` as CC 70.

## Track attributes

`## TRACK` lines accept `mute=1`, `solo=1`, `vol=0..150` (percent), `pan=-100..100`
(every track; a panned chip track gets chip units of its own, except with
`strict: 1`, where chip tracks stay centred on the speakers), and the sends
`reverb=0..100` and `chorus=0..100` to the song's one reverb and chorus (every
kind of sound: chip, sample and General MIDI tracks; a chip track with a send
also gets chip units of its own; with `strict: 1` the whole chip mix is sent at
the largest chip track's send; an NSF export leaves them out). `channel=9` or
the word `Percussion` marks a drum track.

## Assist vocabulary (MCP tools and the app's Assist tab)

- Drum styles: `rock`, `funk`, `breakbeat`, `halftime`, `four`, `march`, `shuffle`.
- Accompaniment: bass styles `eighths`, `walking`, `octaves`; comp styles
  `arp16`, `stabs`, `pad`.
- Progressions: chord names (`Am F C G`, `Am | F | C G` for several chords per
  bar, `F#m7`, `Bdim`, `G7`) or roman numerals in the song key (`i VI III VII`).
- Variations: `transpose:N`, `diatonic:N`, `octave:N`, `invert`, `thin`,
  `retrograde`, `accent`.
- Keys: `A minor`, `F# major`, `Dm`, `C`, `Eb dorian`, `G pentatonic minor`,
  `A blues`, `E harmonic minor`.
