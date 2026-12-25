# PLUGIN.TRUNK_CASTER contracts

← [Standards and Protocols](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

Every contract that this code keeps. The paths are under `SRC/`. The document shapes are in the `trunk` contract (`TRUNK.md`, repository `APK.contracts`).

## MQTT topics (under `APK.audio/System/Protocols/`)

| Topic | Direction | Retained | Content |
|---|---|---|---|
| `trunk/Frame/{frame}` | publish | yes | device, trunks, connections, crosspoints |
| `trunk/Booking/{id}`, `trunk/Site/{slug}`, `trunk/Relay/{matrix}/{port}` | publish | yes | bookings, sites, relays |
| `trunk/View/…` | publish | yes | status, report, regions, phone book, bandwidth, captures, presets, productions, taps, globe |
| `trunk/Event/{kind}` | publish | no | crosspoint, GPIO, label, gain, relay |
| `trunk/outgoing/command` | subscribe | retained is ignored | one command |
| `trunk/incoming/result` | publish | no | the answer |
| `trunk_sim/{protocol}/Frames/line`, `…/ack`, `…/reject`, `…/voice1`, `…/voice5` | both | no | the MQTT twin of the Ward-Beck line, and voices |

Kept by `SRC/src/bus.rs:555`, `SRC/src/bus.rs:592`, `SRC/src/views.rs:133`.

## Commands

21 verbs: `connect`, `release`, `rename`, `book`, `cancel_booking`, `crosspoint_reset`, `crosspoint_settings`, `fader`, `fader_preset`, `fader_quick`, `clock`, `gain`, `taps_unity`, `relay_bind`, `relay_unbind`, `relay_event`, `gpio`, `panel_seek`, `capture_start`, `capture_stop`, `globe_config` (`SRC/src/command.rs:48`).

## Ward-Beck line

TCP `wb_port` 7879 on `wb_bind`. Frames and simulators send `CHECKIN`, `CLOSE` and `OPEN` lines; each line also goes to the MQTT twin (`SRC/src/lib.rs:25`).

## Configuration (`config.ini`, `[trunk_caster]`)

`state_dir`, `site` `HQ`, `frames_per_protocol` 10, `user_ports` 56, `casters` 8, `channels` 8, `tick_ms` 250, `wb_bind`, `wb_port`, `mqtt_twin`, `voices`, `batch_ms` 100, `batch_max` 200, `publish_ms` 1000, `views_ms` 5000, `restate_s` 30. An unknown key is refused (`SRC/src/lib.rs:120`). `APK_TRUNK_STATE_DIR` and `APK_TRUNK_SITE` win over the file.

## Command line

`apk-trunk_caster-simulate --days --first-day --every --tick-ms --root --out --fader` (`src/bin/apk-trunk_caster-simulate.rs`).

## Files

`data/protocols.json` (protocol table), `data/seed/` (manuals and start configuration, laid on the volume at start).

## Shared runner contracts

The binary is built on `apk-plugin-runner` (the `APK.plugin.SDK` repository). The runner keeps these contracts for this module. The file paths are those of the monorepo engine tree.

| Contract | Value | Kept by |
|---|---|---|
| Broker | `MQTT_HOST`, `MQTT_PORT`, `APK_MQTT_USERNAME`, `APK_MQTT_PASSWORD` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:338`, `DISCOVERY.Engine/SRC/RUNNER/src/session.rs:27` |
| Config, retained | `APK.audio/System/Protocols/trunk_caster/config` (`config.ini` as JSON), `/status` = `online`, `/host` on a broker that the bench owns | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:181` |
| Last will, retained | `APK.audio/System/Protocols/trunk_caster/incoming/state` = `unavailable` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:36` |
| Tick | `APK.audio/System/Protocols/trunk_caster/incoming/telemetry` with `uptime_s`, `pid`, `last_tick_age_s` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:68` |
| API description, retained | `APK.audio/System/Protocols/trunk_caster/incoming/api`; `APK.audio/System/Protocols/trunk_caster/outgoing/api_get` asks for it again | `DISCOVERY.Engine/SRC/RUNNER/src/api.rs:5` |
| Self test | `APK.audio/System/Protocols/trunk_caster/outgoing/selftest` and `/outgoing/selftest_run`; the result comes back in `incoming/` | `DISCOVERY.Engine/SRC/RUNNER/src/wire.rs:337` |
| Config override | `APK_PLUGIN_CONFIG` = a `config.ini` file that replaces the compiled-in one | `DISCOVERY.Engine/SRC/RUNNER/src/group.rs:34` |
| Watchdog and stop | `APK_PLUGIN_STALL_SECS` (default 120), `APK_PLUGIN_DRAIN_SECS` (default 8), `APK_POD` | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:370` |
| Command line | no argument runs the agent; `--help` and `--version` print and exit | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:365` |
| Disable | `enabled = false`: the process idles and reports "disabled in config" | `DISCOVERY.Engine/SRC/RUNNER/src/lib.rs:434` |
| Loopback telemetry | `GET /status` and `GET /telemetry` on `127.0.0.1:8220`; `APK_TELEMETRY_PORT` moves it, `0` turns it off | `agent.toml` `[telemetry]`, `DISCOVERY.Engine/SRC/RUNNER/src/loopback.rs:53` |
| Device panels, retained | `APK.audio/System/Gui/Panels/<key>`, built from `gui/manifest.json` and its template | `DISCOVERY.Engine/SRC/RUNNER/src/panels.rs:92` |

## Additions: readback, environment and state files

### Retained-document readback (subscribed)

At each connect the caster subscribes to `trunk/` + `Frame/+`, `Device/Frame/+`, `Trunk/+`, `Connection/+`, `Crosspoint/+`, `Booking/+`, `Site/+`, `Relay/+/+`, `View/#` (`SRC/src/bus.rs:571-586`). A document that it holds and another client erased is said again. A retained document that it does not hold is erased. `Device/Frame/+`, `Trunk/+`, `Connection/+` and `Crosspoint/+` are old families: nothing writes them now. It also publishes its agent state (`SRC/src/bus.rs:687`).

### Environment variables

| Variable | Use | Kept at |
|---|---|---|
| `APK_TRUNK_STATE_DIR`, `APK_TRUNK_SITE` | replace `state_dir` and `site` | `SRC/src/lib.rs:171-177` |
| `TRUNK_VOICES_DIR` | folder of received voice recordings; default `TRUNK-USAGE/voices` under the state folder | `SRC/src/runtime/boot.rs:46` |
| `COMPUTERNAME`, else `HOSTNAME` | host name of the default relay configuration | `SRC/src/sdk/types/relay.rs:50` |
| `USERNAME`, else `USER` | port labels of the 2x2 relay | `SRC/src/sdk/types/relay.rs:61` |
| `APK_BUS_LOAD_S`, `APK_BUS_LOAD_WARM_S`, `APK_BUS_LOAD_HOUR`, `APK_PASS_COST_PARTS` | test only: the ignored load and cost measurements | `SRC/src/plugin_tests.rs:280-294`, `:673` |

### State files (under `state_dir`)

| File | Content | Kept at |
|---|---|---|
| `TRUNK-CROSS POINTS/`: `crosspoints.json`, `deltas.jsonl`, `settings.json`, `seeking.json`, `seeks/`, `gpio.jsonl`, `renames.jsonl`, `wardbeck.log`, `checkin.wb` | routing state and logs | `SRC/src/sdk/folders.rs:124-160` |
| `TRUNK-GLOBAL/`: `sites.json`, `globe.json`, `regions.json`, `preferences.jsonl`, `trends.json` | globe and usage | `SRC/src/sdk/folders.rs` |
| `TRUNK-RELAY/`: `relay.json`, `state.json`, `events.jsonl` | the relay on this computer | `SRC/src/sdk/folders.rs:108-112` |
| `TRUNK-SIMULATOR/`: `fader.json`, `timeline.json`, `runs/` | simulator | `SRC/src/sdk/folders.rs` |
| `TRUNK-USAGE/`: `bookings.json`, `state.json`; `TRUNK-USERS/labels.jsonl` | bookings, usage, label events | `SRC/src/sdk/folders.rs:118-121` |
| `voices/voices.jsonl` and WAV files | one line for each new recording | `SRC/src/voices.rs:85-168` |
| `apk-trunk_caster-simulate` output: `day-NNN.json`, `index.json` | replay days | `SRC/src/simulate.rs:114-130` |

## Names in the source that are not contracts

The source holds these names. Each one is not a contract, for the reason given.

| Name | File and line | Why |
|---|---|---|
| `APK.audio/System/Protocols/trunk/View/Taps` | `SRC/src/plugin_tests.rs:197` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/trunk/View/…` |
| `APK.audio/System/Protocols/trunk/Site/nowhere` | `SRC/src/plugin_tests.rs:241` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/trunk/Site/{slug}` |
| `APK.audio/System/Protocols/trunk/Connection/c-from-an-earlier-run` | `SRC/src/plugin_tests.rs:252` | test value in unit test code: a document left by an earlier run, which the test expects the readback to erase (`Connection/+` is in the readback filters, `SRC/src/bus.rs:572`) |
| `APK.audio/System/Protocols/trunk/View/Taps/berlin-01` | `SRC/src/views.rs:339` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/trunk/View/…` |

*Part of APK.audio. MIT Licence.*
