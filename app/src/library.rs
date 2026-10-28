//! User library: instrument presets (`~/.config/chipsmith/instruments/*.inst`)
//! and song templates (`~/.config/chipsmith/templates/*.score`).

use anyhow::{Context, Result};
use score::{Instrument, Song};
use std::path::PathBuf;

fn base() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))).map(|p| p.join("chipsmith"))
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
    out.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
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
