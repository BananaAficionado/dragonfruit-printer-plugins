# Task plan

Work in phases. Each phase ends with something the user can test.

## Phase 0: Orientation (no printer needed)
- [ ] Clone DragonFruit and build/run the desktop app (or `localhost:3005` dev frontend).
- [ ] Read the plugin framework docs and "Contributing Complex Plugins".
- [ ] Read `df-plugin-elegoo` and `plugins/ctb` end to end: how a preset, an encoder and network ops are wired together.
- [ ] Read PR #901 (sideload `.dfplugin` + SDK) and PR #1019 (network-only formats).
- [ ] Write a short `NOTES.md` in the working repo summarising the real interfaces (they may differ from `HANDOVER.md`).

**Done when:** you can explain, with file paths, how a sliced job flows from the slicer to `uploadPrintJobWithProgress` for an existing Elegoo printer.

## Phase 1: Printer presets
- [ ] Halot Sky preset. Confirm resolution, pixel pitch, build volume and Z limits from the printer or Creality's spec sheet.
- [ ] Phenom Noir preset. Confirm the same values from Peopoly's docs or the Chitubox Noir profile (`_Phenom-Noir_all_profile`).
- [ ] Default exposure settings come from the user's existing Halot Box / Chitubox profiles, not invented values.

**Done when:** both printers appear in DragonFruit's printer library and slice previews look right (bed size, orientation, mirroring).

## Phase 2: Phenom Noir file output
- [ ] Export a `.ctb` from DragonFruit for the Noir and compare its header and version against the Chitubox-exported sample.
- [ ] If the printer rejects it ("Unknown File Format"), add a CTB version/flavour option for the Noir.
- [ ] Manual test: USB stick → Noir → small calibration print.

**Done when:** a DragonFruit-sliced file prints correctly from USB on the Noir.

## Phase 3: cxdlp encoder (Rust, clean-room)
- [ ] Write `docs/cxdlp-format.md` from public descriptions and from analysing the user's Halot Box sample: header, preview images, layer table, RLE layer encoding, footer/checksum.
- [ ] Implement the encoder as a `slicerEncoder` capability.
- [ ] Round-trip test: encode → decode with your own decoder. Also open the result in UVtools as an *external* validator; running it is fine, copying its code is not.
- [ ] Byte-level diff of header fields against the Halot Box sample.
- [ ] Manual test: USB → Halot Sky → calibration print.

**Done when:** a DragonFruit-sliced `.cxdlp` prints correctly from USB on the Sky.

## Phase 4: Halot network operations
- [ ] Implement the client from `docs/halot-protocol.md`: connect, auth token, status, upload in chunks with progress, CHECK_DATA, CANCEL_FILE, start/pause/stop.
- [ ] Build a fake Halot server for tests, covering: busy printer, wrong token, stalled upload, bad checksum.
- [ ] Wire up `networkOperations` + `uploadWithProgress` + monitoring.
- [ ] Manual test on the Sky: status → upload → user starts the print from the printer → then from the app.

**Done when:** "Slice → Send" in DragonFruit lands the file on the Sky and shows progress and status.

## Phase 5: Legacy ChiTu network (Phenom Noir)
- [ ] With the user, capture a Chitubox "Network sending" session to the Noir in Wireshark. Save the pcap.
- [ ] Decode it and write `docs/chitu-legacy-protocol.md` (confirm or correct the UNVERIFIED notes).
- [ ] Implement the client plus a fake server built from the capture.
- [ ] Manual test: upload → file appears on the Noir's USB stick → print.

**Done when:** "Slice → Send" in DragonFruit lands the file on the Noir.

## Phase 6: Packaging
- [ ] Build both as `.dfplugin` sideload packages with the SDK. Document install steps for the user.
- [ ] Optionally open upstream PRs and run the pre-PR checks listed in `HANDOVER.md`.
- [ ] README per plugin: supported firmware, known limits, how to set the Halot password, troubleshooting.
