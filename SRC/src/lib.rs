// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! apkaudio-trunk_caster — Trunk-Caster's caster, on the APK plugin SDK (ROAD-3440).
//!
//! WHAT CAME ACROSS. The caster's logic is the Trunk-Caster runtime's own
//! (imported as `INTERCOM.Caster/SRC/RUST-RUNTIME`, retired there by ROAD-3453
//! once everything had come across — INTERCOM.Caster's ARCHITECTURE page says
//! where each module went): `runtime`, `routing`, `crosspoints`, `wb`,
//! `voices`, `discover`, `protocol`, `frame`, `bookings`, `relay`, `trends`,
//! `recorder`, `report`, `simulate`, `users`, `analyzer`, `snmp`, `util`, and
//! the SDK's model under `sdk/`. Its state is still the TRUNK-* folders, now
//! on the state volume.
//!
//! WHAT WAS REPLACED. Its HTTP server, WebSocket, server-rendered pages and
//! file-drop interface are gone; `bus.rs` puts the same state on the bus as
//! the `trunk` contract's retained documents and events, and `command.rs`
//! answers the 21 verbs that were its POST routes; `views.rs` publishes what
//! its GET-only routes served (status, report, regions, phone book, bandwidth,
//! captures, presets, productions, trend history, tap strips) as retained
//! `trunk/View/…` documents, and `simulate` is its own binary. Its own MQTT client is
//! `sdk/mqtt.rs` on rumqttc and the APK broker. The protocol table is data
//! (`data/protocols.json`), and the manuals and starting configuration are
//! baked from `data/seed/` (`seed.rs`) and laid onto the volume at boot.
//!
//! WHAT IS KEPT AS A WIRE. The Ward-Beck TCP port (`wb_port`, 7879): real
//! frames and the simulators check in there, and every line goes down it
//! *and* its MQTT twin, as Trunk-Caster designed (double validation).

use std::time::Duration;

pub mod bus;
pub mod command;
pub mod sdk;
pub mod seed;
pub mod self_test;

mod analyzer;
pub mod report;
pub mod simulate;
pub mod views;
mod bookings;
mod crosspoints;
mod discover;
mod frame;
mod protocol;
mod recorder;
mod relay;
mod routing;
pub mod runtime;
mod snmp;
mod trends;
mod users;
mod util;
mod voices;
mod wb;

/// The compiled-in config.ini — a self test and the agent read the same text.
pub const CONFIG_INI: &str = include_str!("../config.ini");

/// Every tunable this agent reads, from `[trunk_caster]` in config.ini.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub state_dir: String,
    pub site: String,
    pub shape: sdk::Shape,
    pub tick: Duration,
    pub wb_bind: String,
    /// None: no Ward-Beck port.
    pub wb_port: Option<u16>,
    pub mqtt_twin: bool,
    /// How long a twin waits to share a `…/line` message with its frame's next ones (contracts 0.6.0).
    pub batch: Duration,
    /// The most twins one `…/line` message carries.
    pub batch_max: usize,
    pub voices: bool,
    pub publish: Duration,
    /// Between passes over the read-only views (`trunk/View/…`, views.rs).
    pub views: Duration,
    pub restate: Duration,
}

/// The keys the runner reads from this section, not this crate.
const RUNNER_KEYS: [&str; 3] = ["raise", "serves", "panels_expire_after_s"];

impl Settings {
    /// Parse `[trunk_caster]` out of an ini text. A missing or malformed key is
    /// named rather than a value guessed; an unknown key is refused, so a typo
    /// in the file is not silently a default.
    pub fn from_ini(text: &str) -> Result<Settings, String> {
        let mut in_section = false;
        let mut kv = std::collections::BTreeMap::new();
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_section = line == format!("[{}]", self_test::MODULE);
                continue;
            }
            if !in_section || line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { return Err(format!("not a key = value line: {line}")) };
            kv.insert(k.trim().to_string(), v.trim().to_string());
        }
        let get = |k: &str| kv.get(k).cloned().ok_or_else(|| format!("config.ini declares no {k}"));
        let num = |k: &str| -> Result<u64, String> {
            let v = get(k)?;
            v.parse::<u64>().map_err(|_| format!("{k} = {v} is not a whole number"))
        };
        let flag = |k: &str| -> Result<bool, String> {
            match get(k)?.as_str() {
                "on" | "true" | "yes" | "1" => Ok(true),
                "off" | "false" | "no" | "0" => Ok(false),
                v => Err(format!("{k} = {v} is not on/off")),
            }
        };
        let known = [
            "state_dir", "site", "frames_per_protocol", "user_ports", "casters", "channels", "tick_ms", "wb_bind", "wb_port",
            "mqtt_twin", "batch_ms", "batch_max", "voices", "publish_ms", "views_ms", "restate_s",
        ];
        if let Some(k) = kv.keys().find(|k| !known.contains(&k.as_str()) && !RUNNER_KEYS.contains(&k.as_str())) {
            return Err(format!("config.ini declares {k}, which nothing reads"));
        }
        let shape = sdk::Shape {
            frames_per_protocol: num("frames_per_protocol")? as usize,
            user_ports: num("user_ports")? as usize,
            casters_per_frame: num("casters")? as usize,
            channels_per_trunk: num("channels")? as usize,
        };
        if shape.frames_per_protocol == 0 || shape.user_ports == 0 || shape.casters_per_frame == 0 || shape.channels_per_trunk == 0 {
            return Err("frames_per_protocol, user_ports, casters and channels must all be at least 1".into());
        }
        let tick_ms = num("tick_ms")?;
        let publish_ms = num("publish_ms")?;
        let views_ms = num("views_ms")?;
        let restate_s = num("restate_s")?;
        if tick_ms < 20 || publish_ms < 100 || views_ms < 1000 || restate_s == 0 {
            return Err("tick_ms ≥ 20, publish_ms ≥ 100, views_ms ≥ 1000 and restate_s ≥ 1, or the agent spins".into());
        }
        let (batch_ms, batch_max) = (num("batch_ms")?, num("batch_max")? as usize);
        if batch_ms == 0 || !(1..=apkaudio_contracts::trunk::BATCH_MAX).contains(&batch_max) {
            return Err(format!("batch_ms must be above 0 and batch_max within 1–{}", apkaudio_contracts::trunk::BATCH_MAX));
        }
        let wb_port = match get("wb_port")?.as_str() {
            "" => None,
            v => Some(v.parse::<u16>().map_err(|_| format!("wb_port = {v} is not a port"))?),
        };
        let site = get("site")?;
        if site.is_empty() {
            return Err("site is empty".into());
        }
        Ok(Settings {
            state_dir: get("state_dir")?,
            site,
            shape,
            tick: Duration::from_millis(tick_ms),
            wb_bind: get("wb_bind")?,
            wb_port,
            mqtt_twin: flag("mqtt_twin")?,
            batch: Duration::from_millis(batch_ms),
            batch_max,
            voices: flag("voices")?,
            publish: Duration::from_millis(publish_ms),
            views: Duration::from_millis(views_ms),
            restate: Duration::from_secs(restate_s),
        })
    }

    /// The compiled-in file with the environment laid over it
    /// (`APK_TRUNK_STATE_DIR`, `APK_TRUNK_SITE`).
    pub fn load() -> Result<Settings, String> {
        let mut s = Settings::from_ini(CONFIG_INI)?;
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        if let Some(v) = env("APK_TRUNK_STATE_DIR") {
            s.state_dir = v;
        }
        if let Some(v) = env("APK_TRUNK_SITE") {
            s.site = v;
        }
        Ok(s)
    }
}

/// The agent: blocking, run on its own thread by the runner.
pub fn run_trunk_caster_agent(mqtt_host: &str, mqtt_port: u16) {
    let settings = match Settings::load() {
        Ok(s) => s,
        Err(why) => {
            // The compiled-in file is wrong: a build defect, said once, loudly.
            apk_plugin_runner::elog!(error, "🛑 [TRUNK_CASTER] {why}");
            apk_plugin_runner::loopback::fatal(format!("config.ini: {why}"));
            return;
        }
    };
    bus::run(&settings, mqtt_host, mqtt_port);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manifest the binary compiles in parses, declares the loopback port
    /// and lists every key of config.ini's [trunk_caster] as read (ROAD-3478).
    #[test]
    fn the_compiled_in_manifest_parses_and_reads_every_config_key() {
        let manifest = apkaudio_contracts::embedded_manifest!().expect("agent.toml parses");
        assert_eq!(manifest.name, "trunk_caster");
        assert_eq!(manifest.telemetry_port, 8220);
        let config = apk_plugin_runner::ini_to_json(include_str!("../config.ini"));
        let keys: Vec<&str> = config["trunk_caster"].as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(manifest.unread_config_keys(keys), Some(0), "a [trunk_caster] key nothing reads");
    }

    #[test]
    fn the_compiled_in_config_parses() {
        let s = Settings::from_ini(CONFIG_INI).unwrap();
        assert_eq!(s.wb_port, Some(7879));
        assert_eq!(s.shape.channels_per_trunk, 8);
        assert!(s.mqtt_twin && s.voices);
        assert_eq!((s.batch, s.batch_max), (Duration::from_millis(100), 200));
    }

    #[test]
    fn a_missing_wrong_or_unknown_tunable_is_named_not_guessed() {
        let base = CONFIG_INI.replace("tick_ms = 250", "");
        assert!(Settings::from_ini(&base).unwrap_err().contains("tick_ms"));
        let bad = CONFIG_INI.replace("tick_ms = 250", "tick_ms = soon");
        assert!(Settings::from_ini(&bad).unwrap_err().contains("tick_ms"));
        let typo = CONFIG_INI.replace("tick_ms = 250", "tick_ms = 250\ntikc_ms = 9");
        assert!(Settings::from_ini(&typo).unwrap_err().contains("tikc_ms"));
        let big = CONFIG_INI.replace("batch_max = 200", "batch_max = 501");
        assert!(Settings::from_ini(&big).unwrap_err().contains("batch_max"));
        let none = CONFIG_INI.replace("wb_port = 7879", "wb_port =");
        assert_eq!(Settings::from_ini(&none).unwrap().wb_port, None);
    }

    #[test]
    fn the_runner_keys_are_left_to_the_runner() {
        assert!(CONFIG_INI.contains("raise = compose") && CONFIG_INI.contains("serves = trunk"));
        assert!(Settings::from_ini(CONFIG_INI).is_ok());
    }
}

#[cfg(test)]
mod plugin_tests;
