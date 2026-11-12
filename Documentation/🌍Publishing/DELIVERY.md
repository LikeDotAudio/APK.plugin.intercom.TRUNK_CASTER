# Delivery of PLUGIN.TRUNK_CASTER

← [Publishing](INDEX.md) · [Repo README](../../README.md)

| | |
|---|---|
| **Image** | `apk-plugins:local`, built once for every plugin by `PODS/POD.THICK/DISCOVERY.Engine/Docker/Dockerfile` (target `plugins`). The manuals and starting configuration are inside the binary (`build.rs`), not separate image layers |
| **Binary** | `/usr/local/bin/apk-trunk_caster` |
| **State** | named volume `apk-audio-trunk-state` → `/var/lib/apkaudio/trunk`: the `TRUNK-*` folders. Delete the volume to start from the seed again |
| **Started by** | the engine's `Docker/docker-compose.yml` `include:` list, profile `intercom` (`raise = compose`) |
| **Repository** | its own GitHub repository, a submodule at `PODS/POD.THICK/PLUGINS/PLUGIN.TRUNK_CASTER` |
| **CI** | every push: `LikeDotAudio/APK.plugin.SDK` `plugin-ci.yml` — fails standalone until an SDK publish carries the `trunk` contract (0.4.0) |
| **Works with** | PLUGIN.TRUNK_SIM, which hosts the frames over Ward-Beck and the MQTT twin, and the Intercom soft apps, which read the `trunk` documents |

Build and start it on this node:

```sh
docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' --profile build build
COMPOSE_PROFILES=intercom docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' up -d
```

Port 7879 must be free when it starts. If something else holds it, the caster logs
`Ward-Beck port not opened` and runs without the wire, and `detail` says `Ward-Beck (off)`.

## Delivered 2026-11-11 – 2026-11-12

From this repository's own commits (the commit message is the record):

- pin sdk-v2.4 (ROAD-3731: contracts 2.4.0 published) (`36d4b9c`)
- ROAD-3731: error/warn prints go through apk_plugin_runner::elog! (8 lines) so they reach System/Log/<token>/<level> (`2d3f062`)
- ROAD-3757: refresh the seed's RTS simulator from INTERCOM.Caster (rts_sim package) (`2219deb`)
- ROAD-3757: split routing.rs into routing/{planner,connect,tests}.rs (`3c6b0f0`)
- ROAD-3757: split sdk/types.rs into one file per family under sdk/types/ (`4af39ba`)
- ROAD-3757: spread impl Runtime over runtime/, one file per part (`0a42672`)

## Releases
- **Released `2.0.0`, tag `v2.0.0`** (2026-11-01, ROAD-3452, the owner's V2) — on `sdk-v2.0` (contracts 2.0.0); every manifest says 2.0.0; GitHub release `v2.0.0`.
