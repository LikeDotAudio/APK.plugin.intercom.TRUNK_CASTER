# APK:plugin:TRUNK_CASTER

**Documentation:** [Manual](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/MANUAL.md) · [Contracts](Documentation/%F0%9F%A4%9DStandards%20and%20Protocols/CONTRACTS.md) · [Character](Documentation/%F0%9F%8F%9BPhilosophy/CHARACTER.md) · [Development ideas](Documentation/%F0%9F%92%A1Notes%20and%20Ideas/DEVELOPMENT-IDEAS.md)

Trunk-Caster's caster on the APK plugin SDK (ROAD-3440). It advertises a frame of user ports and
casters for every protocol found in its manuals. It routes any-to-any intercom calls over trunks
between casters, directly or via up to three hops, and keeps the crosspoints, bookings, port
labels, gains, GPIO and the local relay. All of it is published as the `trunk` contract
(`contracts/TRUNK.md`). Real frames and the simulators (PLUGIN.TRUNK_SIM) connect on the
Ward-Beck TCP port, and every line is sent twice for double validation: once down that port and
once as its MQTT twin.

**Wiki:** [Documentation/README.md](Documentation/README.md) — principles, architecture, delivery.

| | |
|---|---|
| **Recipe** | `Docker/docker-compose.yml` — no Dockerfile: it runs a binary from the shared plugin image built by `PODS/POD.THICK/DISCOVERY.Engine/Docker/Dockerfile`, extending `plugin-host` in `DISCOVERY.Engine/Docker/plugin-base.yml` |
| **Source** | `SRC/` — crate `apkaudio-trunk_caster`, a member of the `DISCOVERY.Engine/SRC` workspace (as `members/PLUGIN.TRUNK_CASTER`); bin `apk-trunk_caster` (`main!(token = "trunk_caster", run = [run_trunk_caster_agent], panels = [trunk_caster])`). The caster's logic is the Trunk-Caster runtime's, ported from the imported `INTERCOM.Caster/SRC/RUST-RUNTIME` (retired there, ROAD-3453). A second bin, `apk-trunk_caster-simulate`, is the old `trunk-caster simulate`: a headless multi-day replay into day files |
| **Container** | `Plugin-TRUNK_CASTER`, command `apk-trunk_caster`; state on the named volume `apk-audio-trunk-state` at `/var/lib/apkaudio/trunk` |
| **Profile** | `intercom` (`raise = compose`) |
| **Network** | host — the Ward-Beck port `0.0.0.0:7879` (`wb_bind`, `wb_port`) |
| **Capability** | none (`cap_drop: ALL` from the base); 7879 is above 1024 |
| **Talks to** | the broker; frames and simulators on TCP 7879 |
| **Bus token** | `trunk_caster` for the runner's own leaves and the caster panel. The documents it serves are the `trunk` family (`serves = trunk`) |
| **CI** | `.github/workflows/ci.yml` → `LikeDotAudio/APK.plugin.SDK` `plugin-ci.yml@sdk-v0.9` (cargo test + clippy alone, api shape, compose config). Until an SDK publish carries `trunk` (contract 0.4.0), standalone CI cannot build. In the monorepo it builds through the engine's `[patch]` |

## On the bus

Every topic is under `APK.audio/System/Protocols/`. Payload shapes are in `contracts/TRUNK.md`.

| Topic | Retained | What |
|---|---|---|
| `trunk/Frame/{frame}` | yes, at most once per `publish_ms` (1 s) pass when any of it changed | **one document per frame** (contracts 0.8.0, ROAD-3467) `{wire_version, frame, device?, trunks{}, connections{}, crosspoints?}`: `device` = the frame's advertisement (protocol, site, casters free or trunked to a peer frame, port names and 6/8/16 labels, live ports, last connection; no `endpoint`, no `seconds_since_last_connection`; `advertised_at` moves only when the device did); `trunks` = every trunk whose `a_frame` it is (capacity, connections, end gains); `connections` = every call whose `from_frame` it is (who, from/to frame and port, `direct`/`via`, hops, lease and park state); `crosspoints` = its closed crosspoints (`U<nn>`/`C<n>`) whole, with `seq`/`at` moving only when the set did. Erased when the frame has nothing left |
| `trunk/Device/Frame/{frame}`, `trunk/Trunk/{trunk}`, `trunk/Connection/{id}`, `trunk/Crosspoint/{frame}` | — | the 0.7.0 per-thing documents, no longer written: whatever an older caster left is erased once on connect (the readback below finds it held by nobody) |
| `trunk/Booking/{id}`, `trunk/Site/{slug}`, `trunk/Relay/{matrix}/{port}` | yes | bookings, the sites of `TRUNK-GLOBAL/sites.json`, relay bindings |
| `trunk/View/{Status,Report,Regions,PhoneBook,Bandwidth,Captures,Presets,Productions,Globe}` | yes, sent only on change every `views_ms` (5 s) | the old runtime's GET-only views (`src/views.rs`): status, the run report (`{"markdown"}`), every site's local time and load, the phone book, voice bandwidth, the capture list, the fader's event presets, each production's counters, the trunk trend history. Shapes in `contracts/TRUNK.md` (Views) |
| `trunk/View/Taps/{frame}`, `trunk/View/Capture/{id}` | yes, as above | one frame's tap strip (the gain on each closed crosspoint); one capture analysed (summary and hour / half-hour / quarter-hour buckets, no samples) |
| `trunk/Event/{Crosspoint,Gpio,Label,Gain,Relay}` | no | what happened, once, in sequence order. Nothing old is sent at boot |
| `trunk/outgoing/command` → `trunk/incoming/result` | no | the 21 verbs that replaced the old runtime's POST routes. A retained command is ignored |
| `trunk_sim/{protocol}/Frames/line` | no | the MQTT twins of the Ward-Beck lines, caster → sim, ONE batch per protocol `{"lines": {"<frame>": [...]}}` (contracts 0.7.0), each frame's lines in TCP order: sent once the oldest line has waited `batch_ms` (100 ms) or at `batch_max` (200) entries; the last partial batch always goes |
| `trunk_sim/{protocol}/Frames/ack`, `…/Frame/{frame}/ack` (0.6.0, one release), `…/reject`, `…/voice1`, `…/voice5` | no | read: acknowledgements (a batch per protocol `{"acks": {"<frame>": [...]}}`, or a 0.6.0 per-frame `{"acks": [...]}`, counted per line onto its frame) and rejections are counted per remote frame, and voice chunks are reassembled |
| `trunk_caster/Device/Caster/{site}/{field}` | no, restated every `restate_s` | the caster's own panel (`Gui/Panels/trunk_caster-Caster-<site>`) |
| `trunk_caster/incoming/state`, `detail`, `api`, `selftest*` | runner's | `listening`; `detail` gives protocols → frames, trunks, connections, crosspoints, remote frames, Ward-Beck, MQTT twin, clock |

A thing that leaves is erased with a zero-length retained payload. On each pass (`publish_ms`,
1 s) a document is compared with what was last sent, and only changes go out: a check-in or a tick
that changes nothing publishes nothing. With the fader paused the caster publishes **nothing**
between passes (measured 2026-10-31: 0 caster messages in 10 s; the ~31/s on the bus then are the
simulators' panel leaves, restated so their panels do not expire).

**The readback.** A retained document lives on the broker, not in the caster: if another client
clears one (`mosquitto_pub -r -n`, a fixture cleanup), the caster would go on believing it had said
it. So it subscribes to its own retained families (`Frame/+`, `Booking/+`, `Site/+`, `Relay/+/+`,
`View/#`, and the 0.7.0 `Device/Frame/+`, `Trunk/+`, `Connection/+`, `Crosspoint/+` so an older
caster's leftovers are replayed, held by nobody and erased); when one of them is emptied while the
caster still holds the document, the next pass says it again. Its own erasures arrive too and find
nothing held. A new broker session (ConnAck) resends everything.

### The views

`trunk::view_topic` / `view_item_topic` (contracts 0.5.0) build them, and `contracts/TRUNK.md`
gives every shape. Each is retained, sent only when it changed (every `views_ms`), and a keyed one
(a frame's tap strip, a capture) is erased when its key goes.

## A replay, headless

`apk-trunk_caster-simulate` runs the caster flat out for days of simulated time on a scratch copy
of its folders and writes one file per day of status + globe frames, for a replay to play back.
It touches nothing on the bus; a verb would hold the live caster for minutes.

```sh
apk-trunk_caster-simulate --days 7 --every 1800 --out /tmp/replay
# --root DIR (default: the state volume, else the baked seed) --first-day N --tick-ms MS --fader FILE
```

## The simulation is off by default

The seed's `TRUNK-SIMULATOR/fader.json` has `"running": false`. Run with the Trunk-Caster demo
fader (speed 60×, 600 calls per minute), the caster put **about 2,700 messages a second** on the
broker in a measured run on 2026-10-31. That is every trunk, connection and crosspoint document
changing at simulated speed, and the bus's `mqtt-store` records all of it. Start the load
deliberately:

```sh
mosquitto_pub -t APK.audio/System/Protocols/trunk/outgoing/command \
  -m '{"id":"go","verb":"fader_quick","args":{"running":true,"speed":1}}'
```

The fader is the operator's file on the volume, so a volume made by an older image keeps its own
`running`.

## Run, test

```sh
cd PODS/POD.THICK/DISCOVERY.Engine/SRC
cargo test -p apkaudio-trunk_caster          # 55: routing, crosspoints, trends, labels, voice, commands, publisher, readback, views, simulate, WB loopback
cargo clippy -p apkaudio-trunk_caster --no-deps --all-targets -- -D warnings
mosquitto_pub -t APK.audio/System/Protocols/trunk/outgoing/command \
  -m '{"id":"1","verb":"connect","args":{"who":"Me","from":"auckland-02","to":"san-francisco-02"}}'
mosquitto_sub -t APK.audio/System/Protocols/trunk/incoming/result -v
```

Self test over the bus: publish `engaged` (retained) to `trunk_caster/outgoing/selftest`, then
`all` to `trunk_caster/outgoing/selftest_run`. At `Own` depth it checks the config, the mailbox,
the protocol table, the seed and the contract topics. At `Device` depth it checks that the state
volume can be written.

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*

<!-- wiki:smoke -->
**Smoke test** — ✅ PASS 2/2 since 2026-10-31 13:54 EDT — [results](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md)
<!-- /wiki:smoke -->
