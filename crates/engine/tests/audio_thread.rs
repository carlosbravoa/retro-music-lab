//! The audio callback never allocates, frees or blocks. A counting global
//! allocator measures `AudioEngine::render` on this thread while a song with
//! all four chips, a sampler, chip drums, effects and (when a SoundFont is
//! installed) General MIDI plays, with reverb and chorus sends on chip,
//! sample and SoundFont tracks and a master level: live notes, controllers, more notes than one
//! chip has voices (extra units), and a `SetSong` swap halfway through. The
//! lock part is a source check: the callback's files use `try_lock` only.

use engine::{Command, Control, Playable};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct Counting;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);
static FREES: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Count only on the thread that renders, only while it renders.
    static ON: Cell<bool> = const { Cell::new(false) };
}

fn counting() -> bool {
    ON.try_with(|c| c.get()).unwrap_or(false)
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.alloc_zeroed(l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        if counting() {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
        }
        System.realloc(p, l, n)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        if counting() {
            FREES.fetch_add(1, Ordering::Relaxed);
        }
        System.dealloc(p, l)
    }
}

#[global_allocator]
static A: Counting = Counting;

const SONG: &str = r#"# SCORE v2
tempo: 150 bpm
time_signature: 4/4
master: 80
reverb_type: plate
reverb_time: 2.5
## INSTRUMENT 0 "nes" chip=nes voice=pulse duty=25 env=lead vib=5/0.2/0.1
## INSTRUMENT 1 "gb" chip=gameboy voice=wave env=pad
## INSTRUMENT 2 "sid" chip=c64 wave=saw adsr=0,8,10,8 filter=1 cutoff=0.4
## INSTRUMENT 3 "pokey" chip=atari dist=pure
## INSTRUMENT 4 "kit" chip=nes voice=noise kit=basic
## INSTRUMENT 5 "smp" sample="x.wav" loop=1
## INSTRUMENT 6 "piano" sf2=gm program=0
## INSTRUMENT 7 "sidkit" chip=c64 wave=noise kit=basic
## INSTRUMENT 8 "arp chord" chip=gameboy voice=pulse env=organ arp=0,4,7 gm=81
## INSTRUMENT 9 "noise" chip=nes voice=noise
## INSTRUMENT 10 "clap" chip=nes voice=noise gmkey=Clap
## TRACK 0 "nes" channel=0 program=80 instrument=0 reverb=40 chorus=20
001:01.00 C4 1 v100 arp=0,4,7
001:01.00 E4 1 v100 slide=+2
001:01.00 G4 1 v100
001:01.00 B4 1 v100 duty=50
001:03.00 C5 2 v100 vib=6/0.3
## TRACK 1 "gb" channel=1 program=80 instrument=1 pan=-60 reverb=50
001:01.00 C3 4 v100
## TRACK 2 "sid" channel=2 program=80 instrument=2
001:01.00 C2 2 v100
001:03.00 G2 2 v100
## TRACK 3 "pokey" channel=3 program=80 instrument=3
001:01.00 E5 1 v100
001:02.00 F5 1 v100
## TRACK 4 "drums" channel=9 program=0 instrument=4 pan=30
001:01.00 Kick 1 v110
001:02.00 Snare 1 v100
001:02.00 HiHatC 1 v80
001:03.00 Kick 1 v110
001:04.00 HiHatO 1 v80
## TRACK 5 "smp" channel=4 program=80 instrument=5
001:01.00 C4 2 v100
## TRACK 6 "piano" channel=5 program=0 instrument=6 reverb=60 chorus=30
001:01.00 C4 1 v100
001:02.00 E4 1 v100
## TRACK 7 "sidkit" channel=9 program=0 instrument=7
001:01.00 Kick 1 v110
001:01.00 Snare 1 v100
## TRACK 8 "arp" channel=6 instrument=8
001:01.00 A3 4 v100
## TRACK 9 "noise" channel=7 instrument=9
001:01.00 C2 1 v100
001:02.00 C5 1 v100
001:03.00 C7 1 v100
## TRACK 10 "clap" channel=8 instrument=10
001:02.00 C4 1 v100
001:04.00 C4 1 v100
## AUTOMATION track=0 param=volume
001:01.00 100
001:04.00 20
## AUTOMATION track=6 param=pan
001:01.00 -100
001:04.00 100
## AUTOMATION track=8 param=pan
001:01.00 50
001:03.00 -50
"#;

/// `smp` stands for the app's sample bank, which keeps every loaded sample
/// alive on the control thread for as long as the song uses it.
fn playable(text: &str, smp: &chips::sample::Sample) -> Arc<Playable> {
    let song = Arc::new(score::parse_score(text).expect("test song parses"));
    Arc::new(Playable::with_samples(song, &mut |_| Some(smp.clone())))
}

fn soundfont() -> Option<sf2::GmSynth> {
    let small = std::path::PathBuf::from("/usr/share/sounds/sf2/TimGM6mb.sf2");
    let path = if small.is_file() { Some(small) } else { sf2::find_soundfont() }?;
    let sf = sf2::load_soundfont(&path).ok()?;
    sf2::GmSynth::new(&sf, &path, 48000).ok()
}

#[test]
fn the_audio_callback_never_allocates_or_frees() {
    // the synth arrives while playing, as the app's SoundFont loader sends it
    let mut gm = soundfont().map(Box::new);
    if gm.is_none() {
        eprintln!("no SoundFont installed: the General MIDI track is not exercised");
    }
    let (mut eng, mut h) = engine::create(48000, 256, None);
    let smp = chips::sample::Sample::new((0..4800).map(|i| (i as f32 * 0.05).sin() * 0.5).collect(), 48000);
    let first = playable(SONG, &smp);
    // the swap: the same song a tone higher with an extra chord, so units are
    // re-used and others added
    let second = playable(&SONG.replace("001:01.00 C3 4 v100", "001:01.00 D3 4 v100\n001:01.00 F3 4 v100\n001:01.00 A3 4 v100\n001:01.00 C4 4 v100\n001:01.00 E4 4 v100"), &smp);
    // a MIDI device as an output as well (the ring a port's thread would
    // drain; no port is opened): every track is mirrored to it
    let (midi_tx, mut midi_rx) = rtrb::RingBuffer::new(65536);
    h.send(Command::SetMidiOut(Some(midi_tx)));
    h.send(Command::SetOutput(engine::Output::Both));
    h.send(Command::SetSong(first.clone()));
    h.send(Command::SetMetronome(true));
    h.send(Command::SetLoop(Some((0, score::PPQ as score::Tick * 4))));
    h.send(Command::Play);
    let mut buf = vec![0f32; 512];
    drop(first);
    for block in 0..200 {
        match block {
            5 => h.send(Command::SetGm(gm.take())),
            10 => {
                // a chord wider than one NES (extra units), live, plus controllers
                for k in 60..70 {
                    h.send(Command::NoteOn { track: 0, key: k, vel: 100 });
                }
                h.send(Command::Control { track: 0, ctl: Control::Bend(4000) });
                h.send(Command::Control { track: 0, ctl: Control::Mod(90) });
                h.send(Command::Control { track: 6, ctl: Control::Bend(-3000) });
                h.send(Command::Control { track: 2, ctl: Control::Volume(60) });
                h.send(Command::NoteOn { track: 4, key: 36, vel: 120 });
                h.send(Command::NoteOn { track: 5, key: 72, vel: 120 });
                h.send(Command::NoteOn { track: 6, key: 64, vel: 90 });
            }
            40 => {
                for k in 60..70 {
                    h.send(Command::NoteOff { track: 0, key: k });
                }
                h.send(Command::SetBendRange(7));
            }
            100 => h.send(Command::SetSong(second.clone())),
            120 => h.send(Command::SetOutput(engine::Output::Midi)),
            130 => h.send(Command::SetDeviceDelay(Some(0))),
            140 => h.send(Command::SetDeviceDelay(None)),
            170 => h.send(Command::SetOutput(engine::Output::Both)),
            150 => {
                h.send(Command::Seek(0));
                h.send(Command::Panic);
            }
            _ => {}
        }
        // count the callback only: `send` above is the control thread's work
        ON.with(|c| c.set(true));
        eng.render(&mut buf);
        ON.with(|c| c.set(false));
    }
    let (allocs, frees) = (ALLOCS.load(Ordering::Relaxed), FREES.load(Ordering::Relaxed));
    let mut sent = 0;
    let (mut cc7, mut cc10) = (0, 0);
    while let Ok(e) = midi_rx.pop() {
        sent += 1;
        cc7 += usize::from(e.msg[0] == 0xB0 && e.msg[1] == 7);
        cc10 += usize::from(e.msg[0] == 0xB5 && e.msg[1] == 10);
    }
    assert!(sent > 50, "the device got the song ({sent} messages)");
    assert!(cc7 > 5 && cc10 > 5, "the volume and pan lanes moved ({cc7} CC 7, {cc10} CC 10)");
    assert!(buf.iter().all(|s| s.is_finite()));
    assert!(h.status.chip_units[0].load(Ordering::Relaxed) >= 2, "the wide chord should have needed a second NES");
    // what the callback hands back is freed here, on the control thread
    h.reclaim();
    assert_eq!((allocs, frees), (0, 0), "allocations and frees on the audio thread in 200 blocks");
}

/// The callback's code takes no blocking lock: `Status` is shared through
/// `try_lock` only, and nothing on the audio side calls `.lock()`.
#[test]
fn the_audio_side_never_blocks_on_a_lock() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for file in ["engine/src/sequencer.rs", "engine/src/playable.rs", "engine/src/fx.rs", "../vendor/rustysynth/src/synthesizer.rs", "chips/src/rack.rs", "chips/src/instrument.rs", "chips/src/core.rs", "chips/src/cores/nes.rs", "chips/src/cores/gb.rs", "chips/src/cores/sid.rs", "chips/src/cores/pokey.rs", "chips/src/cores/sampler.rs", "sf2/src/lib.rs"] {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        // test modules may lock (they are not the callback)
        let code = text.split("#[cfg(test)]").next().unwrap();
        for (i, line) in code.lines().enumerate() {
            let l = line.trim_start();
            if l.starts_with("//") {
                continue;
            }
            assert!(!l.contains(".lock()") && !l.contains(".read()") && !l.contains(".write()") && !l.contains(".recv()") && !l.contains("Condvar"), "{file}:{}: a blocking call on the audio side: {l}", i + 1);
        }
    }
}
