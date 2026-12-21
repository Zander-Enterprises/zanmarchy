# rook

Rook, the on-device assistant: a Tauri 2 app (Rust backend, Svelte + TypeScript frontend).
Local models first; Claude and Codex are optional and signed in with the user's own
subscriptions.

`security/` is the Security Protocol: baseline audit, scanning and detection, response,
and the local security AI.

`app/` is the app and `verify` is its one check command. To build and run it, see
[`docs/LOCAL-DEV.md`](../docs/LOCAL-DEV.md).

`design/` is the design handoff the app's look is built from; see
[`design/README.md`](design/README.md).
