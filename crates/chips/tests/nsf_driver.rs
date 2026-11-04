//! Runs the NSF driver on a minimal 6502 interpreter (only the opcodes the
//! driver uses) and checks that INIT plus one PLAY per frame lands every
//! register write on the APU, in order, frame by frame, and loops.

use chips::nsf;

/// NSF memory: 2 KB RAM, the APU writes, and the image at `$8000` (flat, or
/// in 4 KB banks set by `$5FF8`–`$5FFF` when the header has bank values).
struct Machine {
    ram: [u8; 0x800],
    data: Vec<u8>,
    banks: Option<[u8; 8]>,
    writes: Vec<(u16, u8)>,
    a: u8,
    x: u8,
    y: u8,
    sp: u8,
    pc: u16,
    c: bool,
    z: bool,
    n: bool,
}

impl Machine {
    fn load(nsf: &[u8]) -> (Machine, u16, u16) {
        assert_eq!(&nsf[..5], b"NESM\x1a");
        let w = |i: usize| u16::from_le_bytes([nsf[i], nsf[i + 1]]);
        assert_eq!(w(8), 0x8000, "load address");
        let mut b = [0u8; 8];
        b.copy_from_slice(&nsf[0x70..0x78]);
        let banks = (b != [0; 8]).then_some(b);
        let m = Machine { ram: [0; 0x800], data: nsf[0x80..].to_vec(), banks, writes: Vec::new(), a: 0, x: 0, y: 0, sp: 0xfd, pc: 0, c: false, z: false, n: false };
        (m, w(10), w(12))
    }

    fn read(&self, addr: u16) -> u8 {
        match addr {
            0x0000..=0x1fff => self.ram[addr as usize & 0x7ff],
            0x8000..=0xffff => {
                let off = (addr - 0x8000) as usize;
                let i = match self.banks {
                    Some(b) => b[off / 4096] as usize * 4096 + off % 4096,
                    None => off,
                };
                self.data.get(i).copied().unwrap_or(0)
            }
            _ => 0,
        }
    }

    fn write(&mut self, addr: u16, v: u8) {
        match addr {
            0x0000..=0x1fff => self.ram[addr as usize & 0x7ff] = v,
            0x4000..=0x4017 => self.writes.push((addr, v)),
            0x5ff8..=0x5fff => {
                let b = self.banks.as_mut().expect("bank write in a file without bankswitching");
                b[(addr - 0x5ff8) as usize] = v;
            }
            _ => panic!("write to ${addr:04x}"),
        }
    }

    fn fetch(&mut self) -> u8 {
        let v = self.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }
    fn fetch16(&mut self) -> u16 {
        let lo = self.fetch() as u16;
        lo | (self.fetch() as u16) << 8
    }
    fn nz(&mut self, v: u8) {
        self.z = v == 0;
        self.n = v & 0x80 != 0;
    }
    fn push(&mut self, v: u8) {
        self.ram[0x100 + self.sp as usize] = v;
        self.sp = self.sp.wrapping_sub(1);
    }
    fn pull(&mut self) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        self.ram[0x100 + self.sp as usize]
    }
    fn branch(&mut self, take: bool) {
        let d = self.fetch() as i8;
        if take {
            self.pc = self.pc.wrapping_add(d as u16);
        }
    }
    fn compare(&mut self, r: u8, v: u8) {
        self.c = r >= v;
        self.nz(r.wrapping_sub(v));
    }

    /// Call `addr` as the NSF player does (JSR, run to the matching RTS).
    fn call(&mut self, addr: u16) {
        let sp0 = self.sp;
        // return address $0000 - 1: a sentinel RTS lands on
        self.push(0xff);
        self.push(0xff);
        self.pc = addr;
        for _ in 0..100_000 {
            let op = self.fetch();
            match op {
                0xa9 => {
                    self.a = self.fetch();
                    self.nz(self.a);
                }
                0xa5 => {
                    let z = self.fetch() as u16;
                    self.a = self.read(z);
                    self.nz(self.a);
                }
                0xa4 => {
                    let z = self.fetch() as u16;
                    self.y = self.read(z);
                    self.nz(self.y);
                }
                0xa0 => {
                    self.y = self.fetch();
                    self.nz(self.y);
                }
                0x85 => {
                    let z = self.fetch() as u16;
                    self.write(z, self.a);
                }
                0x84 => {
                    let z = self.fetch() as u16;
                    self.write(z, self.y);
                }
                0x8d => {
                    let a = self.fetch16();
                    self.write(a, self.a);
                }
                0x8c => {
                    let a = self.fetch16();
                    self.write(a, self.y);
                }
                0x9d => {
                    let a = self.fetch16().wrapping_add(self.x as u16);
                    self.write(a, self.a);
                }
                0xb1 => {
                    let z = self.fetch() as u16;
                    let p = self.read(z) as u16 | (self.read((z + 1) & 0xff) as u16) << 8;
                    self.a = self.read(p.wrapping_add(self.y as u16));
                    self.nz(self.a);
                }
                0xe6 | 0xc6 => {
                    let z = self.fetch() as u16;
                    let v = if op == 0xe6 { self.read(z).wrapping_add(1) } else { self.read(z).wrapping_sub(1) };
                    self.write(z, v);
                    self.nz(v);
                }
                0xaa => {
                    self.x = self.a;
                    self.nz(self.x);
                }
                0xc9 => {
                    let v = self.fetch();
                    self.compare(self.a, v);
                }
                0xc0 => {
                    let v = self.fetch();
                    self.compare(self.y, v);
                }
                0xe9 => {
                    let v = self.fetch();
                    let r = self.a as i16 - v as i16 - (!self.c) as i16;
                    self.c = r >= 0;
                    self.a = r as u8;
                    self.nz(self.a);
                }
                0xd0 => self.branch(!self.z),
                0xf0 => self.branch(self.z),
                0xb0 => self.branch(self.c),
                0x20 => {
                    let t = self.fetch16();
                    let ret = self.pc.wrapping_sub(1);
                    self.push((ret >> 8) as u8);
                    self.push(ret as u8);
                    self.pc = t;
                }
                0x4c => self.pc = self.fetch16(),
                0x60 => {
                    let lo = self.pull() as u16;
                    let hi = self.pull() as u16;
                    self.pc = (lo | hi << 8).wrapping_add(1);
                    if self.sp == sp0 {
                        assert_eq!(self.pc, 0, "returned to the sentinel");
                        return;
                    }
                }
                _ => panic!("opcode ${op:02x} at ${:04x} not in the test interpreter", self.pc.wrapping_sub(1)),
            }
        }
        panic!("the routine at ${addr:04x} did not return");
    }
}

/// INIT, then `n` PLAY calls; the writes of each call.
fn run(bytes: &[u8], n: usize) -> (Machine, Vec<Vec<(u8, u8)>>) {
    let (mut m, init, play) = Machine::load(bytes);
    m.a = 0;
    m.x = 0;
    m.call(init);
    assert!(m.writes.is_empty(), "INIT writes nothing to the APU");
    let mut out = Vec::new();
    for _ in 0..n {
        m.writes.clear();
        m.call(play);
        out.push(m.writes.iter().map(|&(a, v)| ((a - 0x4000) as u8, v)).collect());
    }
    (m, out)
}

fn frames(n: usize, seed: u32) -> Vec<Vec<(u8, u8)>> {
    let mut s = seed;
    let mut rnd = || {
        s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (s >> 16) as u8
    };
    (0..n)
        .map(|i| {
            if i % 7 == 3 || i % 7 == 4 {
                return Vec::new(); // runs of unchanged frames
            }
            let k = 1 + rnd() as usize % 12;
            (0..k).map(|_| (rnd() % 0x18, rnd())).collect()
        })
        .collect()
}

#[test]
fn play_writes_every_frame_in_order_and_loops() {
    let mut f = frames(40, 7);
    f.extend(std::iter::repeat_n(Vec::new(), 300)); // a long silence: two wait commands
    f.push(vec![(0x15, 0x0f)]);
    let nsf = nsf::build("t", "Retro Music Lab", &f, &[]).unwrap();
    assert!(!nsf.bankswitched);
    let (_, got) = run(&nsf.bytes, f.len() * 2 + 5);
    for (i, want) in f.iter().chain(f.iter()).enumerate() {
        assert_eq!(&got[i], want, "frame {i}");
    }
    assert_eq!(got[f.len() * 2], f[0], "the third pass starts like the first");
}

#[test]
fn a_long_stream_is_bankswitched_and_still_plays_in_order() {
    let f = frames(6000, 99);
    let nsf = nsf::build("long", "Retro Music Lab", &f, &[]).unwrap();
    assert!(nsf.bankswitched, "{} bytes of stream", nsf.stream_len);
    assert!(nsf.stream_len > 32 * 1024);
    let (_, got) = run(&nsf.bytes, f.len() + 10);
    for (i, want) in f.iter().enumerate() {
        assert_eq!(&got[i], want, "frame {i}");
    }
    assert_eq!(&got[f.len()..f.len() + 10], &f[..10], "loops back to the first bank");
}

#[test]
fn dpcm_samples_sit_at_c000_beside_the_stream() {
    let s1 = vec![0xaau8; 100];
    let s2 = vec![0x0fu8; 40];
    let lay = nsf::place_samples(&[&s1, &s2]);
    let (a2, l2) = lay.regs[1].unwrap();
    let f = vec![vec![(0x15, 0x0f)], vec![(0x12, a2), (0x13, l2), (0x15, 0x1f)]];
    let nsf = nsf::build("dmc", "Retro Music Lab", &f, &lay.blob).unwrap();
    assert!(!nsf.bankswitched);
    let (m, got) = run(&nsf.bytes, 2);
    assert_eq!(got, f);
    let at = 0xc000 + a2 as u16 * 64;
    assert_eq!(m.read(0xc000), 0xaa);
    assert_eq!(m.read(at), 0x0f);
    assert_eq!(m.read(at + l2 as u16 * 16), 0x55, "padded to 16 * n + 1 bytes");

    // bankswitched with samples: they stay mapped at $C000
    let mut long = frames(6000, 5);
    long.extend(f.iter().cloned());
    let nsf = nsf::build("dmc", "Retro Music Lab", &long, &lay.blob).unwrap();
    assert!(nsf.bankswitched);
    let (m, got) = run(&nsf.bytes, long.len());
    assert_eq!(got, long);
    assert_eq!(m.read(0xc000), 0xaa);
    assert_eq!(m.read(at), 0x0f);
}
