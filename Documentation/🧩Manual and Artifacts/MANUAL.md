# PLUGIN.TRUNK_CASTER operator manual

← [Manual and Artifacts](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

This manual is in ASD-STE100 Simplified Technical English.

## Purpose

This plugin runs the intercom caster of the bench. It holds the frames, trunks, connections and bookings. It publishes them on the bus and accepts commands.

## Before you start

- The broker must run on the node.
- TCP port 7879 must be free.
- The state volume `apk-audio-trunk-state` holds the data.

WARNING: Port 7879 listens on all interfaces. Use it only on a trusted network.

## Start the plugin

1. Open a terminal in the APK.audio monorepo.
2. Start the container:

```sh
COMPOSE_PROFILES=intercom docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' up -d trunk_caster
```

3. Subscribe to `APK.audio/System/Protocols/trunk/#`.

## Screen description

The caster presents one panel. The Intercom softapps draw the frames and the connections.

![Shipped caster panel template](../%F0%9F%93%B8Shots/panel.png)

The picture shows the shipped template with no caster. The Touch Panel Builder draws it.

## Send a command

1. Subscribe to `APK.audio/System/Protocols/trunk/incoming/result`.
2. Publish one command to `…/trunk/outgoing/command`. Do not retain it.
3. Read the answer: `done`, `refused` or `error`.

The verbs are in the contract crate (`TRUNK.md` in `APK.contracts`). Examples are `connect`, `release`, `book` and `fader`.

## Replay a period

1. Run the replay program on a copy of the state:

```sh
apk-trunk_caster-simulate --days 7 --every 1800 --out <folder>
```

2. Read one file for each day.

## Troubleshooting

| Problem | Cause | Action |
|---|---|---|
| A retained command does nothing | Retained commands are ignored | Publish without retain |
| A config key stops the start | The key is unknown or wrong | Read the message and correct `config.ini` |
| A document returns after you clear it | The caster says it again | Stop the caster before you clear it |
| A simulator is rejected with `only via ward-beck` | The MQTT copy did not arrive | Check the broker |
| A connection is denied | No trunk or port is free | Read `reason` in the result |

## Limits

- The caster has no web page and no HTTP API.
- The frames have no panel, because there are hundreds.

*Part of APK.audio. MIT Licence.*
