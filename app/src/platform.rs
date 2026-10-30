//! The few things that differ between the desktop and Android. Every function
//! has a desktop version, so the same sources build everywhere.
//!
//! On Android the host (`../chipsmith-android`) sets `HOME`, `XDG_CONFIG_HOME`,
//! `TMPDIR`, `CHIPSMITH_SF2`, `CHIPSMITH_FONTS` and `CHIPSMITH_DOCS` before
//! calling [`crate::run`], so settings, the library, the SoundFont and the fonts
//! all go through the ordinary path-based code.

use std::path::PathBuf;

pub const ANDROID: bool = cfg!(target_os = "android");

/// The primary pointer is a finger: bigger controls, touch wording in hints.
pub fn touch_first() -> bool {
    ANDROID
}

#[cfg(target_os = "android")]
extern "C" {
    /// Provided by the Android host's C shim (app/jni/src/chipsmith_glue.c).
    fn chipsmith_platform_insets(out: *mut i32);
}

/// Pixels to keep clear on each side (display cutout, system bars), as
/// `[left, top, right, bottom]`. Always zero on the desktop; poll it every
/// frame because it changes after startup and on rotation.
pub fn insets() -> [i32; 4] {
    #[cfg(target_os = "android")]
    {
        let mut v = [0i32; 4];
        unsafe { chipsmith_platform_insets(v.as_mut_ptr()) };
        v
    }
    #[cfg(not(target_os = "android"))]
    {
        [0; 4]
    }
}

/// Where the in-app file browser starts: `CHIPSMITH_DOCS`, else the home dir.
pub fn documents_dir() -> Option<PathBuf> {
    std::env::var_os("CHIPSMITH_DOCS").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(PathBuf::from))
}
