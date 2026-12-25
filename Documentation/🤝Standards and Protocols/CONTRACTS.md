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

`apk-trunk_caster-simulate` (`SRC/src/bin/apk-trunk_caster-simulate.rs:48-68`): `--root DIR`, `--days` 365, `--first-day` 0, `--every` 1800 (seconds, at least 1), `--tick-ms`, `--out DIR` (default `TRUNK-GLOBAL/replay`), `--fader FILE`, `-h`/`--help`. Exit 2 for an unknown argument or a settings error; exit 1 for a seed or simulation failure.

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
| `TRUNK-USAGE/voices/` (or `TRUNK_VOICES_DIR`): `voices.jsonl`, `{frame}-{kind}.wav` | one line and one WAV (16-bit mono) for each new recording | `SRC/src/voices.rs:85-168`, `:297` |
| `TRUNK-USERS/{id}.json` | one `UserRecord` for each request; the simulator records on disk are capped | `SRC/src/users.rs:10`, `SRC/src/sdk/types/users.rs:19` |
| `TRUNK-USAGE/gains.jsonl` | one `GainEvent` for each gain change | `SRC/src/runtime/volume.rs:154` |
| `TRUNK-SIMULATOR/captures/{id}.json`, `runs.json`, `runs/run-{unix}-{reason}.json` | captures (at most 40000 samples) and simulator runs (12 run files, 200 index rows). The run folder is deleted at start | `SRC/src/analyzer.rs`, `SRC/src/recorder.rs:22-42` |
| `apk-trunk_caster-simulate` output: `day-NNN.json`, `index.json` | replay days | `SRC/src/simulate.rs:114-130` |

## Audit additions

Paths are under `SRC/src/` unless they start with another folder.

### Bus detail

| Contract | Value | Kept at |
|---|---|---|
| Client identifiers | `apkaudio-trunk-caster-{pid}`, `…-wb-{pid}` (MQTT twin), `…-voice-{pid}`; keepalive 30 s; packet limit 1 MiB; broker credentials from `broker_auth` | `bus.rs:536-550`, `sdk/mqtt.rs:83-89` |
| Quality of service | command subscribed QoS 1; readback QoS 0; retained documents and views QoS 1; events, state and panel leaves QoS 0 | `bus.rs:584-586`, `:668`, `:678`, `:691-694` |
| Resend and erase | a new session says every retained document again; an erased document that the caster holds is said again; a retained document that it does not hold gets an empty retained payload | `bus.rs:589`, `:638-660` |
| Panel leaves, not retained | `APK.audio/System/Protocols/trunk_caster/Device/Caster/{slug(site)}/` + `last_online` (`-1`), `model`, `name`, `protocols`, `frames`, `trunks`, `connections`, `crosspoints`, `bookings`, `remote_frames`, `wardbeck` (endpoint or `off`), `clock`, `speed`, `running`, `granted`, `denied`; every `restate_s` | `bus.rs:460-489` |
| Panel manifest | family `trunk_caster`, tab `9_Trunk_Caster`, tree `7_Device_Consoles`, `device_path` `Caster/+`, BIM part `protocol/trunk-caster`; every panel field is read-only | `SRC/gui/manifest.json`, `SRC/gui/trunk_caster/trunk_caster.json` |
| Event kinds | `Crosspoint`, `Gpio`, `Label`, `Gain`, `Relay`, each with `seq` | `bus.rs:440-445` |
| Booking document | ids `bk-NNNNN` and `sbk-NNNNN` (simulator); status `booked`, `on-air`, `done`, `failed`, `missed`; finished ones kept 6 h; at most 300 upcoming simulator bookings and 2000 in the file | `bookings.rs:14-18` |

### Command arguments

| Verb | `args` | Kept at |
|---|---|---|
| `connect` | `id?`, `who`, `from`, `to`, `from_port?`, `to_port?`, `why?`, `where?`, `hold_seconds?`, `gpio[]` | `sdk/types/requests.rs:14` |
| `release`; `cancel_booking` | `connection`; `booking` | `command.rs:48-207` |
| `rename` | `frame`, `port`, `name`, `l6?`, `l8?`, `l16?` | `sdk/types/requests.rs:166` |
| `book` | `frame`, `port`, kind `panel` or `input`, `program`, `who?`, `to?`, `start_hour` 0 to 24, `minutes` 1 to 1440, `daily` | `bookings.rs:104` |
| `crosspoint_settings` | `max_events`, `checkin_every_seconds` (default 30) | `sdk/types/crosspoints.rs:42` |
| `fader`; `fader_preset`; `fader_quick`; `clock` | the `Fader` document; `preset` (`broadcast-day`, `quiet-night`, `morning-drive`, `breaking-news`, `phone-in`, `election-night`, `telethon`, `world-cup-final`, `daily-reset`, `flat-load`, `stress`); `speed?`, `running?`; `hour` | `sdk/types/simulator.rs:14`, `:175-242` |
| `gain` | `trunk` + `end`, or `connection` + `hop`, or `frame` + `input` + `output`; `db` (clamped to -60 to 20), `who?` | `sdk/types/connections.rs:149`, `runtime/volume.rs:125`, `routing.rs:183` |
| `taps_unity` | `frame?`, `who?` | `sdk/types/taps.rs:53` |
| `relay_bind`; `relay_unbind` | `matrix`, `port`, `device_id`, `device_label`, `kind`; `matrix`, `port` | `sdk/types/requests.rs:205`, `runtime/volume.rs:180-209` |
| `relay_event` | `kind`, `device_label`, `matrix?`, `port?`, `peak_dbfs?`, `threshold_dbfs?`, `note?` (`seq` and `at` are set by the caster) | `sdk/types/requests.rs:217` |
| `gpio` | `connection`, `pin`, `state`, `function?`, `note?`. Pins 1 to 8: `blink-panel`, `check-lights`, `set-latch`, `set-listen`, `unset-latch`, `clear`, `last-caller`, `ping` | `sdk/types/requests.rs:48-133` |
| `panel_seek` | `id?`, `who`, `from`, `panel_frame`, `panel_port?`, `why?` | `sdk/types/crosspoints.rs:76` |
| `capture_start`; `capture_stop`; `crosspoint_reset`; `globe_config` | `note`; none; none; the `GlobeConfig` document | `command.rs:48-207`, `sdk/types/globe.rs:14` |

The answer has a status (done, refused or error) and a detail, with the command id and verb (`command.rs:217-223`).

### Ward-Beck wire and voice wire

| Contract | Value | Kept at |
|---|---|---|
| Line | one comma-separated line of 9 fields: site, frame, input, input name, `CLOSE` or `OPEN`, output name, output, out frame, out site; a field with a comma or a quote is quoted | `sdk/wardbeck.rs:123-181` |
| Check-in | input = `CHECKIN`, output = count of closed crosspoints. Frame `{protocol}-*` means every frame of the protocol; frame `*` is ignored. `@host` in the input name gives the remote host | `sdk/wardbeck.rs:101-112`, `wb.rs:207-258` |
| Acknowledge | a non-check-in line that the client sends back counts as an ack for a frame that the client hosts | `wb.rs:259-265` |
| MQTT batches | ack batch `{"acks": {frame: [...]}}` on the protocol topic or `{"acks": [...]}` on the frame topic; `reject` is counted | `wb.rs:285-328` |
| Voice chunk | `V1\|id\|cut\|index\|total samples\|rate\|crc32 hex\|kind\|base64 text\|base64 PCM s16le\|sent_ms`; cuts of 1 s and 5 s on `voice1` and `voice5`; the 5 s cut repairs the 1 s cut; a recording is closed after 4 s of silence | `sdk/voice.rs:25-27`, `:322-355`, `:425-452`, `voices.rs:95` |

### Outbound SNMP

A rename sends an SNMPv2c `SetRequest` over UDP (default port 161) to `target` of `TRUNK-CASTER-SDK/vendor-policy.json`: keys `renames.{vendor or default}` with `transport` (`snmp`, `native`, `sdk`), `version?`, `community?` (default `private`), `port?`, `target?`, `oid?` (the port number is appended), `note?`. No target means that nothing is sent. The seeded file has no target (`runtime/renames.rs:59-150`, `snmp.rs:61-79`, `sdk/types/requests.rs:242-298`).

### Start files (`SRC/data/seed/`)

`build.rs` puts the whole folder into the binary. At start, `KNOWN PROTOCOLS/` is written over the state volume; every other file is written only when it is absent (`seed.rs:17-33`).

| File | Keys |
|---|---|
| `TRUNK-GLOBAL/sites.json` | `sites[]`: `name`, `slug`, `country`, `continent?`, `tier` (`capital`, `province`, `city`), `lat`, `lon`, `frames` (`sdk/sites.rs:39-78`) |
| `TRUNK-GLOBAL/globe.json` | `rotate_deg_per_s`, `tilt_deg`, `show_capitals`, `show_provinces`, `show_cities`, `graticule_deg`, `projection`, `zoom`, `zones[]` {`name`, `offset_hours`, `anchor`} |
| `TRUNK-CROSS POINTS/settings.json` | `max_events`, `checkin_every_seconds` |
| `TRUNK-RELAY/relay.json` | `host`, `protocol_name`, `matrices[]` {`id`, `label`, `io`, `casters`, `port_names`, `bindings?`}, `over_threshold_dbfs` |
| `TRUNK-SIMULATOR/fader.json` | the `Fader` document (`sdk/types/simulator.rs:14`) |
| `KNOWN PROTOCOLS/{protocol}/*.md`, `KNOWN PROTOCOLS/VENDOR/{vendor}/*.md` | manuals. The folder name resolves through `data/protocols.json`; the digest reads `**Type:**` and the `##` sections about trunking and panels (`protocol.rs:48-124`) |

### Seeded RTS estate simulator

`SRC/data/seed/KNOWN PROTOCOLS/VENDOR/RTS/SIMULATOR/` is a Python program that is laid on the volume with the manuals. The caster does not run it. It imports `tc_protocol` and `tc_map` from a `TRUNK-SIMULATOR` folder that is not in this repository; without them the audio port and the map server are off (`rts_sim/env.py:25-39`). `SRC/data/seed/…/SIMULATOR/` is written `SIM/` below.

| Contract | Value | Kept at |
|---|---|---|
| Command line | `--mibs`, `--config`, `--spawn`, `--world`, `--plan`, `--coverage`, `--capitals`, `--no-subsites`, `--scenario`, `--vendor`, `--base-port` 16100, `--map-port` 8080 (0 = off), `--center`, `-c`/`--community` `public`, `--trap-target`, `--chaos`, `--quiet`, `--walk`, `--get`, `--oid`, `--v1`, `--trap-listener`, `--dump-oids`, `--check-mibs`, `--write-config`, `--export-geojson`; exit 2 when no MIB object loads | `SIM/rts_intercom_sim.py:84-184` |
| Configuration JSON | `bind`, `community`, `trap_targets`, `chaos`, `map_port`, `scenario`, `vendor`, `devices[]` (`type` `matrix`, `rvon`, `tm2000`; `subtype`, `name`, `alpha`, `plan`, `series` or `audio_port`, `snmp_port`, `console_port`, `lat`, `lon`, `partner`) | `SIM/sim_config.json`, `SIM/rts_sim/estate.py:36-68` |
| SNMP agent, one for each device | UDP, v1 and v2c, GET, GETNEXT, GETBULK, SET; listens on `0.0.0.0` with community `public` by default; traps are SNMPv2c | `SIM/rts_sim/device.py:159-283` |
| Console, one for each device | TCP line protocol; `help` lists the commands of the device type; no authentication | `SIM/rts_sim/device.py:286-391`, `matrix.py:193-266`, `rvon.py:124-159`, `trunk_master.py:186-236` |
| Audio | a series of 256 UDP ports for each matrix: +0 gives a port, +n is port n | `SIM/rts_sim/audio.py:15-162` |
| World ports | capital i: SNMP 16100+i, console 17100+i, series 20000+256·i; sub-site k: 36000+k, 37000+k, 43000+16k | `SIM/rts_sim/plan.py:155-180` |
| Button actions | `matrices`, `scenario`, `ports`, `port`, `key`, `call`, `hangup`, `claim`, `release`, given to the external map server | `SIM/rts_sim/estate.py:139-185` |
| MIB input | `*.mib`, `*.txt`, `*.my` in `--mibs` (default `../SNMP`) | `SIM/rts_sim/mib.py:92-103` |

### Self-test and logs

Check names (`self_test.rs:44-88`): `landing_spots_build`, `config_section_still_names_this_module`, `the_compiled_in_config_parses`, `protocol_table_and_seed_are_baked`, `contract_topics_build`, `state_volume_is_writable` (device depth; it writes and removes `.selftest-probe`). The exported entry is `self_test_json(depth_word)` (`:169`).

| Topic | Retained | Content | Kept by (engine tree) |
|---|---|---|---|
| `APK.audio/System/Log/trunk_caster/{level}` | no | contract `LogLine` | `DISCOVERY.Engine/SRC/RUNNER/src/report.rs:5`, `:273` |
| `APK.audio/System/Problems/trunk_caster/{key}` | yes, cleared when the fault ends | contract `ProblemRecord` | `DISCOVERY.Engine/SRC/RUNNER/src/report.rs:177`, `:185` |

### Container

| Item | Contract | Kept by |
|---|---|---|
| Compose | service `trunk_caster`, container `Plugin-TRUNK_CASTER`, profile `intercom`, command `apk-trunk_caster`, extends `plugin-host` | `Docker/docker-compose.yml` |
| State volume | `apk-audio-trunk-state` at `/var/lib/apkaudio/trunk` | `Docker/docker-compose.yml` |
| Labels | `audio.apk.purpose` (`.what`, `.why`), `audio.apk.endpoint.1` = TCP `0.0.0.0:7879` | `Docker/docker-compose.yml` |
| CI | `APK.plugin.SDK/.github/workflows/plugin-ci.yml@sdk-v2.5` | `.github/workflows/ci.yml` |

## Names in the source that are not contracts

The source holds these names. Each one is not a contract, for the reason given.

| Name | File and line | Why |
|---|---|---|
| `APK.audio/System/Protocols/trunk/View/Taps` | `SRC/src/plugin_tests.rs:197` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/trunk/View/…` |
| `APK.audio/System/Protocols/trunk/Site/nowhere` | `SRC/src/plugin_tests.rs:241` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/trunk/Site/{slug}` |
| `APK.audio/System/Protocols/trunk/Connection/c-from-an-earlier-run` | `SRC/src/plugin_tests.rs:252` | test value in unit test code: a document left by an earlier run, which the test expects the readback to erase (`Connection/+` is in the readback filters, `SRC/src/bus.rs:572`) |
| `APK.audio/System/Protocols/trunk/View/Taps/berlin-01` | `SRC/src/views.rs:339` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/trunk/View/…` |

## Audit coverage

Line-by-line contract audit. Blank lines, punctuation-only lines, comment lines, Rust `use` lines and `#[cfg(test)]` modules were filtered out before reading; their contents are not audited.

Read: `SRC/src/**` except the test files below, `SRC/build.rs`, `SRC/Cargo.toml`, `SRC/agent.toml`, `SRC/config.ini`, `Docker/docker-compose.yml`, `.github/workflows/ci.yml`, `SRC/gui/manifest.json`, the panel template (French, German and Spanish strings skipped), and the seeded simulator (`rts_intercom_sim.py`, `rts_sim/*.py`, `sim_config.json`, its `README.md`). Bulk data by sample: the start of `data/protocols.json`, of each seeded JSON file and of one manual.

Not read: `SRC/src/plugin_tests.rs`, `SRC/src/routing/tests.rs`, `SRC/src/sdk/types/tests.rs`, the other seeded manuals and the README files among them, the rest of the sampled data files, the repository `README.md` beyond its first 74 lines, and `Documentation/` other than this file. The condensed view hid comment lines, so a contract written only in a comment is not audited.

The runner line references under `DISCOVERY.Engine/SRC/RUNNER/` belong to another repository. Only those lines and their neighbours were checked, not that whole source.

*Part of APK.audio. MIT Licence.*
