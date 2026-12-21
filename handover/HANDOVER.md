# Handover: DragonFruit plugins for Creality Halot Sky + Peopoly Phenom Noir

## Goal

Slice resin prints for two printers in **DragonFruit** (open-source resin slicer from the Open Resin Alliance) and send the sliced job **directly from the slicer to the printer over the local network**, with no vendor slicer in the loop.

| Printer | File format needed | Network | Status in DragonFruit today |
|---|---|---|---|
| Creality **Halot Sky** | `.cxdlp` (Creality Box format) | Wi‑Fi (2.4 GHz only), WebSocket on TCP 18188 | Not supported. No cxdlp encoder, no Halot network plugin |
| Peopoly **Phenom Noir** | `.ctb` (ChiTu; firmware v2.11+) | Ethernet only, legacy ChiTu "Network sending" protocol | Not supported. DragonFruit already writes `.ctb`, but the CTB version may not be compatible. No legacy ChiTu network plugin |

Repo: https://github.com/Open-Resin-Alliance/DragonFruit
Docs: https://dragonfruit-slicer.com/docs/ (plugin framework: https://dragonfruit-slicer.com/docs/dev/plugins-framework/)

## What DragonFruit is (verify against the current repo; it moves fast)

- Next.js + React frontend, Rust slicing engine (`rust/dragonfruit-slicing-engine/`), Tauri desktop runtime (`src-tauri/`). three.js / react-three-fiber viewer.
- Licence: AGPL-3.0-or-later for the main repo. Plugins are MIT, licensed separately.
- Beta software, under heavy development (v0.3.x as of Dec 2026).
- **Plugin system:**
  - *Simple plugins*: data only (printer presets, material templates, assets), declared through `printerPresets` in `dragonfruit-plugin.json` (required: `id`, `name`, `version`).
  - *Complex plugins*: `plugins/<vendor>/pluginDefinition.ts` default-exports a `ComplexPluginDefinition` with a `capabilities` block. Capabilities include:
    - `networkOperations`: `network/networkHandlers.ts` exporting `handlePluginNetworkOperation`
    - `uploadWithProgress`: `network/index.ts` exporting `uploadPrintJobWithProgress`
    - monitoring adapters
    - `slicerEncoder`: native Rust encoder for a new file format
    - `fileType`: import
  - Files must match the declared capabilities, or registry generation fails.
  - Pre-PR checks: `npm run generate:plugin-registry`, `npm run check:plugin-allowlist`, `npm run check:generated-plugin-registry`, `npm run build`, `cargo check --manifest-path src-tauri/Cargo.toml`.
  - **Sideloaded `.dfplugin` tier** (PR #901): signed, optionally encrypted package run as a separate process. Supports encoders, network ops and file import, plus a `dragonfruit-plugin-sdk` crate (MIT OR Apache-2.0). This lets the user run the plugins privately without upstream merging them.
  - **Network-only formats** (PR #1019, v0.3.3): a format can declare it only goes to the printer over the network.
- **Existing plugins to copy patterns from:** `df-plugin-elegoo` (Rust, MIT; SDCP network for Elegoo), the `plugins/ctb` submodule, and the community `ElMougo/df-plugin-sdcp-v1` (issue #986). Read at least one network plugin end to end before writing code.

## Deliverables

1. **`df-plugin-creality-halot`**: cxdlp encoder, Halot network operations (status, upload with progress, start/pause/stop print), Halot Sky printer preset.
2. **`df-plugin-chitu-legacy`** (or Peopoly-named): Phenom Noir preset, CTB compatibility fix if needed, legacy ChiTu Ethernet network operations.
3. Both buildable as sideloadable `.dfplugin` packages. Optionally upstreamable as PRs.

See `TASKS.md` for the phased plan and acceptance criteria, and `docs/` for protocol notes and references.

## Hard constraints

- **Licensing:** UVtools (cxdlp reference) is **AGPL**. Do **not** copy UVtools source into an MIT plugin. Write the encoder from a written-down format description (byte layout notes), clean-room style. Check ResinDeck's licence before reusing any of its code; otherwise use only its protocol documentation as a reference.
- **No guesses passed off as facts:** anything marked *UNVERIFIED* in `docs/` must be confirmed against a real printer or a packet capture before relying on it.
- **Safety:** the printers are physical machines with moving Z axes. Never send a start-print command in automated tests. Use a fake printer (ResinDeck's `tests/fakeprinter.py` is the model) and only run real prints manually.
- The Halot printer password (the "handshake password" set on the touchscreen) must be 1–8 characters. Don't commit real passwords or tokens.

## Before you start: ask the user

- Halot Sky **firmware version** and the cxdlp version its own Halot Box exports. Get a sample `.cxdlp` from Halot Box for byte comparison.
- Phenom Noir **firmware version** (v2.11 or later expects CTB). Get a sample `.ctb` exported by Chitubox for the Noir.
- Whether they can run **Wireshark** on the same LAN as a Chitubox → Noir network send (needed for the ChiTu protocol) and a Halot Box → Sky send (to confirm the Halot protocol on the Sky specifically).
- Their OS (DragonFruit's canonical build target is macOS universal; Windows and Linux are also documented).
- Whether they want the plugins upstreamed or kept private.
- Open an issue on DragonFruit first, asking whether Halot or legacy ChiTu support is already planned.
