//! Crash safety: a panic hook that writes the latest song to its autosave
//! slot (the next start restores it) before the default hook prints the
//! panic. The app keeps the serialized song in a shared slot, refreshed
//! whenever the document changes ([`App::update_recovery`]), so the hook only
//! writes a string: it never touches the `App`, which may be mid-change.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What the panic hook writes: the open song as `.score` text and the
/// autosave slot it belongs in ([`crate::autosave`]).
#[derive(Clone, Debug)]
pub struct Recovery {
    pub slot: PathBuf,
    /// The song's file (None: untitled), recorded in the slot's sidecar.
    pub origin: Option<PathBuf>,
    pub text: String,
}

/// The latest unsaved song (None: nothing to keep).
pub type RecoverySlot = Arc<Mutex<Option<Recovery>>>;

/// Install the hook: on a panic in any thread, write the slot's song to
/// its autosave slot, then run the hook that was there before (the default
/// one prints the message and backtrace).
pub fn install(slot: RecoverySlot) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(p) = write_recovery(&slot) {
            eprintln!("retromusiclab: the song was saved to {} before the crash", p.display());
        }
        prev(info);
    }));
}

/// Write the slot's song to its autosave slot. try_lock: if the panic
/// happened while the slot was being updated, the hook must not wait for
/// itself; the debounced autosave is then the fallback. The slot written,
/// if any.
pub fn write_recovery(slot: &RecoverySlot) -> Option<PathBuf> {
    let rec = match slot.try_lock() {
        Ok(g) => g.clone(),
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().clone(),
        Err(std::sync::TryLockError::WouldBlock) => None,
    };
    let rec = rec?;
    crate::autosave::write(&rec.slot, rec.origin.as_deref(), &rec.text).ok()?;
    Some(rec.slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_a_thread_writes_the_latest_song_to_its_slot() {
        let dir = std::env::temp_dir().join(format!("retromusiclab-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (eng, handle) = engine::create(48000, 256, None);
        drop(eng);
        let mut app = crate::App::new(handle, "none".into());
        app.autosave.dir = Some(dir.join("autosave"));
        let song_path = dir.join("tune.score");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&song_path, score::write_score(&engine::presets::new_song("nes"))).unwrap();
        app.open(song_path.clone());
        app.doc.edit("tempo 99", |s| s.set_tempo_at(0, 99.0));
        app.update_recovery();
        install(app.recovery.clone());
        let r = std::thread::spawn(|| panic!("test crash")).join();
        // back to the default hook, so later panics in this test run write nothing
        let _ = std::panic::take_hook();
        assert!(r.is_err());
        let slot = crate::autosave::slot_for(&dir.join("autosave"), &song_path);
        let text = std::fs::read_to_string(&slot).expect("the hook wrote the song's slot");
        let song = score::parse_score(&text).unwrap();
        assert_eq!(song.bpm_at(0).round(), 99.0);
        // the file itself is untouched, and the slot says whose it is
        assert_ne!(score::parse_score(&std::fs::read_to_string(&song_path).unwrap()).unwrap().bpm_at(0).round(), 99.0);
        let slots = crate::autosave::list(&dir.join("autosave"));
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].origin.as_deref(), Some(song_path.canonicalize().unwrap().as_path()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_is_written_without_unsaved_work() {
        let slot: RecoverySlot = Arc::new(Mutex::new(None));
        assert!(write_recovery(&slot).is_none());
    }
}
