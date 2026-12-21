# Peopoly Phenom Noir plugin for DragonFruit

A sideloaded DragonFruit plugin that adds a Phenom Noir printer preset and sends
sliced `.ctb` files to the printer's USB stick over the local network. Slicing uses
DragonFruit's built-in CTB encoder.

**Status: early.** The protocol was recorded from Chitubox 1.9.5 and a real Phenom
Noir (firmware V4.4.3-h4_LCDH). Automated tests run against a fake printer.
Uploading from DragonFruit 0.3.3 to a real Noir works. The file
(CTB V2) also opens on the printer's print screen. Not yet verified: an actual print.

## What it does

| DragonFruit operation | Printer command |
|---|---|
| `discover` | `M99999` broadcast |
| `connect`, `status` | `M99999`, `M4002`, `M4000`, `M27` |
| `platesList` | `M20` (only `.ctb` files are shown) |
| `upload` | `M28`, data packets, `M4012`, `M29`, then `M20` to check the saved size |
| `start`, `pause`, `resume`, `cancel`, `emergencyStop`, `deletePlate` | refused: use the printer's screen |

**DragonFruit's Emergency Stop button does nothing on this printer.** Use the
printer's own screen or power switch.

Safeguards:

- Sends only when the printer confirms it is not printing.
- Sends only CTB files, and never replaces a file on the stick (`part_2.ctb`).
- Sends no other command while a file is being transferred.

A USB stick must be in the printer. Expect around 200 KB/s: about 8 minutes for 100 MB.

## CTB version

The preset writes CTB V2, the oldest version DragonFruit offers, as the safest guess
for this firmware. It has not been confirmed on a printer. It can be changed in the
printer profile.

## Development

```bash
cargo test
cargo run --example probe -- 192.168.1.60                       # read-only
cargo build --release && cargo run --example pack_local          # this computer only
```

## Licence

MIT. The protocol was worked out from recorded traffic; no other slicer's code is used.
