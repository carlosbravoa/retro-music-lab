//! User library: instrument presets (`~/.config/retromusiclab/instruments/*.inst`)
//! and song templates (`~/.config/retromusiclab/templates/*.score`).

use anyhow::{Context, Result};
use score::{Instrument, Song};
use std::path::{Path, PathBuf};

/// `$XDG_CONFIG_HOME`, else `~/.config`.
fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

/// The app's folder: settings, autosave, presets and templates.
pub fn base() -> Option<PathBuf> {
    config_home().map(|p| p.join("retromusiclab"))
}

/// The app was called Chipsmith before (`chipsmith` folder). On the first
/// start under the new name, copy that folder to the new one when only the
/// old one exists. Returns a status message when something was copied.
pub fn migrate_old_config() -> Option<String> {
    migrate_config_in(&config_home()?)
}

/// [`migrate_old_config`] for a given config home (tests use a scratch one).
pub fn migrate_config_in(home: &Path) -> Option<String> {
    let (old, new) = (home.join("chipsmith"), home.join("retromusiclab"));
    if new.exists() || !old.is_dir() {
        return None;
    }
    match copy_dir(&old, &new) {
        Ok(n) => Some(format!("Settings and library copied from {} ({n} files)", old.display())),
        Err(e) => {
            eprintln!("settings: copying {} failed: {e}", old.display());
            None
        }
    }
}

/// Copy `from` into `to` recursively; returns the number of files copied.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<usize> {
    std::fs::create_dir_all(to)?;
    let mut n = 0;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type()?.is_dir() {
            n += copy_dir(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst)?;
            n += 1;
        }
    }
    Ok(n)
}

pub fn autosave_path() -> Option<PathBuf> {
    base().map(|b| b.join("autosave.score"))
}

pub fn dir(kind: &str) -> Option<PathBuf> {
    base().map(|b| b.join(kind))
}

fn safe_name(name: &str) -> String {
    name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '_' }).collect::<String>().trim().to_string()
}

/// (preset name, params), sorted by name.
pub fn list_presets() -> Vec<(String, Vec<(String, String)>)> {
    let Some(d) = dir("instruments") else { return vec![] };
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "inst").unwrap_or(false) {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    if let Ok(song) = score::parse_score(&text) {
                        if let Some(i) = song.instruments.first() {
                            out.push((i.name.clone(), i.params.clone()));
                        }
                    }
                }
            }
        }
    }
    out.sort_by_key(|a| a.0.to_lowercase());
    out
}

pub fn save_preset(name: &str, params: &[(String, String)]) -> Result<PathBuf> {
    let d = dir("instruments").context("no config dir")?;
    std::fs::create_dir_all(&d)?;
    let inst = Instrument { id: 0, name: name.to_string(), params: params.to_vec() };
    let mut song = Song::default();
    song.instruments.push(inst);
    let text = score::write_score(&song);
    let path = d.join(format!("{}.inst", safe_name(name)));
    std::fs::write(&path, text)?;
    Ok(path)
}

pub fn delete_preset(name: &str) -> Result<()> {
    let d = dir("instruments").context("no config dir")?;
    std::fs::remove_file(d.join(format!("{}.inst", safe_name(name))))?;
    Ok(())
}

/// (template name, path), sorted.
pub fn list_templates() -> Vec<(String, PathBuf)> {
    let Some(d) = dir("templates") else { return vec![] };
    let mut out: Vec<(String, PathBuf)> = std::fs::read_dir(&d)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "score").unwrap_or(false)).map(|p| (p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), p)).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// Save the song's instruments and track layout (optionally with notes) as a template.
pub fn save_template(name: &str, song: &Song, include_notes: bool) -> Result<PathBuf> {
    let d = dir("templates").context("no config dir")?;
    std::fs::create_dir_all(&d)?;
    let mut s = song.clone();
    s.title = name.to_string();
    s.source = String::new();
    if !include_notes {
        for t in &mut s.tracks {
            t.notes.clear();
        }
        s.sections.clear();
    }
    let path = d.join(format!("{}.score", safe_name(name)));
    std::fs::write(&path, score::write_score(&s))?;
    Ok(path)
}

pub fn load_template(path: &std::path::Path) -> Result<Song> {
    Ok(score::load_path(path)?)
}

#[cfg(test)]
mod migrate_tests {
    use super::*;

    #[test]
    fn old_chipsmith_folder_is_copied_once() {
        let home = std::env::temp_dir().join(format!("retromusiclab-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let old = home.join("chipsmith");
        std::fs::create_dir_all(old.join("instruments")).unwrap();
        std::fs::write(old.join("settings"), "grid=1\n").unwrap();
        std::fs::write(old.join("autosave.score"), "song\n").unwrap();
        std::fs::write(old.join("instruments/lead.inst"), "inst\n").unwrap();
        let msg = migrate_config_in(&home).expect("copied");
        assert!(msg.contains("3 files"), "{msg}");
        let new = home.join("retromusiclab");
        assert_eq!(std::fs::read_to_string(new.join("settings")).unwrap(), "grid=1\n");
        assert_eq!(std::fs::read_to_string(new.join("autosave.score")).unwrap(), "song\n");
        assert_eq!(std::fs::read_to_string(new.join("instruments/lead.inst")).unwrap(), "inst\n");
        assert!(old.join("settings").is_file(), "the old folder stays");
        // second start: the new folder exists, nothing happens
        std::fs::write(new.join("settings"), "grid=2\n").unwrap();
        assert!(migrate_config_in(&home).is_none());
        assert_eq!(std::fs::read_to_string(new.join("settings")).unwrap(), "grid=2\n");
        // no old folder: nothing happens
        let empty = home.join("fresh");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(migrate_config_in(&empty).is_none());
        assert!(!empty.join("retromusiclab").exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
