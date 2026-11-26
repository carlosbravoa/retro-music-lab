//! `--render out.<ext>` picks the format by extension; an unknown extension
//! is an error that lists the known ones; `--stems DIR --format ext` writes
//! one file per track. Runs the binary headless (no window, no sound).

use std::path::PathBuf;
use std::process::Command;

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("retromusiclab-cli-export-{}-{name}", std::process::id()));
    std::fs::create_dir_all(d.join("cfg")).unwrap();
    d
}

fn app(d: &std::path::Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_retromusiclab"));
    c.env("SDL_AUDIODRIVER", "dummy").env("XDG_CONFIG_HOME", d.join("cfg"));
    c
}

fn have_soundfont() -> bool {
    // the same lookup the app makes (RML_SF2, assets/, the system's)
    sf2::find_soundfont().is_some()
}

#[test]
fn render_picks_the_format_by_extension() {
    if !have_soundfont() {
        return;
    }
    let d = dir("render");
    let mut exts = vec![("wav", &b"RIFF"[..]), ("flac", &b"fLaC"[..])];
    if cfg!(not(target_os = "android")) {
        exts.push(("mp3", &b"ID3"[..]));
        exts.push(("ogg", &b"OggS"[..]));
    }
    for (ext, magic) in exts {
        let out = d.join(format!("demo.{ext}"));
        let r = app(&d).args(["--demo", "nes", "--seconds", "1", "--render"]).arg(&out).output().unwrap();
        assert!(r.status.success(), "{ext}: {}", String::from_utf8_lossy(&r.stderr));
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[..magic.len()], magic, "{ext}");
        let text = String::from_utf8_lossy(&r.stdout);
        assert!(text.contains("rendered 1.0 s"), "{text}");
    }
    let out = d.join("demo24.flac");
    let r = app(&d).args(["--demo", "nes", "--seconds", "1", "--bits", "24", "--render"]).arg(&out).output().unwrap();
    assert!(r.status.success());
    assert!(String::from_utf8_lossy(&r.stdout).contains("FLAC 24-bit"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn an_unknown_extension_is_an_error_that_lists_the_known_ones() {
    let d = dir("unknown");
    let r = app(&d).args(["--demo", "nes", "--render"]).arg(d.join("x.aiff")).output().unwrap();
    assert!(!r.status.success());
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(err.contains("unknown audio format '.aiff'") && err.contains(".wav") && err.contains(".flac"), "{err}");
    assert!(!d.join("x.aiff").exists());
    let r = app(&d).args(["--demo", "nes", "--bits", "20", "--render"]).arg(d.join("x.wav")).output().unwrap();
    assert!(!r.status.success() && String::from_utf8_lossy(&r.stderr).contains("16 or 24"));
    let r = app(&d).args(["--demo", "nes", "--quality", "huge", "--render"]).arg(d.join("x.ogg")).output().unwrap();
    assert!(!r.status.success() && String::from_utf8_lossy(&r.stderr).contains("low, standard or best"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn stems_write_one_file_per_track() {
    if !have_soundfont() {
        return;
    }
    let d = dir("stems");
    let stems = d.join("stems");
    let r = app(&d).args(["--demo", "gm", "--format", "flac", "--stems"]).arg(&stems).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let tracks = 3; // the General MIDI demo: lead, bass, drums
    let mut files: Vec<String> = std::fs::read_dir(&stems).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    files.sort();
    assert_eq!(files.len(), tracks, "{files:?}");
    assert!(files[0].starts_with("01 ") && files.iter().all(|f| f.ends_with(".flac")), "{files:?}");
    let out = String::from_utf8_lossy(&r.stdout);
    assert!(out.contains(&format!("Exported {tracks} FLAC stem(s)")), "{out}");
    let _ = std::fs::remove_dir_all(&d);
}
