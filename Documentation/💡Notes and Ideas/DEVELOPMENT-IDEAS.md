# Development ideas in PLUGIN.TRUNK_CASTER

← [Notes and Ideas](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

These are directions that the code and its history show. This page holds no to-do list. Roadmap items live only in the monorepo `roadmap.htm`.

## The bus replaces the server

ROAD-3440 moved the caster on to the plugin SDK. ROAD-3453 retired the old runtime after all parts moved.

## One document for each frame

Contracts 0.8.0 folded per-trunk and per-crosspoint documents into one frame document. The caster erases the older families at start.

## Views at a slower pace

Reports and tap strips cost the most, so their pass runs every 5 seconds and sends only changes.

## History as files

The replay writes one file for each simulated day, so a person can look at a long period without the bus.

*Part of APK.audio. MIT Licence.*
