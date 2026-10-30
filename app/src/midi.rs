//! External MIDI output: a thread drains the engine's ring and writes to a
//! midir port. Latency is the audio buffer plus the synth's own; no
//! compensation yet (see SCOPE.md).
//!
//! `midir` has no Android backend, so the Android build gets a stub that lists
//! no ports and refuses to open one; the UI then shows "MIDI out: ..." in the
//! status line and the rest of the app is unaffected.

#[cfg(not(target_os = "android"))]
mod imp {
    use anyhow::{Context, Result};
    use engine::MidiMsg;
    use midir::{MidiOutput, MidiOutputConnection};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;

    pub fn list_ports() -> Vec<String> {
        match MidiOutput::new("chipsmith-probe") {
            Ok(out) => out.ports().iter().filter_map(|p| out.port_name(p).ok()).collect(),
            Err(_) => Vec::new(),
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
    use anyhow::Result;
    use engine::MidiMsg;

    pub fn list_ports() -> Vec<String> {
        Vec::new()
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
