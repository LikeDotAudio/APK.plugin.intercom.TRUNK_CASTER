// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The baked `data/seed/` tree (build.rs), laid onto the state volume.
//!
//! The manuals under `KNOWN PROTOCOLS/` are reference data and are rewritten
//! every boot, so a new image brings new manuals. Everything else
//! (`fader.json`, `settings.json`, `relay.json`, `sites.json`, …) is the
//! operator's starting configuration: written only when absent, so an edit
//! on the volume survives a restart.

use std::io;
use std::path::Path;

include!(concat!(env!("OUT_DIR"), "/seed.rs"));

/// Lay the seed onto `root`. Returns (written, kept).
pub fn lay(root: &Path) -> io::Result<(usize, usize)> {
    let (mut written, mut kept) = (0, 0);
    for (rel, bytes) in SEED {
        let path = root.join(rel);
        let reference = rel.starts_with("KNOWN PROTOCOLS/");
        if !reference && path.exists() {
            kept += 1;
            continue;
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, bytes)?;
        written += 1;
    }
    Ok((written, kept))
}

/// How many files the seed holds, and how many of them are manuals.
pub fn census() -> (usize, usize) {
    (SEED.len(), SEED.iter().filter(|(r, _)| r.starts_with("KNOWN PROTOCOLS/")).count())
}
