//! External MIDI output: a thread drains the engine's ring and writes to a
//! midir port, each message when it is due ([`engine::MidiEvent`]): with the
//! device and the speakers both playing, the engine stamps messages one audio
//! buffer late so the two line up; with the device alone they go at once.
//!
//! MIDI input: midir calls back on its own thread; the bytes go into an rtrb
//! ring ([`MidiInSink`]) that the UI thread drains every frame, and a wake
//! closure pushes an SDL user event so an idle main loop picks them up at
//! once. Besides the ports the user picks, the desktop build opens a virtual
//! ALSA input "Retro Music Lab in" that other programs and `aconnect` can route to.
//!
//! `midir` has no Android backend, so the Android build talks to the host's
//! `android.media.midi` wrapper through the C shim instead: USB MIDI devices
//! (OTG, through a hub for several) are listed and opened by name like ALSA
//! ports, and plugging one in or out raises [`take_devices_changed`] so the
//! app can refresh its lists and reopen the saved ports.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The next message of the output ring once it is due, waiting at most a
/// millisecond for it (None: nothing due yet; call again).
pub fn take_due(rx: &mut rtrb::Consumer<engine::MidiEvent>) -> Option<engine::MidiMsg> {
    let Ok(due) = rx.peek().map(|e| e.due) else {
        std::thread::sleep(Duration::from_millis(1));
        return None;
    };
    let now = Instant::now();
    if due > now {
        std::thread::sleep((due - now).min(Duration::from_millis(1)));
        if due > Instant::now() {
            return None;
        }
    }
    rx.pop().ok().map(|e| e.msg)
}

/// The bytes of a message as sent: program change and channel pressure have one data byte.
pub fn msg_bytes(m: &engine::MidiMsg) -> &[u8] {
    match m[0] & 0xF0 {
        0xC0 | 0xD0 => &m[..2],
        _ => &m[..],
    }
}

/// Up to three bytes of one MIDI message and the number that are valid
/// (SysEx is ignored).
pub type MidiInMsg = ([u8; 3], u8);

/// Name of the virtual input port (and of its ALSA client).
pub const VIRTUAL_IN: &str = "Retro Music Lab in";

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
    use engine::MidiEvent;
    use super::MidiInSink;
    use midir::{Ignore, MidiInput, MidiInputConnection, MidiInputPort, MidiOutput, MidiOutputConnection};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;

    pub fn list_ports() -> Vec<String> {
        match MidiOutput::new("retromusiclab-probe") {
            Ok(out) => out.ports().iter().filter_map(|p| out.port_name(p).ok()).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// A port of our own (the MIDI out connection is a readable ALSA port
    /// too, and the virtual input): never listed as an input.
    fn own_port(name: &str) -> bool {
        name.starts_with("retromusiclab") || name.starts_with(super::VIRTUAL_IN)
    }

    /// Input ports by full name, our own ports left out.
    pub fn list_input_ports() -> Vec<String> {
        match MidiInput::new("retromusiclab-probe") {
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
        /// The virtual "Retro Music Lab in" port rather than a device.
        pub is_virtual: bool,
        _conns: Vec<MidiInputConnection<()>>,
    }

    impl MidiIn {
        /// Open the input whose name contains `name`, or every input when
        /// `name` is "all" (except "Midi Through", which would echo our own
        /// MIDI out back in). Messages go to `sink`.
        pub fn open(name: &str, sink: Arc<MidiInSink>) -> Result<MidiIn> {
            let probe = new_input("retromusiclab-probe")?;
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
                let inp = new_input("retromusiclab")?;
                let sink = sink.clone();
                match inp.connect(&port, "retromusiclab-in", move |_, bytes, _| sink.push(bytes), ()) {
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

        /// A virtual ALSA input port "Retro Music Lab in" (client and port share
        /// the name, so `aplaymidi -p "Retro Music Lab in"` finds it). Same delivery as `open`.
        pub fn open_virtual(sink: Arc<MidiInSink>) -> Result<MidiIn> {
            use midir::os::unix::VirtualInput;
            let inp = new_input(super::VIRTUAL_IN)?;
            let conn = inp.create_virtual(super::VIRTUAL_IN, move |_, bytes, _| sink.push(bytes), ()).map_err(|e| anyhow::anyhow!("virtual port: {e}"))?;
            Ok(MidiIn { name: super::VIRTUAL_IN.to_string(), is_virtual: true, _conns: vec![conn] })
        }
    }

    /// A MIDI port other than our own came or went since the last call
    /// (set by the announce watcher, see [`watch_devices`]).
    static DEVICES_CHANGED: AtomicBool = AtomicBool::new(false);

    /// True once after a MIDI device was plugged in or out.
    pub fn take_devices_changed() -> bool {
        DEVICES_CHANGED.swap(false, Ordering::Relaxed)
    }

    /// Watch the ALSA sequencer's announce port on a thread: when a port
    /// other than ours appears or vanishes, raise [`take_devices_changed`]
    /// and call `wake`. False when the subscription cannot be made (no
    /// sequencer, not Linux): the caller polls the port list instead.
    pub fn watch_devices(wake: Arc<dyn Fn() + Send + Sync>) -> bool {
        #[cfg(target_os = "linux")]
        {
            match announce::open() {
                Ok(seq) => {
                    let spawned = std::thread::Builder::new().name("midi-hotplug".into()).spawn(move || announce::run(seq, &DEVICES_CHANGED, &*wake));
                    return spawned.is_ok();
                }
                Err(e) => eprintln!("MIDI hot-plug: no ALSA announce subscription ({e}); polling the ports instead"),
            }
        }
        let _ = wake;
        false
    }

    /// The ALSA sequencer's announce port (`System:Announce`, 0:1): one
    /// event per client or port that starts or exits.
    #[cfg(target_os = "linux")]
    mod announce {
        use alsa::seq::{Addr, ClientIter, EventType, PortCap, PortIter, PortSubscribe, PortType, Seq};
        use std::collections::HashMap;
        use std::ffi::CString;
        use std::sync::atomic::{AtomicBool, Ordering};

        /// A client of ours (the app's ports, the probes, this watcher).
        fn ours(seq: &Seq, client: i32) -> bool {
            seq.get_any_client_info(client).ok().and_then(|c| c.get_name().ok().map(super::own_port)).unwrap_or(false)
        }

        /// A client "retromusiclab-hotplug" with a hidden port subscribed to the announce port.
        pub fn open() -> alsa::Result<Seq> {
            let seq = Seq::open(None, Some(alsa::Direction::Capture), false)?;
            seq.set_client_name(&CString::new("retromusiclab-hotplug").unwrap())?;
            let port = seq.create_simple_port(&CString::new("announce").unwrap(), PortCap::WRITE | PortCap::NO_EXPORT, PortType::APPLICATION)?;
            let sub = PortSubscribe::empty()?;
            sub.set_sender(Addr::system_announce());
            sub.set_dest(Addr { client: seq.client_id()?, port });
            seq.subscribe_port(&sub)?;
            Ok(seq)
        }

        /// Block on announce events forever (the thread ends with the app).
        /// Ports are remembered as ours or not when they start, since an
        /// exiting port's client may already be gone.
        pub fn run(seq: Seq, changed: &AtomicBool, wake: &(dyn Fn() + Send + Sync)) {
            let mut known: HashMap<(i32, i32), bool> = HashMap::new();
            for c in ClientIter::new(&seq) {
                let own = c.get_name().map(super::own_port).unwrap_or(false);
                for p in PortIter::new(&seq, c.get_client()) {
                    known.insert((p.get_client(), p.get_port()), own);
                }
            }
            let mut input = seq.input();
            loop {
                let Ok(ev) = input.event_input() else {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    continue;
                };
                let foreign = match ev.get_type() {
                    EventType::PortStart => {
                        let Some(a) = ev.get_data::<Addr>() else { continue };
                        let own = ours(&seq, a.client);
                        known.insert((a.client, a.port), own);
                        !own
                    }
                    EventType::PortExit => {
                        let Some(a) = ev.get_data::<Addr>() else { continue };
                        !known.remove(&(a.client, a.port)).unwrap_or(false)
                    }
                    _ => false,
                };
                if foreign {
                    changed.store(true, Ordering::Relaxed);
                    wake();
                }
            }
        }
    }

    pub struct MidiOut {
        pub name: String,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl MidiOut {
        /// Open the port whose name contains `name` and start the sender thread.
        pub fn open(name: &str, rx: rtrb::Consumer<MidiEvent>) -> Result<MidiOut> {
            let out = MidiOutput::new("retromusiclab").context("midi output")?;
            let port = out
                .ports()
                .into_iter()
                .find(|p| out.port_name(p).map(|n| n.contains(name)).unwrap_or(false))
                .with_context(|| format!("no MIDI output port matching '{name}'"))?;
            let full = out.port_name(&port).unwrap_or_else(|_| name.to_string());
            let conn: MidiOutputConnection = out.connect(&port, "retromusiclab-out").map_err(|e| anyhow::anyhow!("connect: {e}"))?;
            let stop = Arc::new(AtomicBool::new(false));
            let stop2 = stop.clone();
            let thread = std::thread::Builder::new()
                .name("midi-out".into())
                .spawn(move || {
                    let mut conn = conn;
                    let mut rx = rx;
                    while !stop2.load(Ordering::Relaxed) {
                        if let Some(m) = super::take_due(&mut rx) {
                            let _ = conn.send(super::msg_bytes(&m));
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

/// Android: the host's Java side (RetroMusicLabMidi.java in `../chipsmith-android`)
/// wraps `android.media.midi.MidiManager`; the C shim (retromusiclab_glue.c) turns
/// the calls below into JNI and Java's callbacks into the `retromusiclab_midi_*`
/// functions here. Opening a device is asynchronous there: `open` returns as
/// soon as the device was found, and the outcome (and later an unplug) arrives
/// as a state event that [`super::take_state_events`] hands to the UI thread.
#[cfg(target_os = "android")]
mod imp {
    use super::MidiInSink;
    use anyhow::{Context, Result};
    use engine::MidiEvent;
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;

    extern "C" {
        /// Provided by the Android host's C shim (app/jni/src/retromusiclab_glue.c).
        fn retromusiclab_platform_midi_available() -> c_int;
        fn retromusiclab_platform_midi_list(inputs: c_int, buf: *mut c_char, cap: c_int) -> c_int;
        fn retromusiclab_platform_midi_open_in(name: *const c_char) -> c_int;
        fn retromusiclab_platform_midi_close_in();
        fn retromusiclab_platform_midi_open_out(name: *const c_char) -> c_int;
        fn retromusiclab_platform_midi_close_out();
        fn retromusiclab_platform_midi_send(msg: *const u8, len: c_int) -> c_int;
    }

    /// Where Java's input callbacks deliver while an input is open.
    static SINK: Mutex<Option<Arc<MidiInSink>>> = Mutex::new(None);
    /// A device was plugged in or out since the UI last looked.
    static DEVICES_CHANGED: AtomicBool = AtomicBool::new(false);
    /// Asynchronous open results and unplugs: (input, device name, open).
    static STATES: Mutex<Vec<(bool, String, bool)>> = Mutex::new(Vec::new());

    /// One complete MIDI message from an open input (Java thread).
    ///
    /// # Safety
    /// `ptr` points to `len` readable bytes (or is null).
    #[no_mangle]
    pub unsafe extern "C" fn retromusiclab_midi_in_bytes(ptr: *const u8, len: c_int) {
        if ptr.is_null() || len <= 0 {
            return;
        }
        let bytes = std::slice::from_raw_parts(ptr, len as usize);
        let sink = SINK.lock().ok().and_then(|s| s.clone());
        if let Some(s) = sink {
            s.push(bytes);
        }
    }

    /// A MIDI device was added or removed (Java thread).
    #[no_mangle]
    pub extern "C" fn retromusiclab_midi_devices_changed() {
        DEVICES_CHANGED.store(true, Ordering::Relaxed);
    }

    fn push_state(input: bool, name: *const c_char, open: c_int) {
        let name = if name.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(name) }.to_string_lossy().into_owned() };
        if let Ok(mut v) = STATES.lock() {
            v.push((input, name, open != 0));
        }
    }

    /// An input device finished opening (`open` = 1), failed or went away (0).
    ///
    /// # Safety
    /// `name` is a NUL-terminated string (or null).
    #[no_mangle]
    pub unsafe extern "C" fn retromusiclab_midi_in_state(name: *const c_char, open: c_int) {
        push_state(true, name, open);
    }

    /// Same for the output device.
    ///
    /// # Safety
    /// `name` is a NUL-terminated string (or null).
    #[no_mangle]
    pub unsafe extern "C" fn retromusiclab_midi_out_state(name: *const c_char, open: c_int) {
        push_state(false, name, open);
    }

    /// True once after a MIDI device was plugged in or out.
    pub fn take_devices_changed() -> bool {
        DEVICES_CHANGED.swap(false, Ordering::Relaxed)
    }

    /// Android tells about devices itself (Java's device callback); nothing to start.
    pub fn watch_devices(_wake: Arc<dyn Fn() + Send + Sync>) -> bool {
        true
    }

    /// Asynchronous open results and unplugs since the last call, as
    /// `(input, device name, open)`.
    pub fn take_state_events() -> Vec<(bool, String, bool)> {
        STATES.lock().map(|mut v| std::mem::take(&mut *v)).unwrap_or_default()
    }

    /// The device has the MIDI feature and service.
    pub fn available() -> bool {
        unsafe { retromusiclab_platform_midi_available() != 0 }
    }

    fn list(inputs: bool) -> Vec<String> {
        let mut buf = vec![0u8; 16 * 1024];
        let n = unsafe { retromusiclab_platform_midi_list(inputs as c_int, buf.as_mut_ptr() as *mut c_char, buf.len() as c_int) };
        if n <= 0 {
            return Vec::new();
        }
        buf.truncate((n as usize).min(buf.len()));
        String::from_utf8_lossy(&buf).lines().filter(|l| !l.is_empty()).map(str::to_string).collect()
    }

    /// Device ports we can send to, as "Manufacturer Name [n]".
    pub fn list_ports() -> Vec<String> {
        list(false)
    }

    /// Device ports we can receive from.
    pub fn list_input_ports() -> Vec<String> {
        list(true)
    }

    /// An open (or opening) input device, or every one for "all"; dropping it closes them.
    pub struct MidiIn {
        pub name: String,
        /// Always false: Android has no virtual port.
        pub is_virtual: bool,
    }

    impl MidiIn {
        /// Open the input whose name contains `name`, or every input when
        /// `name` is "all". Messages go to `sink` once Java has the port.
        pub fn open(name: &str, sink: Arc<MidiInSink>) -> Result<MidiIn> {
            let ports = list_input_ports();
            let all = name == "all";
            let full = if all {
                anyhow::ensure!(!ports.is_empty(), "no MIDI input ports");
                format!("all inputs ({})", ports.join(", "))
            } else {
                ports.into_iter().find(|p| p.contains(name)).with_context(|| format!("no MIDI input port matching '{name}'"))?
            };
            if let Ok(mut s) = SINK.lock() {
                *s = Some(sink);
            }
            let c = CString::new(if all { "all" } else { full.as_str() }).context("port name")?;
            if unsafe { retromusiclab_platform_midi_open_in(c.as_ptr()) } == 0 {
                if let Ok(mut s) = SINK.lock() {
                    *s = None;
                }
                anyhow::bail!("could not open '{full}'");
            }
            Ok(MidiIn { name: full, is_virtual: false })
        }

        /// Always fails: there is no ALSA on Android.
        pub fn open_virtual(_sink: Arc<MidiInSink>) -> Result<MidiIn> {
            anyhow::bail!("Android has no virtual MIDI port")
        }
    }

    impl Drop for MidiIn {
        fn drop(&mut self) {
            unsafe { retromusiclab_platform_midi_close_in() };
            if let Ok(mut s) = SINK.lock() {
                *s = None;
            }
        }
    }

    fn send(m: &[u8]) {
        unsafe { retromusiclab_platform_midi_send(m.as_ptr(), m.len() as c_int) };
    }

    /// An open (or opening) output device and the thread that feeds it.
    pub struct MidiOut {
        pub name: String,
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl MidiOut {
        /// Open the port whose name contains `name` and start the sender
        /// thread (messages sent before Java has the port are dropped).
        pub fn open(name: &str, rx: rtrb::Consumer<MidiEvent>) -> Result<MidiOut> {
            let full = list_ports().into_iter().find(|p| p.contains(name)).with_context(|| format!("no MIDI output port matching '{name}'"))?;
            let c = CString::new(full.as_str()).context("port name")?;
            if unsafe { retromusiclab_platform_midi_open_out(c.as_ptr()) } == 0 {
                anyhow::bail!("could not open '{full}'");
            }
            let stop = Arc::new(AtomicBool::new(false));
            let stop2 = stop.clone();
            let thread = std::thread::Builder::new()
                .name("midi-out".into())
                .spawn(move || {
                    let mut rx = rx;
                    while !stop2.load(Ordering::Relaxed) {
                        if let Some(m) = super::take_due(&mut rx) {
                            send(super::msg_bytes(&m));
                        }
                    }
                    for ch in 0..16u8 {
                        send(&[0xB0 | ch, 123, 0]);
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
            unsafe { retromusiclab_platform_midi_close_out() };
        }
    }
}

/// Desktop: midir lists ports on demand (the ⟳ buttons) and opens
/// synchronously, so there are no state events; plugging and unplugging
/// arrive through the ALSA announce watcher ([`watch_devices`]).
#[cfg(not(target_os = "android"))]
mod events {
    /// Asynchronous open results and unplugs since the last call, as
    /// `(input, device name, open)` (Android only).
    pub fn take_state_events() -> Vec<(bool, String, bool)> {
        Vec::new()
    }

    /// The platform can do MIDI at all.
    pub fn available() -> bool {
        true
    }
}

#[cfg(not(target_os = "android"))]
pub use events::*;
pub use imp::*;
