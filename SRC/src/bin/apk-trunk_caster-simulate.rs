// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-trunk_caster-simulate` — the old `trunk-caster simulate`: the caster
//! run headless and flat out for days of simulated time, recording a status
//! and globe frame every `--every` simulated seconds into day files a replay
//! can play back (src/simulate.rs).
//!
//! A BINARY, NOT A VERB. A year takes minutes of CPU, runs on a scratch copy
//! of the caster's folders, and writes files; a verb would hold the live
//! caster's lock (or fork its state) and answer long after the request
//! timed out. Nothing on the bus is touched.
//!
//!   apk-trunk_caster-simulate [--root DIR] [--days N] [--first-day N]
//!                             [--every SIM_S] [--tick-ms MS] [--out DIR] [--fader FILE]
//!
//! `--root` defaults to the caster's state volume (config.ini `state_dir`,
//! APK_TRUNK_STATE_DIR); when that holds no manuals the baked seed is laid
//! into a scratch folder first, so it runs on a machine with no caster too.

use std::path::PathBuf;

fn main() {
    let settings = match apkaudio_trunk_caster::Settings::load() {
        Ok(s) => s,
        Err(why) => {
            eprintln!("🛑 {why}");
            std::process::exit(2);
        }
    };
    let mut root = PathBuf::from(&settings.state_dir);
    let mut o = apkaudio_trunk_caster::simulate::SimOpts {
        days: 365,
        first_day: 0,
        every: 1800.0,
        tick_ms: settings.tick.as_millis() as u64,
        out: PathBuf::new(),
        fader: None,
    };
    let mut out = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |name: &str| {
            args.next().unwrap_or_else(|| {
                eprintln!("🛑 {name} needs a value");
                std::process::exit(2);
            })
        };
        match a.as_str() {
            "--root" => root = PathBuf::from(val("--root")),
            "--days" => o.days = val("--days").parse().unwrap_or(365),
            "--first-day" => o.first_day = val("--first-day").parse().unwrap_or(0),
            "--every" => o.every = val("--every").parse::<f64>().unwrap_or(1800.0).max(1.0),
            "--tick-ms" => o.tick_ms = val("--tick-ms").parse().unwrap_or(o.tick_ms),
            "--out" => out = Some(PathBuf::from(val("--out"))),
            "--fader" => o.fader = Some(PathBuf::from(val("--fader"))),
            "-h" | "--help" => {
                println!("apk-trunk_caster-simulate [--root DIR] [--days N] [--first-day N] [--every SIM_S] [--tick-ms MS] [--out DIR] [--fader FILE]");
                return;
            }
            other => {
                eprintln!("🛑 unknown argument {other} (--help)");
                std::process::exit(2);
            }
        }
    }
    let layout = apkaudio_trunk_caster::sdk::folders::Layout::new(&root);
    if !layout.known_protocols().is_dir() {
        let scratch = std::env::temp_dir().join(format!("apk-trunk-caster-seed-{}", std::process::id()));
        if let Err(e) = apkaudio_trunk_caster::seed::lay(&scratch) {
            eprintln!("🛑 no manuals under {} and the seed would not lay: {e}", root.display());
            std::process::exit(1);
        }
        eprintln!("🌱 no manuals under {}; the baked seed is laid in {}", root.display(), scratch.display());
        root = scratch;
    }
    let layout = apkaudio_trunk_caster::sdk::folders::Layout::new(&root);
    o.out = out.unwrap_or_else(|| layout.global().join("replay"));
    let endpoint = apkaudio_contracts::trunk::caster_wildcard();
    if let Err(e) = apkaudio_trunk_caster::simulate::run(&layout, settings.shape, endpoint, settings.site.clone(), &o) {
        eprintln!("🛑 simulate: {e}");
        std::process::exit(1);
    }
}
