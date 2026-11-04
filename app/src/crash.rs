//! Crash safety: a panic hook that writes the latest song to the autosave
//! slot (the start page offers it back) before the default hook prints the
//! panic. The app keeps the serialized song in a shared slot, refreshed
//! whenever the document changes ([`App::update_recovery`]), so the hook only
//! writes a string: it never touches the `App`, which may be mid-change.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// The latest unsaved song as `.score` text (None: nothing to keep).
pub type RecoverySlot = Arc<Mutex<Option<String>>>;

/// Install the hook: on a panic in any thread, write the slot's text to
/// `path`, then run the hook that was there before (the default one prints
/// the message and backtrace).
pub fn install(slot: RecoverySlot, path: Option<PathBuf>) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(p) = &path {
            if write_recovery(&slot, p) {
                eprintln!("retromusiclab: the song was saved to {} before the crash", p.display());
            }
        }
        prev(info);
    }));
}

/// Write the slot's song to `path`. try_lock: if the panic happened while
/// the slot was being updated, the hook must not wait for itself; the
/// periodic autosave is then the fallback. True if a file was written.
pub fn write_recovery(slot: &RecoverySlot, path: &std::path::Path) -> bool {
    let text = match slot.try_lock() {
        Ok(g) => g.clone(),
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().clone(),
        Err(std::sync::TryLockError::WouldBlock) => None,
    };
    let Some(text) = text else { return false };
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(path, text).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_a_thread_writes_the_latest_song() {
        let dir = std::env::temp_dir().join(format!("retromusiclab-crash-{}", std::process::id()));
        let path = dir.join("autosave.score");
        let _ = std::fs::remove_file(&path);
        let (eng, handle) = engine::create(48000, 256, None);
        drop(eng);
        let mut app = crate::App::new(handle, "none".into());
        app.load_song(engine::presets::new_song("nes"), None, String::new());
        app.doc.edit("tempo 99", |s| s.set_tempo_at(0, 99.0));
        app.update_recovery();
        install(app.recovery.clone(), Some(path.clone()));
        let r = std::thread::spawn(|| panic!("test crash")).join();
        // back to the default hook, so later panics in this test run write nothing
        let _ = std::panic::take_hook();
        assert!(r.is_err());
        let text = std::fs::read_to_string(&path).expect("the hook wrote the song");
        let song = score::parse_score(&text).unwrap();
        assert_eq!(song.bpm_at(0).round(), 99.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_is_written_without_unsaved_work() {
        let slot: RecoverySlot = Arc::new(Mutex::new(None));
        let p = std::env::temp_dir().join(format!("retromusiclab-crash-none-{}.score", std::process::id()));
        assert!(!write_recovery(&slot, &p));
        assert!(!p.exists());
    }
}
