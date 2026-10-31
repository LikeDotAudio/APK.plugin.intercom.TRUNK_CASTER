# Principles PLUGIN.TRUNK_CASTER keeps

Each rule is pointed at the code that keeps it; where the code bends one, it says so. Ecosystem
rules live in the root: [Doctrine](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Doctrine/readme.Doctrine.md),
[Dockers](../../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Dockers/readme.Dockers.md).

← [Philosophy](INDEX.md) · [Repo README](../../README.md)

| Principle | Kept by |
|---|---|
| **Speak by protocol, not by brand.** A frame is advertised and trunked by protocol, and a vendor is only an implementation found in the manuals (Trunk-Caster's own rule). | [`discover.rs`](../../SRC/src/discover.rs), [`protocol.rs`](../../SRC/src/protocol.rs). |
| **No hard-coded discovery lists.** The protocol table is data, and the repertoire is whatever manuals the seed carries. | [`data/protocols.json`](../../SRC/data/protocols.json), `data/seed/KNOWN PROTOCOLS/`; test `the_repertoire_comes_from_the_seed_and_the_table`. |
| **The bus is the interface.** No HTTP server, WebSocket or pages: retained documents, events and one command mailbox, all built by `apkaudio_contracts::trunk`. | [`bus.rs`](../../SRC/src/bus.rs), [`command.rs`](../../SRC/src/command.rs). |
| **Say only what changed, and erase what left.** A document is sent when it differs from the last one sent; a thing that is gone gets a zero-length retained payload. | `Publisher::pass`; test `the_publisher_sends_changes_only_and_erases_what_left`. |
| **Double validation stays.** Every line goes down TCP 7879 and as its MQTT twin; the sim applies it only when both arrive. | [`wb.rs`](../../SRC/src/wb.rs), [`sdk/mqtt.rs`](../../SRC/src/sdk/mqtt.rs); test `a_frame_checks_in_over_the_ward_beck_port`. |
| **Tunables live in `config.ini`**, and only keys a named function reads. An unknown key is refused. | [`config.ini`](../../SRC/config.ini), `Settings::from_ini`; test `a_missing_wrong_or_unknown_tunable_is_named_not_guessed`. |
| **The shared broker is not a firehose.** The demo simulation ships stopped. | `data/seed/TRUNK-SIMULATOR/fader.json` (`"running": false`); README, "The simulation is off by default". |
| **Least privilege.** No capability beyond the base's `cap_drop: ALL`; one writable volume. | [`Docker/docker-compose.yml`](../../Docker/docker-compose.yml). |
| **Builds from its own repository** — with one exception. The SDK is pinned by tag (`sdk-v0.9`), but `trunk` is not in a published SDK yet, so the plugin builds only in the monorepo until the next publish. | [`SRC/Cargo.toml`](../../SRC/Cargo.toml). |
