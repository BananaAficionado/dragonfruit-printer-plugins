# Creality Halot network protocol: what is known

Sources: ResinDeck (`docs/PROTOCOL.md` is the most complete write-up; read it first), Home Assistant integrations, and a 2022 Halot One teardown. Only the HALOT-R6 is confirmed working with ResinDeck. **Halot Sky support is assumed, not proven.**

## Transport
- The printer listens on **TCP 18188**. The client makes an HTTP request and upgrades it to a **WebSocket**. Confirmed by the Halot One teardown and by several integrations.
- Messages are **JSON commands**.
- Wi‑Fi is 2.4 GHz only. The printer and computer must be on the same LAN.

## Authentication
- The user sets a "handshake password" on the touchscreen. Menu location varies by model and firmware, e.g. Settings → Network / Local Control, or Settings → Print settings → HALOT BOX.
- The password must be **1–8 characters**. Longer passwords fail with a token error, even in Halot Box.
- The client sends a **token derived from the password using DES, then Base64-encoded**. It is static for a given password. ResinDeck documents the derivation.
- At least one firmware only accepts a "short token" (ResinDeck PR #8 mentions this). Handle both forms.
- A wrong password produces `TOKEN_ERROR`.

## Commands seen
- `GET_PRINT_STATUS`: status polling (Home Assistant integrations, Halot-Mage S).
- Upload: the file is sent as **compressed 1 MiB chunks**.
- `CHECK_DATA`: checksum/verify step during upload.
- `CANCEL_FILE`: abort an upload.
- Start print, pause and stop exist. ResinDeck had confirmed start but not pause/stop at last check.
- The error "printer is still receiving another file" means an earlier upload was interrupted. The fix is to close other connections or restart the printer.

## TODO for Claude Code
- Pull the exact JSON shapes, chunk compression method, token derivation and command sequence from ResinDeck's `PROTOCOL.md`. Treat that as the spec. Check its licence before reusing code.
- Confirm on the user's Halot Sky by capturing a Halot Box → Sky send in Wireshark (WebSocket frames are unmasked automatically in Wireshark's WebSocket dissector).
- Note any Sky-specific differences in this file.

## References
- ResinDeck: https://github.com/alexandre-pansan/ResinDeck (see docs/PROTOCOL.md and tests/fakeprinter.py)
- Halot-Mage S Home Assistant bridge, with a token-capture guide: https://github.com/thenaytrix/halot-mage-s-homeassistant-mqtt
- Creality-Control (Home Assistant): https://github.com/SiloCityLabs/Creality-Control
- Halot One root/teardown: https://www.creationfactory.co/2022/01/rooting-creality-halot-one-resin-3d.html
- Browser-based upload page: https://halot.gh.danman.eu/ (source: https://github.com/danielkucera/creality-remote-control)
