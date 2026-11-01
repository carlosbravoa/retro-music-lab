# Android MIDI input and output

Written 2026-11-01. Implementation brief for an agent working across two
repos: the app library in `/home/carlos/extended/devel/retro-music-maker`
(this repo, `app/` crate) and the Android host in
`/home/carlos/extended/devel/chipsmith-android`. Read
`docs/plans/usability-wave-1.md` (ground rules, commit style) and
`docs/plans/midi-in-and-pads.md` (how MIDI input is wired on the desktop),
then `app/src/midi.rs`, `app/src/platform.rs`, the `init_midi_in` /
`open_midi_in` / `open_midi_port` functions in `app/src/lib.rs`, the Input
and Output sections of `song_tab` in `app/src/ui.rs`, and in the Android repo
`README.md`, `app/jni/src/chipsmith_glue.c`, `app/jni/CMakeLists.txt`,
`app/src/main/java/com/cbravo/chipsmith/ChipsmithActivity.java`,
`app/src/main/AndroidManifest.xml` and `rust/src/lib.rs`.

## Goal

A USB MIDI keyboard plugged into the tablet (OTG) plays and records exactly
like on the desktop, and a USB MIDI interface (the user's DOREMiDi cable to a
GM sound module) works as MIDI out. Both at once through a USB hub. Hot-plug
is handled: plugging a device in after the app started makes it appear in the
port lists, and a saved port reconnects by itself when it shows up.

## Ground rules

- Desktop behaviour must not change. The desktop `imp` module in `midi.rs`
  stays as it is; only the Android `imp` module and shared glue change.
- `minSdk 24` stays. Use the Java `android.media.midi` API (API 23+), not
  the NDK AMidi API (API 29+). No new Gradle dependencies, no Kotlin.
- Keep the existing pattern for Java ↔ native: natives called from Java are
  `Java_com_cbravo_chipsmith_ChipsmithActivity_*` in `chipsmith_glue.c`;
  native code reaches Java through `SDL_AndroidGetJNIEnv()` +
  `SDL_AndroidGetActivity()` + `GetObjectClass` (see `chipsmith_platform_haptic`,
  and its comment about why `FindClass` does not work). `SDL_AndroidGetJNIEnv`
  attaches the calling thread, so it is safe from the Rust MIDI-out thread.
- Rust ↔ C stays `extern "C"` with plain pointers and ints, declared in the
  Android-only module like `platform.rs` does. Rust functions that C calls
  are `#[no_mangle] pub extern "C"` in the `chipsmith` library; they survive
  the linker because the glue references them.
- Tests, clippy `-D warnings`, `cargo build --release` for the desktop
  (nothing should change there, but prove it), and
  `cargo check -p chipsmith --lib --target aarch64-linux-android` for the
  library. Then build the APK (`./gradlew assembleRelease` in the Android
  repo; first build is slow). Commit in each repo separately, same message
  style and trailer lines as the earlier waves.
- The user's Samsung tablet (SM-X400) is attached over USB adb; `adb` is at
  `~/extended/devel/android/sdk/platform-tools/adb`. Install with
  `adb install -r` (the APK is signed with the pinned debug key, so it updates
  in place), start the activity, read logcat (tag `chipsmith`), and uninstall
  nothing. Do not change anything else on the device. There is no MIDI device
  attached to the tablet, so what you can verify there is: the app starts,
  the Input and Output lists are empty without errors, hot-plug callbacks are
  registered (log a line when the Java side starts listening), and nothing
  in logcat complains about missing JNI methods. The user will test with the
  keyboard.
- Final report as before, plus: exactly what the user should do to test on
  the tablet (plug order, where to look), and what logcat shows on your run.

## Design

### Java: `ChipsmithMidi.java` (new, package `com.cbravo.chipsmith`)

One helper object owned by `ChipsmithActivity` (create it in `onCreate`, keep
a static reference for the natives), wrapping `MidiManager`:

- `boolean available()`: `getPackageManager().hasSystemFeature(PackageManager.FEATURE_MIDI)`
  and the service exists.
- `String list(boolean inputs)`: one line per device port, `\n`-separated,
  `"<name>"` built from `MidiDeviceInfo` properties (`PROPERTY_NAME`, else
  `PROPERTY_PRODUCT`, prefixed by `PROPERTY_MANUFACTURER` when present), with
  ` [n]` appended when a device has more than one port of that direction.
  "inputs" from the app's point of view means the device's **output** ports
  (`getOutputPortCount()`, we receive from them); "outputs" means the
  device's input ports (we send to them). Skip devices with zero ports of
  the requested direction.
- `boolean openInput(String name)`: find the device whose display name
  contains `name` (first match; `"all"` opens every input device, like the
  desktop), `MidiManager.openDevice(info, listener, handler)` on a
  `Handler` of a dedicated `HandlerThread("chipsmith-midi")`, then
  `device.openOutputPort(i)` and `connect(new MidiFramer(receiver))`.
  `MidiFramer` (in `android.media.midi`) splits the raw stream into complete
  messages so `receiver.onSend(msg, offset, count, timestamp)` carries one
  message; it forwards `nativeMidiIn(msg, offset, count)`. Opening is
  asynchronous: report success through a native callback
  `nativeMidiInState(String name, boolean open)` when the port is connected
  (or failed), so the Rust side can set the status line. Keep the open
  `MidiDevice`/`MidiOutputPort` objects for `closeInput()`.
- `boolean openOutput(String name)` / `closeOutput()`: same, with
  `device.openInputPort(i)` kept as `MidiInputPort out`; `send(byte[] msg, int len)`
  calls `out.send(msg, 0, len)` and is invoked from native on the Rust
  MIDI-out thread. Guard with a lock so close and send do not race.
- `DeviceCallback` registered with `registerDeviceCallback` (use the
  `(Executor, DeviceCallback)` overload on API 33+, the handler one below):
  on added/removed, call `nativeMidiDevicesChanged()`. If the removed
  device is the open input or output, close it and report
  `nativeMidiInState(name, false)` / the output equivalent.
- Log one line with `Log.i("chipsmith", ...)` when listening starts and on
  each device event; those show under the `chipsmith` tag in logcat.

### C glue (`chipsmith_glue.c`)

- JNI natives on `ChipsmithActivity` (declare them `static native` in the
  activity and implement them here): `nativeMidiIn(byte[], int, int)` copies
  the bytes to a stack buffer (cap 3, drop SysEx by status byte 0xF0 as the
  desktop does) and calls Rust `chipsmith_midi_in_bytes(const uint8_t*, int)`;
  `nativeMidiDevicesChanged()` calls Rust `chipsmith_midi_devices_changed()`;
  `nativeMidiInState(String, boolean)` and `nativeMidiOutState(String, boolean)`
  call Rust `chipsmith_midi_in_state(const char*, int)` / `..._out_state`.
  After each of these, push an `SDL_USEREVENT` like `nativeSetInsets` does so
  an idle main loop wakes.
- Functions Rust calls, all going through the activity's `ChipsmithMidi`
  field via JNI: `int chipsmith_platform_midi_available(void)`,
  `int chipsmith_platform_midi_list(int inputs, char *buf, int cap)` (fills
  `buf` with the `\n`-separated list, returns the length or -1),
  `int chipsmith_platform_midi_open_in(const char *name)`,
  `void chipsmith_platform_midi_close_in(void)`,
  `int chipsmith_platform_midi_open_out(const char *name)`,
  `void chipsmith_platform_midi_close_out(void)`,
  `int chipsmith_platform_midi_send(const uint8_t *msg, int len)`.
  Clear pending exceptions after every JNI call, like the haptic code.

### Rust (`app/src/midi.rs`, Android module only)

- `extern "C"` declarations for the seven platform functions above.
- Globals: `static SINK: Mutex<Option<Arc<MidiInSink>>>` set by
  `MidiIn::open` and cleared on drop; `static DEVICES_CHANGED: AtomicBool`;
  `static IN_STATE / OUT_STATE: Mutex<Option<(String, bool)>>` for the
  asynchronous open results.
- `#[no_mangle] pub extern "C" fn chipsmith_midi_in_bytes(ptr, len)`: pushes
  into the sink (`MidiInSink::push`, which also calls `wake`).
  `chipsmith_midi_devices_changed()` sets the flag.
  `chipsmith_midi_in_state` / `_out_state` store the pair.
- `list_input_ports()` / `list_ports()` call the platform list function and
  split lines. `MidiIn::open(name, sink)` stores the sink and calls
  `open_in`; `is_virtual` is false; `open_virtual` keeps bailing (Android has
  no virtual ALSA port; the Song tab must not show the virtual-port lines on
  Android: check what it shows today and make the Android text
  `Plug a USB MIDI device in (OTG)` when the list is empty and MIDI is
  available, or `This device has no MIDI support` when it is not).
  `Drop for MidiIn` calls `close_in`. `MidiOut::open(name, rx)` calls
  `open_out`, then runs the same drain thread as the desktop version but
  sends through `chipsmith_platform_midi_send`; `Drop` stops the thread,
  sends all-notes-off, calls `close_out`.
- Shared (both platforms) in `midi.rs`: `pub fn take_devices_changed() -> bool`
  (Android: swaps the flag; desktop: always false) and
  `pub fn take_state_events() -> Vec<(bool /*input*/, String, bool /*open*/)>`
  (desktop: empty).

### App (`lib.rs`, `ui.rs`, shared code)

- Every frame (next to `poll_midi_in`): if `take_devices_changed()`, refresh
  `midi_in_ports` and `midi_ports`, set a status line `MIDI devices changed`,
  and **auto-reconnect**: if `settings.midi_in_port` is non-empty and no
  non-virtual input is open, `open_midi_in(&settings.midi_in_port)`; likewise
  the output with `settings.midi_port`. Also apply `take_state_events()` to the
  status line (`MIDI in: <name>` / `MIDI in closed: <name>`) and, on a false
  state for the open device, drop the corresponding `MidiIn` / `MidiOut` so
  the UI shows it closed.
- The Song tab Input/Output sections work unchanged with the lists. Remove
  any Android-specific "not available" wording (check the Sound menu's
  "MIDI out (hardware synth)" entry mentioned in the Android README, and the
  Input section). The `⟳` rescan buttons stay.
- `README.md` here: one sentence in the Android section that MIDI in and out
  work over USB OTG.

### Android repo

- Manifest: `<uses-feature android:name="android.software.midi" android:required="false" />`.
  No permission is needed for USB MIDI through `MidiManager`; do not add
  USB or Bluetooth permissions (Bluetooth MIDI is out of scope).
- `README.md`: replace the "No MIDI out" bullet with a MIDI bullet (USB OTG,
  hub for keyboard + interface, hot-plug, auto-reconnect of the saved
  ports, no Bluetooth yet). Also bring the "What differs" section up to date
  with the touch behaviours added in the last two waves of the app repo, as
  listed in their reports (the Select toggle in the roll header, long-press
  on empty roll space for Paste here, Cut/Copy in the note menu, Follow,
  octave/velocity in the status bar, Start jamming, hints, the pads panel
  with Edit, Repeat and latching Accent/Soft). Keep it to a few bullets.

## Verification

1. Desktop: `cargo test --workspace`, clippy, release build; no behaviour
   change (the desktop `imp` is untouched).
2. `cargo check -p chipsmith --lib --target aarch64-linux-android` and the
   `x86_64-linux-android` target.
3. `./gradlew assembleRelease` in the Android repo succeeds.
4. `adb install -r` on the attached tablet, `adb shell am start -n com.cbravo.chipsmith/.ChipsmithActivity`,
   then `adb logcat -d -s chipsmith SDL | tail -50`: the MIDI listener's
   start line is there, no JNI or Java exceptions. Open the Song tab by
   tapping (coordinates: the tablet is 2112x1320 landscape; take a
   screenshot with `adb exec-out screencap -p` first and look at it to find
   the Song tab) and screenshot the Input/Output sections. Quote the logcat
   lines in the report. Stop the app afterwards with
   `adb shell am force-stop com.cbravo.chipsmith`.
5. `git status` clean in both repos.
