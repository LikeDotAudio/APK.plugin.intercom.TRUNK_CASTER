// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-trunk_caster` — this plugin as its own container. The runner connects with
//! a last will, publishes config.ini and `incoming/api` retained, answers
//! `outgoing/selftest_run` through `self_test::self_test_json`, keeps the health
//! file and stops cleanly on SIGTERM; `run_trunk_caster_agent` is the rest.
//!
//! `manifest = "agent.toml"` (ROAD-3478): the manifest is compiled in, and the
//! runner serves `GET /status` / `GET /telemetry` on 127.0.0.1:8220 — `running`
//! until a remote frame speaks, `serving` after.

apk_plugin_runner::main!(token = "trunk_caster", lib = apkaudio_trunk_caster, run = [run_trunk_caster_agent], panels = [trunk_caster], manifest = "agent.toml");
