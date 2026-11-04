//! NSF files from an APU register stream: a tiny 6502 driver plays back,
//! once per 60 Hz frame, the register writes the NES core would make (see
//! [`crate::cores::nes::ApuShadow`] and `engine::nsf`, which records them).
//!
//! Stream format, one command per frame:
//! - `$01`–`$3F`: that many writes follow, each an APU register offset
//!   (`$00`–`$17`, i.e. `$4000 + offset`) and a value, in order.
//! - `$40`–`$FF`: nothing changes for `command − $3F` frames (1–192).
//! - `$00`: the end; play continues from the first frame (the song loops).
//!
//! Layout: the driver sits at `$8000` with the stream after it. DPCM
//! samples go at `$C000` (the DMC can only read `$C000`–`$FFFF`). When the
//! stream does not fit, the file is bankswitched: the driver stays in bank
//! 0, the samples in banks mapped at `$C000`, and the stream pages through
//! 4 KB banks at `$9000` (`$5FF9`).

/// Where DPCM samples live: the DMC reads from `$C000 + 64 * $4012`.
pub const DPCM_BASE: u16 = 0xc000;
/// The last byte samples may use (the CPU vectors start at `$FFFA`).
pub const DPCM_END: u16 = 0xfffa;
/// Longest DPCM sample the DMC plays in one go: `$4013 = 255` → 4081 bytes.
pub const DPCM_MAX: usize = 255 * 16 + 1;
/// NTSC frame period in microseconds, as NSF players expect it.
pub const NTSC_SPEED: u16 = 16639;

const LOAD: u16 = 0x8000;
const WINDOW: u16 = 0x9000;
const BANK: usize = 4096;

/// Zero-page variables of the driver.
const PTR: u8 = 0x00;
const BANKV: u8 = 0x02;
const WAIT: u8 = 0x03;
const CNT: u8 = 0x04;

/// A finished NSF image.
#[derive(Debug, Clone)]
pub struct Nsf {
    pub bytes: Vec<u8>,
    pub bankswitched: bool,
    /// Bytes of register stream (for the status line).
    pub stream_len: usize,
}

/// Where each DPCM sample landed: the `$4012` and `$4013` values, or None
/// when it did not fit in `$C000`–`$FFF9`.
#[derive(Debug, Clone, Default)]
pub struct DpcmLayout {
    /// The bytes to load at `$C000`.
    pub blob: Vec<u8>,
    pub regs: Vec<Option<(u8, u8)>>,
    /// Samples longer than the DMC plays (cut to [`DPCM_MAX`] bytes).
    pub truncated: usize,
}

/// Lay DPCM samples out from `$C000`, 64-byte aligned, each padded to the
/// `16 * n + 1` bytes the DMC plays (with `$55`, which only wobbles the level
/// by one step). Samples that do not fit get None.
pub fn place_samples(samples: &[&[u8]]) -> DpcmLayout {
    let mut out = DpcmLayout::default();
    for s in samples {
        let mut s = s.to_vec();
        if s.len() > DPCM_MAX {
            s.truncate(DPCM_MAX);
            out.truncated += 1;
        }
        let units = s.len().saturating_sub(1).div_ceil(16);
        s.resize(units * 16 + 1, 0x55);
        let at = out.blob.len().next_multiple_of(64);
        if DPCM_BASE as usize + at + s.len() > DPCM_END as usize {
            out.regs.push(None);
            continue;
        }
        out.blob.resize(at, 0x55);
        out.blob.extend_from_slice(&s);
        out.regs.push(Some(((at / 64) as u8, units as u8)));
    }
    out
}

/// Encode the frames (each a list of `(register offset, value)` writes) into
/// the stream format above. A frame holds at most 63 writes; more are cut.
pub fn encode_stream(frames: &[Vec<(u8, u8)>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut empty = 0usize;
    let flush = |out: &mut Vec<u8>, empty: &mut usize| {
        if *empty > 0 {
            out.push(0x3f + *empty as u8);
            *empty = 0;
        }
    };
    for f in frames {
        if f.is_empty() {
            empty += 1;
            if empty == 192 {
                flush(&mut out, &mut empty);
            }
            continue;
        }
        flush(&mut out, &mut empty);
        let n = f.len().min(63);
        out.push(n as u8);
        for &(r, v) in &f[..n] {
            out.push(r);
            out.push(v);
        }
    }
    if out.is_empty() && empty == 0 {
        empty = 1;
    }
    flush(&mut out, &mut empty);
    out.push(0);
    out
}

/// A few-instruction 6502 assembler with labels, enough for the driver.
struct Asm {
    org: u16,
    code: Vec<u8>,
    labels: Vec<(&'static str, u16)>,
    /// (code offset, label, relative branch?)
    fixups: Vec<(usize, &'static str, bool)>,
}

impl Asm {
    fn new(org: u16) -> Asm {
        Asm { org, code: Vec::new(), labels: Vec::new(), fixups: Vec::new() }
    }
    fn pc(&self) -> u16 {
        self.org + self.code.len() as u16
    }
    fn label(&mut self, l: &'static str) {
        let pc = self.pc();
        self.labels.push((l, pc));
    }
    fn op(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }
    fn abs(&mut self, opcode: u8, a: u16) {
        self.op(&[opcode, a as u8, (a >> 8) as u8]);
    }
    fn to(&mut self, opcode: u8, l: &'static str) {
        self.code.push(opcode);
        self.fixups.push((self.code.len(), l, false));
        self.code.extend_from_slice(&[0, 0]);
    }
    fn branch(&mut self, opcode: u8, l: &'static str) {
        self.code.push(opcode);
        self.fixups.push((self.code.len(), l, true));
        self.code.push(0);
    }
    fn finish(mut self) -> (Vec<u8>, Vec<(&'static str, u16)>) {
        for (at, l, rel) in std::mem::take(&mut self.fixups) {
            let target = self.labels.iter().find(|(n, _)| *n == l).map(|(_, a)| *a).expect("label");
            if rel {
                let from = self.org as i32 + at as i32 + 1;
                let d = target as i32 - from;
                assert!((-128..=127).contains(&d), "branch to {l} out of range");
                self.code[at] = d as i8 as u8;
            } else {
                self.code[at] = target as u8;
                self.code[at + 1] = (target >> 8) as u8;
            }
        }
        (self.code, self.labels)
    }
}

/// The driver: INIT points at the stream, PLAY runs one frame. With
/// `bank = Some(first stream bank)` the stream pages through `$9000`.
/// Returns (code, init address, play address).
fn driver(stream: u16, bank: Option<u8>) -> (Vec<u8>, u16, u16) {
    let mut a = Asm::new(LOAD);
    // INIT: ptr = stream, wait = 0 (the header has mapped the first bank)
    a.label("init");
    a.op(&[0xa9, stream as u8, 0x85, PTR, 0xa9, (stream >> 8) as u8, 0x85, PTR + 1]);
    if let Some(b) = bank {
        a.op(&[0xa9, b, 0x85, BANKV]);
    }
    a.op(&[0xa9, 0x00, 0x85, WAIT, 0x60]);
    // PLAY
    a.label("play");
    a.op(&[0xa5, WAIT]); // lda wait
    a.branch(0xf0, "read"); // beq read
    a.op(&[0xc6, WAIT, 0x60]); // dec wait; rts
    a.label("read");
    a.to(0x20, "get"); // jsr get
    a.op(&[0xc9, 0x40]); // cmp #$40
    a.branch(0xb0, "wait"); // bcs wait
    a.op(&[0xc9, 0x00]); // cmp #0
    a.branch(0xf0, "loop"); // beq loop
    a.op(&[0x85, CNT]); // sta cnt
    a.label("write");
    a.to(0x20, "get"); // jsr get
    a.op(&[0xaa]); // tax
    a.to(0x20, "get"); // jsr get
    a.abs(0x9d, 0x4000); // sta $4000,x
    a.op(&[0xc6, CNT]); // dec cnt
    a.branch(0xd0, "write"); // bne write
    a.op(&[0x60]); // rts
    a.label("wait");
    a.op(&[0xe9, 0x40, 0x85, WAIT, 0x60]); // sbc #$40 (carry set); sta wait; rts
    a.label("loop");
    a.op(&[0xa9, stream as u8, 0x85, PTR, 0xa9, (stream >> 8) as u8, 0x85, PTR + 1]);
    if let Some(b) = bank {
        a.op(&[0xa9, b, 0x85, BANKV]);
        a.abs(0x8d, 0x5ff9); // sta $5ff9
    }
    a.to(0x4c, "read"); // jmp read
    // get: A = *ptr++ (Y is scratch); in bank mode the window wraps to the next bank
    a.label("get");
    a.op(&[0xa0, 0x00, 0xb1, PTR, 0xe6, PTR]); // ldy #0; lda (ptr),y; inc ptr
    a.branch(0xd0, "got"); // bne got
    a.op(&[0xe6, PTR + 1]); // inc ptr+1
    if bank.is_some() {
        a.op(&[0xa4, PTR + 1, 0xc0, ((WINDOW >> 8) + 0x10) as u8]); // ldy ptr+1; cpy #>($9000+$1000)
        a.branch(0xd0, "got");
        a.op(&[0xa0, (WINDOW >> 8) as u8, 0x84, PTR + 1, 0xe6, BANKV, 0xa4, BANKV]); // ldy #$90; sty ptr+1; inc bank; ldy bank
        a.abs(0x8c, 0x5ff9); // sty $5ff9
    }
    a.label("got");
    a.op(&[0x60]);
    let (code, labels) = a.finish();
    let at = |n: &str| labels.iter().find(|(l, _)| *l == n).map(|(_, a)| *a).unwrap_or(LOAD);
    (code, at("init"), at("play"))
}

fn header(title: &str, artist: &str, init: u16, play: u16, banks: [u8; 8]) -> Vec<u8> {
    let mut h = vec![0u8; 0x80];
    h[..5].copy_from_slice(b"NESM\x1a");
    h[5] = 1; // version
    h[6] = 1; // songs
    h[7] = 1; // first song
    h[8..10].copy_from_slice(&LOAD.to_le_bytes());
    h[10..12].copy_from_slice(&init.to_le_bytes());
    h[12..14].copy_from_slice(&play.to_le_bytes());
    let text = |h: &mut [u8], at: usize, s: &str| {
        let b: Vec<u8> = s.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c as u8 } else { b'?' }).take(31).collect();
        h[at..at + b.len()].copy_from_slice(&b);
    };
    text(&mut h, 0x0e, title);
    text(&mut h, 0x2e, artist);
    h[0x6e..0x70].copy_from_slice(&NTSC_SPEED.to_le_bytes());
    h[0x70..0x78].copy_from_slice(&banks);
    h[0x78..0x7a].copy_from_slice(&19997u16.to_le_bytes()); // PAL speed (unused: NTSC only)
    h[0x7a] = 0; // NTSC
    h[0x7b] = 0; // no expansion chips
    h
}

/// Build the NSF: `frames` of register writes (see [`encode_stream`]) and
/// the DPCM blob for `$C000` ([`place_samples`]). Err when the song is too
/// long even bankswitched (about 1 MB of stream).
pub fn build(title: &str, artist: &str, frames: &[Vec<(u8, u8)>], dpcm: &[u8]) -> Result<Nsf, String> {
    let stream = encode_stream(frames);
    // the driver is the same size whatever the stream address
    let (probe, _, _) = driver(LOAD, None);
    let start = LOAD + probe.len() as u16;
    let limit = if dpcm.is_empty() { DPCM_END } else { DPCM_BASE } as usize;
    if start as usize + stream.len() <= limit {
        let (code, init, play) = driver(start, None);
        let mut data = code;
        data.extend_from_slice(&stream);
        if !dpcm.is_empty() {
            data.resize((DPCM_BASE - LOAD) as usize, 0);
            data.extend_from_slice(dpcm);
        }
        let mut bytes = header(title, artist, init, play, [0; 8]);
        bytes.extend_from_slice(&data);
        return Ok(Nsf { bytes, bankswitched: false, stream_len: stream.len() });
    }
    let sample_banks = dpcm.len().div_ceil(BANK);
    let first = 1 + sample_banks;
    let stream_banks = stream.len().div_ceil(BANK);
    if first + stream_banks > 256 {
        return Err(format!("the song is too long for an NSF ({} KB of register writes)", stream.len() / 1024));
    }
    let (code, init, play) = driver(WINDOW, Some(first as u8));
    let mut banks = [0u8; 8];
    banks[1] = first as u8;
    for i in 0..sample_banks {
        banks[4 + i] = 1 + i as u8;
    }
    let mut data = code;
    data.resize(BANK, 0);
    data.extend_from_slice(dpcm);
    data.resize(first * BANK, 0);
    data.extend_from_slice(&stream);
    data.resize((first + stream_banks) * BANK, 0);
    let mut bytes = header(title, artist, init, play, banks);
    bytes.extend_from_slice(&data);
    Ok(Nsf { bytes, bankswitched: true, stream_len: stream.len() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_runs_empty_frames_and_ends_with_the_loop_command() {
        let frames = vec![vec![(0x15, 0x0f)], vec![], vec![], vec![(0x00, 0xbf), (0x02, 0xfd)]];
        assert_eq!(encode_stream(&frames), vec![1, 0x15, 0x0f, 0x41, 2, 0x00, 0xbf, 0x02, 0xfd, 0]);
        let long = vec![vec![]; 200];
        assert_eq!(encode_stream(&long), vec![0xff, 0x3f + 8, 0]);
    }

    #[test]
    fn samples_are_aligned_padded_and_dropped_when_full() {
        let a = vec![1u8; 20];
        let big = vec![2u8; 5000];
        let l = place_samples(&[&a, &big, &big, &big, &big, &a]);
        assert_eq!(l.regs[0], Some((0, 2)), "20 bytes play as 2 * 16 + 1 = 33");
        assert_eq!(l.regs[1], Some((1, 255)), "64-byte aligned, cut to 4081 bytes");
        assert_eq!(l.truncated, 4);
        assert!(l.regs[4].is_none(), "the fourth 4 KB sample does not fit");
        assert!(l.regs[5].is_some(), "a small one after it still does");
        assert!(DPCM_BASE as usize + l.blob.len() <= DPCM_END as usize);
    }

    #[test]
    fn header_fields() {
        let nsf = build("My Song", "Retro Music Lab", &[vec![(0x15, 0x0f)]], &[]).unwrap();
        let b = &nsf.bytes;
        assert_eq!(&b[..5], b"NESM\x1a");
        assert_eq!(u16::from_le_bytes([b[8], b[9]]), 0x8000);
        assert_eq!(&b[0x0e..0x15], b"My Song");
        assert_eq!(&b[0x2e..0x3d], b"Retro Music Lab");
        assert_eq!(u16::from_le_bytes([b[0x6e], b[0x6f]]), NTSC_SPEED);
        assert!(!nsf.bankswitched);
        assert_eq!(&b[0x70..0x78], &[0; 8]);
    }
}
