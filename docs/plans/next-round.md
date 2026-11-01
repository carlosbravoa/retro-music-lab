# Next round: collected items

Written 2026-11-01. Things noticed while testing that are not worth a
build on their own; pick them up with the next wave. Keep this list short
and delete items as they land.

## Engine

- **NES DPCM voice.** The core has pulse 1, pulse 2, triangle and noise
  (`crates/chips/src/cores/nes.rs`: "No DPCM yet"). Add the fifth channel as
  a `voice=dpcm` kind: 1-bit delta samples at the 16 hardware rates, plus
  7-bit direct PCM, with a kit mapping drum keys to samples. Sample sources
  are the WAV pads planned for the sampler wave (encode WAV to DPCM at
  import). The nonlinear mixer already has the `tnd` term for it.
