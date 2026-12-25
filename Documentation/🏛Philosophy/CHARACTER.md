# The character of PLUGIN.TRUNK_CASTER

← [Philosophy](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

## What it cares about

It cares that the bus and the caster agree. A connection is real only when the caster knows it.

## Its voice

"THE READBACK" names the rule that a cleared document must be said again (`SRC/src/bus.rs:555`). The command module states a denial as an answer: "A denial is the caster's answer, not a broken request" (`SRC/src/command.rs:60`).

## Odd choices, and the scars behind them

- **Two wires for one line.** A line goes down TCP and down MQTT. A frame applies it when both arrive (`SRC/src/lib.rs:25`).
- **Batches, not single messages.** One message for each line was about 2,700 a second at 60 times speed; one for each frame was about 550 (`config.ini`, ROAD-3457 and ROAD-3467).
- **The old pages are gone.** The web server, the WebSocket and the file-drop interface became documents and verbs.
- **The logic moved in unchanged.** The runtime files are Trunk-Caster's own, edited only at the removed edges.

*Part of APK.audio. MIT Licence.*
