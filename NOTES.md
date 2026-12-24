# DragonFruit printer plugins: working notes

Goal: slice in DragonFruit for the Creality Halot Sky and the Peopoly Phenom Noir and
send jobs over the LAN, as **sideloaded `.dfplugin` packages** (no changes to the slicer).

Layout:
- `handover/`: the package from the earlier session (plans and protocol notes)
- `reference/DragonFruit`: shallow clone of `dev` (read-only reference)
- `reference/ResinDeck`: shallow clone (MIT; Halot protocol reference)

## Printers

| | Halot Sky | Phenom Noir |
|---|---|---|
| Firmware | V2.238.2 | V4.4.3h4_LCDH / 3840x2160 / F2.11 |
| Board / format | Creality, `.cxdlp` (v4 expected) | ChiTu, `.ctb` (F2.11 = CTB only) |
| LAN | Wi-Fi 2.4 GHz, WebSocket TCP 18188 | Ethernet, legacy ChiTu protocol, UDP 3000 |
| IP | 192.168.1.50 | 192.168.1.60 |
| Open TCP ports | 22, 18188 | none of 21/22/23/80/443/3000/8080/18188 |

2026-12-17: an earlier subnet scan found neither (printers were still off). Once on:
- **Sky confirmed:** WebSocket upgrade on 18188 works (server header `SSL Echo Server`,
  plain `ws://`), and `VERSION_CHECK` → `{"version":"1"}`, the same as ResinDeck's HALOT-R6.
  Wi-Fi latency is high and jumpy (ping 177–1182 ms): use generous timeouts.
- **Noir:** pings fine over Ethernet but has no open TCP port in that list, consistent
  with a UDP protocol. Nothing sent to it; wait for the Wireshark capture.

## DragonFruit sideload tier (verified against `dev`, 2026-12-17)

- Docs: `docs/dev/plugins-sideloaded.md`, `docs/dev/plugins-sdk/*.md`, ADR-0047.
- Needs DragonFruit dev build **v0.3.2+**. Stable v0.2.3 does not have it.
- User enables sideloading under Settings → Plugins (advanced switch), then imports the package.
- Package = ZIP of `dfplugin.json` (plaintext manifest), `signature.ed25519`, `payload.bin`
  (sealed `payload.zip` holding `bin/<platform>/<exe>`). Packer example:
  `rust/dragonfruit-plugin-package/examples/pack.rs`.
- Plugin = separate process using `rust/dragonfruit-plugin-sdk` (MIT OR Apache-2.0,
  protocol v2). Length-prefixed frames on stdio, layer data through a shared ring.
  Examples: `echo_encoder.rs`, `full_plugin.rs`.
- Manifest declares `formats`, `printerPresets`, `materialTemplates`, `materialSettings`,
  and a `network` block that registers a network mode (`networkSupport` slug on the preset).
- Network ops (`docs/dev/plugins-sdk/network.md`): `connect`, `discover`, `status`,
  `start`, `pause`, `resume`, `cancel`, … with fixed reply keys.
- Upload: host drives `begin` / `chunk` / `end`; the plugin reads the sliced file from
  `sourcePath` itself and reports `received`.

### Gap: no printer password field
Network requests carry `host` but no credential, and the app source has no
password/access-code field for network modes. The Halot token needs the
handshake password. Options:
1. Plugin reads it from its own config file (works today, clunky).
2. Ask maintainers for a generic per-printer secret field (a good Discord question).

## Halot protocol (from ResinDeck `docs/PROTOCOL.md`, MIT, tested on HALOT-R6 only)

- `ws://<ip>:18188`, JSON text frames, all values strings. `VERSION_CHECK` needs no token.
- Token: PKCS#7-pad password to 8 bytes, DES-CBC with key `a85e9d68`, zero IV, first 8 bytes,
  optionally + `AC 47 B0 02 88 15 6E 5C` when password > 4 chars; Base64. Try both.
- Status: `GET_PRINT_STATUS` → `printStatus` (`PRINT_GENERAL` idle … `TOKEN_ERROR`).
- Upload: `START_FILE` (key = signed LE int32 of the file's last 4 bytes, hex) →
  1 MiB chunks, qCompress'd if `compress` is true (4-byte BE length + zlib) →
  `START_DATA` acks → `CHECK_DATA` (`checkstate` 1 accepted on R6). Abort: `CANCEL_FILE`.
- Job control: `START_PRINT` (filename), `PRINT_PAUSE` (toggles), `PRINT_STOP`.
- Sky on firmware V2.238.2 is unconfirmed: verify with a read-only `VERSION_CHECK` first.

## Progress: Halot plugin (`plugins/creality-halot`), 2026-12-17

- Network side done: token (matches ResinDeck's test vectors), WebSocket client,
  DragonFruit ops (connect/discover/status/upload/start/pause/resume/cancel).
- 26 tests: unit, fake printer (`tests/support/fake_halot.rs`), and the built binary
  driven over the SDK stdio protocol (hello → ready → network → shutdown).
- Real Sky: `connect` via `cargo run --example probe -- 192.168.1.50` works; status
  waits on the password in `~/Library/Application Support/dragonfruit-creality-halot/printers.json`.
- Host sends 512 KiB upload chunks; the plugin buffers them into the printer's 1 MiB frames.
- `start` prints the file uploaded last in this session (Halot is filename-based; the
  panel sends `plateId`). Upload `end` returns `plateId: 1`.
- Not done then: `.cxdlp` encoder (now done, see "Halot Sky file format"), all-platform packaging. `pack` needs Windows,
  macOS (universal) and Linux binaries in one package, so cross-compiling is needed.
- Not yet checked on the real Sky: upload, `CHECK_DATA` value, start/pause/stop replies.

## Demo in DragonFruit 0.3.3 (2026-12-18)

- Installed `/Applications/DragonFruit.app` 0.3.3 (notarized, Developer ID MHNF3GA2MM).
- `cargo run --example pack_local` builds a macOS-only `.dfplugin` (the host only runs
  `bin/<its platform>/`). Imported via Settings → Plugins → sideloading; publisher
  fingerprint `122298ed…`. "Creality → Halot Sky" appears in the printer library and the
  profile gets the "Creality Halot (LAN)" network mode. Plugin process spawns fine.
- **Blocked by macOS Local Network privacy (macOS 26.5.2):** connects from DragonFruit's
  plugin process (and from freshly built cargo binaries) fail with `EHOSTUNREACH` while
  `nc` and Apple's python reach 192.168.1.50:18188. DragonFruit's Info.plist has no
  `NSLocalNetworkUsageDescription`. The user must allow DragonFruit under System Settings →
  Privacy & Security → Local Network. Worth reporting upstream if no prompt appears.
  After the user allowed it: connection test → "192.168.1.50 · Online · Finished"; the
  printer monitor polls live status ("Finished", "No active print") and shows the plugin's
  webcam message. Added `platesList` (session upload as plate 1) after the monitor showed
  "unknown operation: platesList"; rebuilt package not yet re-imported.
- DragonFruit has no Peopoly presets (library: Anycubic, Concepts3D, ELEGOO, ORA,
  UniFormation, Generic Machine). The Noir plugin should ship a preset using `.ctb`
  (built-in CTB plugin) plus a legacy ChiTu network mode.
- Sample `~/Downloads/HammeredRing_ID18.5_T1.6_D8_smooth.cxdlp` (10.3 MB, the file the Sky
  printed): magic `CXSW3DV2`, printer name `CL-89`, then 3840 / 2400 as **big-endian** u16
  followed by zeros, which does not match ResinDeck's little-endian v4 header. Needs a
  proper look before writing the encoder (possibly exported by Lychee, not Halot Box).

## Noir capture setup (2026-12-22)

- Use Chitubox Basic **1.9.5** (Intel, runs under Rosetta): pre-V2, so the most likely to
  have the Noir profile and legacy network sending (not confirmed yet).
  Official file: https://download.chitubox.com/17839/v1.9.5/CHITUBOX_V1.9.5.dmg
  The server runs a browser anti-bot check, so the user downloads it by hand.
- Installed 2026-12-22 (sha256 24bfcfe5…2cc9; Developer ID Shenzhen CBD Technology
  HVAMW62TDK, notarized). Needs no account. Has a Phenom Noir profile and shows
  "Network Sending" after slicing. Profile: 3840x2160, 293.76x165.24x400 mm, LCD_mirror,
  exports .ctb/.cbddlp (`Resources/resource/machine/Peopoly_Phenom_Noir.cfg`).
- Test model: `captures/tiny_block.stl` (10x10x1 mm, 21 layers when sliced).
- Chitubox controls can't be clicked in the background; UI work needs full-screen control.
- Noir is routed via en7. Capture filter: `host 192.168.1.60 or udp port 3000` (the
  second half catches broadcast discovery). Captures go in `captures/` (gitignored).

## Licensing

- ResinDeck is MIT: its protocol notes and code may be reused with attribution.
- UVtools is AGPL: do not copy. ResinDeck's `core/formats/cxdlp.cpp` (MIT) is a usable
  reference for the `.cxdlpv4` layout; confirm against a Halot Box sample file.

## Safety

Never send `START_PRINT` (or any ChiTu print-start) from automated tests. Only read-only
commands against the real printers until the user is at the machine.

## Noir protocol: confirmed 2026-12-22

Source: `captures/noir-send.pcap` (Chitubox 1.9.5) plus our own read-only queries.
UDP port 3000, plain ASCII commands without a line ending; replies end `\r\n` (some `\n`/none).

| Command | Reply | Seen in |
|---|---|---|
| `M99999` (broadcast or unicast) | `ok MAC:.. IP:.. VER:V1.4.1 ID:01,00,00,00,10,47,39,33 NAME:CBD` | both |
| `M4001` (settings) | `ok X:0.011430 Y:0.011430 Z:0.001250 E:0.001340 T:0/0/0/400/1 U:'windows-1252' B:1` | both |
| `M4002` (firmware) | `ok V4.4.3-h4_LCDH` | ours |
| `M4000` (status) | `ok B:0/0 X:0.000 Y:0.000 Z:0.000 F:0/0 D:0/0/0 ` (idle) | ours |
| `M27` (print progress) | `Error:It's not printing now!` (idle) | ours |
| `M20` (file list) | `Begin file list`, `End file list`, `ok L:0` as separate packets | both |

- Chitubox prefixes some commands with a counter: `0aM20`. Meaning not confirmed.
- `U:'windows-1252'` is probably the filename encoding (not confirmed).
- Our M20 read `ok N:0` first: possibly a late reply to an earlier command. Match replies carefully.
- First send failed before any file data: Chitubox showed "Error,please insert memory!" (no
  usable USB stick; file list empty). It waited ~2 min before M4001/M20; reason unknown.
- Chitubox also had two TCP listeners open during the send; nothing connected to them.

### Noir upload: confirmed 2026-12-22 (`captures/noir-upload-ok.pcap`)

The first (failed) capture was overwritten by this one; its findings are in the table above.

1. `M28 <filename>` -> `ok N:0`
2. Data packets, each acknowledged with `ok\r\n` before the next: 1280 bytes of file (last one
   shorter) + u32 LE file offset + XOR of all preceding bytes (data and offset) + `0x83`.
   Checked on all 1046 packets: trailer and offsets match, total 1,338,683 bytes.
3. `M4012 I1 T<size>` -> `ok <size>/1`
4. `M29` -> `Done saving file!\r\n// <filename>` then `ok N:0`
5. Chitubox then sent `M4001` and `M20`; the new file was listed with the right size.

- Speed: 1.34 MB in ~6.3 s (~210 KB/s), so 100 MB would take ~8 min.
- No errors or resends were recorded, so the retry behaviour is unknown.
- Chitubox sent `_tiny_block.cbddlp`, NOT .ctb. Peopoly says F2.11 prints CTB only, so do
  not print that file. Printing from .ctb is not verified.
- Print start (reported elsewhere as M6030), pause and stop were NOT recorded.

## Noir plugin (`plugins/peopoly-noir`), built 2026-12-22

- 21 tests pass (fake Noir; one test reproduces a recorded packet byte for byte).
- Read-only check on the real Noir through the plugin code passed: discover, connect,
  status (Idle), file list (empty: the stick has no .ctb files).
- Job control is refused on purpose (commands not recorded).
- Guesses to verify: mirrorX true (from Chitubox's LCD_mirror);
  M27 wording while printing; resend behaviour; M28 error wording without a stick.
- **Uploaded from DragonFruit 0.3.3 to the real Noir (2026-12-22):** discovery, connection
  test (Online, Idle) and Slice & Upload worked. A 435-layer ring arrived as `Body1.ctb`,
  2,005,157 bytes, and the plugin's size check passed. The user then opened it on the
  printer's print screen, so firmware F2.11 accepts CTB V2. Not printed yet.
- That run used 0.1.0, whose upload dialog stayed on "Processing". After `upload` ends,
  DragonFruit polls `platesList` with `jobName` until the reply has `metadataReady: true`
  (and `matchedPlate`), for up to 10 minutes; `network.md` does not mention it. Fixed in
  0.1.1 of both plugins and covered by tests, not yet tried in the app.
- Installing a package makes DragonFruit reload after a short countdown, which discards
  unsaved scene changes. Save first.
- `reference/ctb-plugin`: shallow clone of df-plugin-ctb (MIT); offers V2-V5 and encrypted V3-V5.

## Halot Sky file format (`.cxdlp`, `CXSW3DV2`), decoded 2026-12-22

Worked out from bytes of one file (Lychee export, 454 layers) that the Sky had printed.
`plugins/creality-halot/src/cxdlp.rs` rewrites that file byte for byte
(`cargo run --release --example verify_sample -- <file>`). It is **not** the `.cxdlpv4`
layout in ResinDeck. No UVtools code was used. Everything is big-endian.

| Part | Content |
|---|---|
| Start | u32 length + `CXSW3DV2\0`, u16 version 2, u32 length + `CL-89\0` |
| Size | u16 layers, u16 width 3840, u16 height 2400, 64 zero bytes |
| Thumbnails | 116x116, 290x290, 290x290 RGB565, each followed by CR LF |
| Text | bed width, bed depth, layer height (`192.00`, `120.00`, `0.050`): u32 byte length + UTF-16 |
| Settings | 11 x u16: `3 1 30 6 7 1 7 1 1 255 255` in the sample |
| Areas | u32 per layer: pixels in its largest connected region, diagonals joined; then CR LF |
| Each layer | the same u32 area, u32 line count, 6-byte lines, CR LF |
| Line | 13-bit first row, 13-bit last row (inclusive), 14-bit column, u8 gray |
| End | u32 length + `CXSW3DV2\0`, then i32 checksum: XOR of all earlier bytes, each sign-extended |

- Lines run by column, then by row. A change of gray starts a new line.
- Settings read as: exposure s, wait before cure s, bottom exposure s, bottom layers, bottom
  lift mm, bottom lift mm/s, lift mm, lift mm/s, retract mm/s, bottom light, light.
  **This order is inferred from plausible values, not confirmed.** Bottom and normal lift are
  equal in the sample, so the plugin writes one value to both.
- Whole seconds only: the plugin refuses fractions instead of rounding exposure.
- Not mirrored: the two different rings in the sample appear in the layers as seen from above.
  Row 0 is the back of the plate, as in DragonFruit's default.
- After a print the Sky reports empty settings in `GET_PRINT_STATUS`, so it cannot confirm them.
- Host details: preview layers count from 1, and layers arrive through a shared-memory file
  named in `DF_PLUGIN_RING`.
- Status: 0.2.2 sliced a supported ring in DragonFruit 0.3.3 (435 layers, 3.3 s). The file has the
  expected settings and checksum, no swapped layers, and DragonFruit's layer preview reads it.
  Uploading it from DragonFruit (12.4 MB, under 15 s) passed the Sky's `CHECK_DATA`, the dialog went
  straight to "Ready to print", and the Sky stayed idle. **Not yet printed.** The Sky's screen showed 3 s
  normal but **40 s** initial exposure, though the file holds 30 and no 40 anywhere in its settings.
  Those are the Sky's own values, not the file's (see "Printer pictures and the Sky's 40 s"). (An earlier version of
  this note said the upload arrived as `Body1.cxdlp`. It did not: see "File names and releases".)
- Found 2026-12-22 in DragonFruit 0.3.3: its encoder list freezes at the first slice. Installing
  the plugin after that gives `unsupported output format: .cxdlp`, and the progress window stays
  at 0% instead of showing the error. Quitting and reopening the app fixes it (documented
  in DragonFruit's `docs/dev/plugins-sdk/encoders.md`).
- Worth reporting upstream: with 3DAA smoothing, layers reach a sideloaded encoder in the order its
  threads finish them, though `encoders.md` says "Layers arrive in index order, once each". 0.2.2
  accepts any order. Also, after a failed slice the progress window stays open and Cancel does nothing.

## Printer pictures and the Sky's 40 s (2026-12-24)

- Halot 0.2.3 and Noir 0.1.2 add original drawings as printer pictures. Installed in DragonFruit
  0.3.3: both show on the printer cards after **Update Printer** (existing profiles do not change
  until then). No other profile field changed.
- Restoring an autosaved scene uses up the autosave. Installing a second plugin straight after
  loses the scene unless it is saved, so save a copy first.
- Chitubox 1.9.5's profiles for the Halot One, One Plus and Lite default to 3 s normal and 40 s
  bottom exposure, the same pair the Sky showed for our 3 s / 30 s file. This suggests the Sky
  shows its own defaults.
- **Confirmed on the Sky (2026-12-24):** a file with a different value in every settings slot
  (`4 2 25 5 9 3 8 1 6 255 255`) also showed 3 s and 40 s. The screen's exposure does not come from
  the file. So these readings neither confirm nor disprove the inferred order of the settings.
  Not known: whether a print follows the screen or the file, and where the Sky keeps its values.

## File names and releases (2026-12-24)

- DragonFruit's `upload` sends the job's name in `path` **without an extension**; `sourcePath` is a
  temporary `dragonfruit-slice-<nanoseconds>.<ext>`. Halot versions before 0.3.0 only accepted a
  `path` ending in `.cxdlp`, so the Sky got the temporary name. The test sent an extension, which
  hid it. Fixed in 0.3.0; not yet sent to the real Sky. The Noir plugin was always right.
- The job's name is the plate's name, else the first visible model's. Plugins never get the scene's name.
- How others ship: Open Resin Alliance plugins (`df-plugin-*`) and the third-party ones on GitHub are
  source built into DragonFruit, with no releases. No other `.dfplugin` download was found. The SDK
  says a package must hold a Windows, a universal macOS and a Linux (musl) program.
- `.github/workflows/build.yml` tests and builds those three. To release: raise the versions, push, then
  `gh run download <run> --dir <folder>`, arrange as `<folder>/{windows,macos,linux}/<program>` for each
  plugin, run `cargo run --example pack_local -- <folder>`, and attach the result to a GitHub pre-release.
  Signing happens on the owner's computer. Losing `.signing-seed` means users must remove the
  plugin before they can update, so keep a private backup.
