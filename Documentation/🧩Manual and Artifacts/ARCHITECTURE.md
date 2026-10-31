# Architecture of PLUGIN.TRUNK_CASTER

← [Manual and Artifacts](INDEX.md) · [Repo README](../../README.md)

How Trunk-Caster itself works (frames, casters, trunks, the Ward-Beck line, double validation) is
explained in the SDK wiki, `PODS/POD.THICK/DISCOVERY.Engine/SDK/Documentation/🧩Manual and Artifacts/TRUNK-CASTER.md`.
This page covers where each piece now lives.

| Part | File | What |
|---|---|---|
| Entry point | `SRC/src/bin/apk-trunk_caster.rs` | `apk_plugin_runner::main!` with `panels = [trunk_caster]`. The runner owns the session, last will, `config`, `incoming/api`, the self test, health and the panel book. |
| Agent | `SRC/src/lib.rs` `Settings`, `run_trunk_caster_agent` → `SRC/src/bus.rs` `run` | Boots the runtime on the state volume, opens the Ward-Beck port, attaches the MQTT twin and voice reassembly, then loops: tick, flush writes, publish what changed, restate state and panel, `apk_plugin_runner::tick()`. |
| Bus out | `SRC/src/bus.rs` `Publisher` | Builds every retained `trunk` document from the runtime, diffs it against what was last sent, erases what left, and sends events newer than the last sequence number sent. |
| Views | `SRC/src/views.rs` `ViewPublisher` | The old GET-only routes as retained `trunk/View/…` documents (status, report, regions, phone book, bandwidth, captures and each capture analysed, presets, productions, trend history, each frame's tap strip), diffed and sent every `views_ms`. Also `globe_message` and `lights`, which the replay records. |
| Readback | `SRC/src/bus.rs` `run` | Subscribes to its own retained families; an empty payload on a document it still holds (somebody else erased it) makes `Publisher::forget` / `ViewPublisher::forget` drop it, so the next pass says it again. |
| Replay | `SRC/src/simulate.rs`, `SRC/src/bin/apk-trunk_caster-simulate.rs` | The old `trunk-caster simulate`: days of simulated time on a scratch copy, one file of status + globe frames per day. A binary, not a verb. |
| Bus in | `SRC/src/command.rs` | `parse_command` (contract) → one of 21 verbs → the same `Runtime` method the HTTP route called → `trunk::result`. |
| Ported runtime | `SRC/src/{runtime,routing,crosspoints,wb,voices,discover,protocol,frame,bookings,relay,trends,recorder,users,analyzer,snmp,util}.rs` | Trunk-Caster's own logic, from the imported `INTERCOM.Caster/SRC/RUST-RUNTIME` (retired there, ROAD-3453). Edited only where it touched the removed edges (pages, WebSocket, file-drop interface, `walkdir`). |
| Ported model | `SRC/src/sdk/{types,labels,sites,voice,wardbeck,folders}.rs` | The Trunk-Caster SDK's structs. The caster's state is still these structs, and the contract's documents carry their field names. |
| MQTT link | `SRC/src/sdk/mqtt.rs` | The old `Link` interface (`start`, `publish`, `drain`, `stats`) on rumqttc, using the contract's `trunk_sim/…` topics and `broker_auth`. |
| Data | `SRC/data/protocols.json`, `SRC/data/seed/` → `build.rs` → `SRC/src/seed.rs` | The protocol table (aliases → id, name, family). The manuals (`KNOWN PROTOCOLS/`) and starting configuration are baked into the binary and laid onto the volume at boot: manuals are always rewritten, operator files only when absent. |
| Panel | `SRC/gui/manifest.json`, `SRC/gui/trunk_caster/trunk_caster.json` | One panel for the caster (`device_path` `Caster/+`). Frames have none, because there are hundreds. |
| Container | `Docker/docker-compose.yml` | `extends: plugin-host`, profile `intercom`, volume `apk-audio-trunk-state` at `/var/lib/apkaudio/trunk` (created 1000-owned in the engine Dockerfile). |

## What did not come across

- **Pages, WebSocket, HTTP API:** these are now the `trunk` documents and the 21 verbs. The
  Intercom soft apps draw them.
- **File-drop interface** (`TRUNK-CASTER-INTERFACE/*.json` → `.reply.json`, panel seeks): replaced
  by `outgoing/command`.
- **GET-only views** (`/api/report` markdown, `/api/captures` list, `/api/analyze`, `/api/taps`,
  `/api/bandwidth`, `/api/phonebook`, `/api/regions`, the status and globe telemetry): not on the
  bus yet. `capture_start`/`capture_stop` still write captures to the volume.
- **`simulate` (headless multi-day replay) and `compose`** (which generated the sim services):
  not ported.
