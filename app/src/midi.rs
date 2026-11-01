//! External MIDI output: a thread drains the engine's ring and writes to a
//! midir port. Latency is the audio buffer plus the synth's own; no
//! compensation yet (see SCOPE.md).
//!
//! MIDI input: midir calls back on its own thread; the bytes go into an rtrb
//! ring ([`MidiInSink`]) that the UI thread drains every frame, and a wake
//! closure pushes an SDL user event so an idle main loop picks them up at
//! once. Besides the ports the user picks, the desktop build opens a virtual
//! ALSA input "Chipsmith in" that other programs and `aconnect` can route to.
//!
//! `midir` has no Android backend, so the Android build gets a stub that lists
//! no ports and refuses to open one; the UI then shows "MIDI out: ..." in the
//! status line and the rest of the app is unaffected.

use std::sync::{Arc, Mutex};

/// Up to three bytes of one MIDI message and the number that are valid
/// (SysEx is ignored).
pub type MidiInMsg = ([u8; 3], u8);

/// Name of the virtual input port (and of its ALSA client).
pub const VIRTUAL_IN: &str = "Chipsmith in";

/// Where MIDI input goes: one ring shared by every open input (each midir
/// connection calls back on its own thread, hence the mutex) and the closure
/// that wakes the UI thread after a push.
pub struct MidiInSink {
    pub tx: Mutex<rtrb::Producer<MidiInMsg>>,
    pub wake: Box<dyn Fn() + Send + Sync>,
}

impl MidiInSink {
    /// A ring of `cap` messages; returns the shared sink and the UI-side consumer.
    pub fn new(cap: usize, wake: Box<dyn Fn() + Send + Sync>) -> (Arc<MidiInSink>, rtrb::Consumer<MidiInMsg>) {
        let (tx, rx) = rtrb::RingBuffer::new(cap);
        (Arc::new(MidiInSink { tx: Mutex::new(tx), wake }), rx)
    }

    /// Queue one message (SysEx and empty messages are dropped) and wake the UI.
    pub fn push(&self, bytes: &[u8]) {
        if bytes.is_empty() || bytes[0] == 0xF0 {
            return;
        }
        let mut m = [0u8; 3];
        let n = bytes.len().min(3);
        m[..n].copy_from_slice(&bytes[..n]);
        if let Ok(mut tx) = self.tx.lock() {
            let _ = tx.push((m, n as u8));
        }
        (self.wake)();
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use anyhow::{Context, Result};
    use engine::MidiMsg;
    use super::MidiInSink;
    use midir::{Ignore, MidiInput, MidiInputConnection, MidiInputPort, MidiOutput, MidiOutputConnection};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;

    pub fn list_ports() -> Vec<String> {
        match MidiOutput::new("chipsmith-probe") {
            Ok(out) => out.ports().iter().filter_map(|p| out.port_name(p).ok()).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// A port of our own (the MIDI out connection is a readable ALSA port
    /// too, and the virtual input): never listed as an input.
    fn own_port(name: &str) -> bool {
        name.starts_with("chipsmith") || name.starts_with(super::VIRTUAL_IN)
    }

    /// Input ports by full name, our own ports left out.
    pub fn list_input_ports() -> Vec<String> {
        match MidiInput::new("chipsmith-probe") {
            Ok(inp) => inp.ports().iter().filter_map(|p| inp.port_name(p).ok()).filter(|n| !own_port(n)).collect(),
            Err(_) => Vec::new(),
        }
    }

    fn new_input(client: &str) -> Result<MidiInput> {
        let mut inp = MidiInput::new(client).context("midi input")?;
        inp.ignore(Ignore::Sysex | Ignore::Time | Ignore::ActiveSense);
        Ok(inp)
    }

    /// One or more open MIDI inputs; dropping it closes them.
    pub struct MidiIn {
        pub name: String,
        /// The virtual "Chipsmith in" port rather than a device.
        pub is_virtual: bool,
        _conns: Vec<MidiInputConnection<()>>,
    }

    impl MidiIn {
        /// Open the input whose name contains `name`, or every input when
        /// `name` is "all" (except "Midi Through", which would echo our own
        /// MIDI out back in). Messages go to `sink`.
        pub fn open(name: &str, sink: Arc<MidiInSink>) -> Result<MidiIn> {
            let probe = new_input("chipsmith-probe")?;
            let all = name == "all";
            let ports: Vec<(MidiInputPort, String)> = probe
                .ports()
                .into_iter()
                .filter_map(|p| probe.port_name(&p).ok().map(|n| (p, n)))
                .filter(|(_, n)| !own_port(n) && if all { !n.starts_with("Midi Through") } else { n.contains(name) })
                .collect();
            let ports = if all { ports } else { ports.into_iter().take(1).collect() };
            if ports.is_empty() {
                anyhow::bail!(if all { "no MIDI input ports".to_string() } else { format!("no MIDI input port matching '{name}'") });
            }
            let mut conns = Vec::new();
            let mut names = Vec::new();
            for (port, full) in ports {
                let inp = new_input("chipsmith")?;
                let sink = sink.clone();
                match inp.connect(&port, "chipsmith-in", move |_, bytes, _| sink.push(bytes), ()) {
                    Ok(c) => {
                        conns.push(c);
                        names.push(full);
                    }
                    Err(e) if !all => anyhow::bail!("connect: {e}"),
                    Err(e) => eprintln!("MIDI in: {full}: {e}"),
                }
            }
            if conns.is_empty() {
                anyhow::bail!("could not open any MIDI input");
            }
            Ok(MidiIn { name: if all { format!("all inputs ({})", names.join(", ")) } else { names.remove(0) }, is_virtual: false, _conns: conns })
        }

        /// A virtual ALSA input port "Chipsmith in" (client and port share
        /// the name, so `aplaymidi -p "Chipsmith in"` finds it). Same delivery as `open`.
        pub fn open_virtual(sink: Arc<MidiInSink>) -> Result<MidiIn> {
            use midir::os::unix::VirtualInput;
            let inp = new_input(super::VIRTUAL_IN)?;
            let conn = inp.create_virtual(super::VIRTUAL_IN, move |_, bytes, _| sink.push(bytes), ()).map_err(|e| anyhow::anyhow!("virtual port: {e}"))?;
            Ok(MidiIn { name: super::VIRTUAL_IN.to_string(), is_virtual: true, _conns: vec![conn] })
        }
    }

    pub struct MidiOut {
        pub name: String,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl MidiOut {
        /// Open the port whose name contains `name` and start the sender thread.
        pub fn open(name: &str, rx: rtrb::Consumer<MidiMsg>) -> Result<MidiOut> {
            let out = MidiOutput::new("chipsmith").context("midi output")?;
            let port = out
                .ports()
                .into_iter()
                .find(|p| out.port_name(p).map(|n| n.contains(name)).unwrap_or(false))
                .with_context(|| format!("no MIDI output port matching '{name}'"))?;
            let full = out.port_name(&port).unwrap_or_else(|_| name.to_string());
            let conn: MidiOutputConnection = out.connect(&port, "chipsmith-out").map_err(|e| anyhow::anyhow!("connect: {e}"))?;
            let stop = Arc::new(AtomicBool::new(false));
            let stop2 = stop.clone();
            let thread = std::thread::Builder::new()
                .name("midi-out".into())
                .spawn(move || {
                    let mut conn = conn;
                    let mut rx = rx;
                    while !stop2.load(Ordering::Relaxed) {
                        let mut sent = false;
                        while let Ok(m) = rx.pop() {
                            let status = m[0] & 0xF0;
                            let _ = if status == 0xC0 || status == 0xD0 { conn.send(&m[..2]) } else { conn.send(&m) };
                            sent = true;
                        }
                        if !sent {
                            std::thread::sleep(std::time::Duration::from_millis(1));
                        }
                    }
                    for ch in 0..16u8 {
                        let _ = conn.send(&[0xB0 | ch, 123, 0]);
                    }
                })
                .context("spawn midi thread")?;
            Ok(MidiOut { name: full, stop, thread: Some(thread) })
        }
    }

    impl Drop for MidiOut {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::MidiInSink;
    use anyhow::Result;
    use engine::MidiMsg;
    use std::sync::Arc;

    pub fn list_ports() -> Vec<String> {
        Vec::new()
    }

    pub fn list_input_ports() -> Vec<String> {
        Vec::new()
    }

    pub struct MidiIn {
        pub name: String,
        pub is_virtual: bool,
    }

    impl MidiIn {
        pub fn open(_name: &str, _sink: Arc<MidiInSink>) -> Result<MidiIn> {
            anyhow::bail!("MIDI in is not available on Android")
        }

        pub fn open_virtual(_sink: Arc<MidiInSink>) -> Result<MidiIn> {
            anyhow::bail!("MIDI in is not available on Android")
        }
    }

    pub struct MidiOut {
        pub name: String,
    }

    impl MidiOut {
        pub fn open(_name: &str, _rx: rtrb::Consumer<MidiMsg>) -> Result<MidiOut> {
            anyhow::bail!("MIDI out is not available on Android")
        }
    }
}

pub use imp::*;
