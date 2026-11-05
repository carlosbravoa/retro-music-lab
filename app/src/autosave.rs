//! Continuous autosave to side files, and the restore that brings the work
//! back. One slot per song in `<config>/retromusiclab/autosave/`: a song with
//! a path gets `<stem>-<hash of the canonical path>.score` plus a sidecar
//! `<slot>.origin` holding that path; an untitled song gets
//! `untitled-<unix seconds>.score` (at most [`MAX_UNTITLED`] are kept). The
//! loaded file is never written here, only Save / Save as write it.
//!
//! The slot is written about [`DEBOUNCE`] after the last edit, at least every
//! [`FALLBACK`] while edits keep coming, before the document is replaced, on
//! quit, on Android background and by the panic hook ([`crate::crash`]). It is
//! deleted by Save, Save as, the agent's `file_save` and Revert to saved, and
//! whenever it is found byte-identical to (or the same song as) its file.

use crate::App;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Quiet time after the last edit before the slot is written.
pub const DEBOUNCE: Duration = Duration::from_secs(3);
/// While edits keep coming, the slot is written at least this often.
pub const FALLBACK: Duration = Duration::from_secs(120);
/// Untitled slots kept; the oldest go first.
pub const MAX_UNTITLED: usize = 5;
/// Leftover slots offered on the start page and in File > Open recent.
pub const MAX_LISTED: usize = 5;

/// An autosave slot on disk.
#[derive(Clone, Debug)]
pub struct Slot {
    /// The slot file (`.score` text).
    pub path: PathBuf,
    /// The song file it belongs to (None: an untitled song).
    pub origin: Option<PathBuf>,
    /// When it was last written.
    pub modified: SystemTime,
}

impl Slot {
    /// "neon-hearts.score" or "untitled song".
    pub fn name(&self) -> String {
        match &self.origin {
            Some(o) => o.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| o.display().to_string()),
            None => "untitled song".into(),
        }
    }

    /// Start page and Open recent entry: "Unsaved: neon-hearts.score, yesterday 14:32".
    pub fn label(&self) -> String {
        format!("Unsaved: {}, {}", self.name(), when_label(self.modified, SystemTime::now(), true))
    }
}

/// Autosave bookkeeping of the open document (a field of [`App`]).
#[derive(Default)]
pub struct AutosaveState {
    /// The slot folder; None turns autosave off (tests that do not set it,
    /// so they never write anywhere).
    pub dir: Option<PathBuf>,
    /// The document path the slot was chosen for, and the slot file.
    slot: Option<(Option<PathBuf>, PathBuf)>,
    /// Document revision the slot holds.
    written: Option<u64>,
    /// Last revision seen by the poll and when it was first seen (debounce).
    seen: Option<(u64, Instant)>,
    /// Since when the document has had unwritten changes (the fallback).
    due_since: Option<Instant>,
    /// Leftover slots for the start page, read once until something changes.
    leftovers: Option<Vec<Slot>>,
}

/// `<config>/retromusiclab/autosave`.
pub fn default_dir() -> Option<PathBuf> {
    crate::library::base().map(|b| b.join("autosave"))
}

/// 32-bit FNV-1a, stable across runs and Rust versions (std's hasher is not promised to be).
fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5u32, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193))
}

/// The path a slot is named after and records: canonical when the file exists.
fn canonical(origin: &Path) -> PathBuf {
    origin.canonicalize().unwrap_or_else(|_| origin.to_path_buf())
}

/// The slot of the song file `origin`: `<stem>-<8 hex digits>.score`.
pub fn slot_for(dir: &Path, origin: &Path) -> PathBuf {
    let canon = canonical(origin);
    let stem: String = origin.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "song".into());
    let stem: String = stem.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).take(48).collect();
    dir.join(format!("{stem}-{:08x}.score", fnv1a(canon.to_string_lossy().as_bytes())))
}

/// A fresh untitled slot, named from the current time (a later second when taken).
pub fn new_untitled(dir: &Path) -> PathBuf {
    let mut secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    loop {
        let p = dir.join(format!("untitled-{secs}.score"));
        if !p.exists() {
            return p;
        }
        secs += 1;
    }
}

fn sidecar(slot: &Path) -> PathBuf {
    let mut s = slot.as_os_str().to_owned();
    s.push(".origin");
    PathBuf::from(s)
}

/// Write the slot (through a temporary file and a rename, so a crash
/// mid-write leaves the previous version) and its `.origin` sidecar. A new
/// untitled slot prunes the untitled ones beyond [`MAX_UNTITLED`].
pub fn write(slot: &Path, origin: Option<&Path>, text: &str) -> std::io::Result<()> {
    let dir = slot.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let fresh = !slot.exists();
    if let Some(o) = origin {
        std::fs::write(sidecar(slot), canonical(o).to_string_lossy().as_bytes())?;
    }
    let mut tmp = slot.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, slot)?;
    if fresh && origin.is_none() {
        prune_untitled(dir, slot);
    }
    Ok(())
}

/// Delete a slot and its sidecar.
pub fn remove(slot: &Path) {
    let _ = std::fs::remove_file(slot);
    let _ = std::fs::remove_file(sidecar(slot));
}

fn prune_untitled(dir: &Path, keep: &Path) {
    let mut untitled: Vec<Slot> = scan(dir).into_iter().filter(|s| s.origin.is_none() && s.path != keep).collect();
    // newest first; `keep` is the newest and counts as one
    untitled.sort_by_key(|s| std::cmp::Reverse(s.modified));
    for s in untitled.iter().skip(MAX_UNTITLED - 1) {
        remove(&s.path);
    }
}

/// Every slot in `dir`, unsorted, nothing deleted.
fn scan(dir: &Path) -> Vec<Slot> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "score") && p.is_file())
        .map(|p| {
            let origin = std::fs::read_to_string(sidecar(&p)).ok().map(|s| PathBuf::from(s.trim_end_matches(['\n', '\r'])));
            let modified = std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            Slot { path: p, origin, modified }
        })
        .collect()
}

/// The slot holds nothing the file `origin` lacks: the same bytes, or the
/// same song once both are written by this version (a hand-formatted
/// `.score`, or a `.mid`, opened, edited and undone back).
pub fn same_as_file(slot_text: &str, origin: &Path) -> bool {
    let Ok(bytes) = std::fs::read(origin) else { return false };
    if bytes == slot_text.as_bytes() {
        return true;
    }
    match score::load_path(origin) {
        Ok(song) => score::write_score(&song) == slot_text,
        Err(_) => false,
    }
}

/// The slots worth bringing back, newest first: untitled ones, those whose
/// file is gone, and those that differ from their file. Slots identical to
/// their file are deleted on the way.
pub fn list(dir: &Path) -> Vec<Slot> {
    let mut out: Vec<Slot> = scan(dir)
        .into_iter()
        .filter(|s| {
            let Some(o) = &s.origin else { return true };
            if !o.is_file() {
                return true;
            }
            let same = std::fs::read_to_string(&s.path).map(|t| same_as_file(&t, o)).unwrap_or(false);
            if same {
                remove(&s.path);
            }
            !same
        })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.modified));
    out
}

/// Move the single `autosave.score` of earlier versions (at the root of the
/// config folder) into the slot folder as an untitled slot, keeping its time.
pub fn migrate_old(base: &Path, dir: &Path) {
    let old = base.join("autosave.score");
    if !old.is_file() {
        return;
    }
    let secs = std::fs::metadata(&old).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let mut to = dir.join(format!("untitled-{secs}.score"));
    let mut n = secs;
    while to.exists() {
        n += 1;
        to = dir.join(format!("untitled-{n}.score"));
    }
    if std::fs::rename(&old, &to).is_err() && std::fs::copy(&old, &to).is_ok() {
        let _ = std::fs::remove_file(&old);
    }
}

/// Local calendar fields of a time: (year, day of year, hour, minute, month 0-11, day of month).
#[cfg(unix)]
fn local(t: SystemTime) -> (i32, i32, i32, i32, i32, i32) {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as libc::time_t).unwrap_or(0);
    // SAFETY: localtime_r writes only into the tm we pass.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    (tm.tm_year + 1900, tm.tm_yday, tm.tm_hour, tm.tm_min, tm.tm_mon, tm.tm_mday)
}

#[cfg(not(unix))]
fn local(t: SystemTime) -> (i32, i32, i32, i32, i32, i32) {
    // UTC: good enough where there is no localtime_r
    let s = t.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (s / 86400) as i32;
    (1970 + days / 365, days % 365, ((s / 3600) % 24) as i32, ((s / 60) % 60) as i32, 0, 1)
}

/// "14:32" (today; "today 14:32" with `today_word`), "yesterday 14:32",
/// "Nov 2 14:32", or "Nov 2 2025 14:32" in another year.
pub fn when_label(t: SystemTime, now: SystemTime, today_word: bool) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (y, yd, h, m, mon, md) = local(t);
    let (ny, nyd, ..) = local(now);
    let (y1, yd1, ..) = local(t + Duration::from_secs(86400));
    let hm = format!("{h:02}:{m:02}");
    if (y, yd) == (ny, nyd) {
        if today_word { format!("today {hm}") } else { hm }
    } else if (y1, yd1) == (ny, nyd) {
        format!("yesterday {hm}")
    } else if y == ny {
        format!("{} {md} {hm}", MONTHS[mon.clamp(0, 11) as usize])
    } else {
        format!("{} {md} {y} {hm}", MONTHS[mon.clamp(0, 11) as usize])
    }
}

impl App {
    /// The open document's slot, chosen on first need (an untitled song's
    /// name is taken then and kept for the document's life). None when
    /// autosave is off.
    fn autosave_slot(&mut self) -> Option<PathBuf> {
        let dir = self.autosave.dir.clone()?;
        let path = self.doc.path.clone();
        match &self.autosave.slot {
            Some((p, s)) if *p == path => Some(s.clone()),
            _ => {
                let s = match &path {
                    Some(p) => slot_for(&dir, p),
                    None => new_untitled(&dir),
                };
                self.autosave.slot = Some((path, s.clone()));
                Some(s)
            }
        }
    }

    /// There is unsaved work the slot does not hold yet.
    fn autosave_wanted(&self) -> bool {
        self.autosave.dir.is_some() && self.doc.dirty && !self.doc.song().tracks.is_empty() && self.autosave.written != Some(self.doc.revision)
    }

    /// Frame poll: write the slot [`DEBOUNCE`] after the last edit, or
    /// [`FALLBACK`] after the first unwritten one while edits keep coming.
    pub fn poll_autosave(&mut self) {
        self.poll_autosave_at(Instant::now());
    }

    /// [`App::poll_autosave`] with the clock passed in (tests).
    pub fn poll_autosave_at(&mut self, now: Instant) {
        let rev = self.doc.revision;
        if self.autosave.seen.map(|(r, _)| r) != Some(rev) {
            self.autosave.seen = Some((rev, now));
        }
        if !self.autosave_wanted() {
            self.autosave.due_since = None;
            return;
        }
        let due_since = *self.autosave.due_since.get_or_insert(now);
        let quiet = self.autosave.seen.map(|(_, t)| now.saturating_duration_since(t)).unwrap_or_default();
        if quiet >= DEBOUNCE || now.saturating_duration_since(due_since) >= FALLBACK {
            self.autosave_now();
        }
    }

    /// Write the slot right away if there is unsaved work it lacks: on
    /// quit, on Android background, before the document is replaced.
    pub fn autosave_now(&mut self) {
        if !self.autosave_wanted() {
            return;
        }
        let Some(slot) = self.autosave_slot() else { return };
        let origin = self.doc.path.clone();
        match write(&slot, origin.as_deref(), &self.doc.text()) {
            Ok(()) => {
                self.autosave.written = Some(self.doc.revision);
                self.autosave.due_since = None;
                self.autosave.leftovers = None;
            }
            Err(e) => eprintln!("autosave: writing {} failed: {e}", slot.display()),
        }
    }

    /// The document was saved (or reverted): its slot goes, and so does
    /// the slot of the path it had before (Save as, `.mid` saved as `.score`).
    pub fn drop_autosave(&mut self) {
        if let Some((_, s)) = self.autosave.slot.take() {
            remove(&s);
        }
        if let (Some(dir), Some(p)) = (&self.autosave.dir, &self.doc.path) {
            remove(&slot_for(dir, p));
        }
        self.autosave.written = None;
        self.autosave.due_since = None;
        self.autosave.leftovers = None;
    }

    /// A new document took the place of the old one: forget its slot.
    pub(crate) fn autosave_reset(&mut self) {
        self.autosave.slot = None;
        self.autosave.written = None;
        self.autosave.seen = None;
        self.autosave.due_since = None;
        self.autosave.leftovers = None;
    }

    /// For the panic hook: the slot and origin of the open document.
    pub(crate) fn recovery_target(&mut self) -> Option<(PathBuf, Option<PathBuf>)> {
        let slot = self.autosave_slot()?;
        Some((slot, self.doc.path.clone()))
    }

    /// Load slot `slot` as the document: its song with `path = origin`,
    /// dirty, the status line saying so. False if it cannot be read.
    pub fn restore_slot(&mut self, slot: &Slot) -> bool {
        let song = match std::fs::read_to_string(&slot.path).map_err(|e| e.to_string()).and_then(|t| score::parse_score(&t).map_err(|e| e.to_string())) {
            Ok(s) => s,
            Err(e) => {
                self.set_status(format!("Autosave {} unreadable: {e}", slot.path.display()));
                return false;
            }
        };
        let name = match &slot.origin {
            Some(_) => slot.name(),
            None => "untitled song".into(),
        };
        // short enough for the tablet's status bar; the Revert item's hover text explains the rest
        let msg = format!("Restored unsaved {name} from {}", when_label(slot.modified, SystemTime::now(), false));
        self.load_song(song, slot.origin.clone(), msg);
        self.doc.dirty = true;
        self.autosave.slot = Some((slot.origin.clone(), slot.path.clone()));
        self.autosave.written = Some(self.doc.revision);
        true
    }

    /// The slot of `path` when it holds changes the file lacks (an
    /// identical one is deleted).
    pub fn pending_slot_for(&mut self, path: &Path) -> Option<Slot> {
        let dir = self.autosave.dir.clone()?;
        let p = slot_for(&dir, path);
        let text = std::fs::read_to_string(&p).ok()?;
        if same_as_file(&text, path) {
            remove(&p);
            self.autosave.leftovers = None;
            return None;
        }
        let modified = std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now());
        Some(Slot { path: p, origin: Some(path.to_path_buf()), modified })
    }

    /// Start-up: open the newest slot with work in it. True if one was restored.
    pub fn restore_newest(&mut self) -> bool {
        let Some(dir) = self.autosave.dir.clone() else { return false };
        for s in list(&dir) {
            if self.restore_slot(&s) {
                return true;
            }
        }
        false
    }

    /// Slots not open now, newest first, at most [`MAX_LISTED`] (start page,
    /// Open recent). Read from disk once until a slot changes.
    pub fn leftover_slots(&mut self) -> Vec<Slot> {
        let Some(dir) = self.autosave.dir.clone() else { return vec![] };
        if self.autosave.leftovers.is_none() {
            self.autosave.leftovers = Some(list(&dir));
        }
        let current = self.autosave.slot.as_ref().map(|(_, s)| s.clone());
        self.autosave.leftovers.as_ref().map(|l| l.iter().filter(|s| Some(&s.path) != current.as_ref()).take(MAX_LISTED).cloned().collect()).unwrap_or_default()
    }

    /// Open a leftover slot (start page, Open recent): as File > Open would.
    pub fn open_slot(&mut self, slot: &Slot) {
        self.autosave_now();
        self.restore_slot(slot);
    }

    /// File > Revert to saved: reload the file, drop the slot.
    pub fn revert_to_saved(&mut self) {
        let Some(path) = self.doc.path.clone() else { return };
        match score::load_path(&path) {
            Ok(song) => {
                self.drop_autosave();
                self.replace_document(song, Some(path), "Reverted to the saved file".into());
            }
            Err(e) => self.set_status(format!("Revert failed: {e}")),
        }
    }
}
