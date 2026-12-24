# Creality Halot plugin for DragonFruit

A sideloaded DragonFruit plugin that sends sliced jobs to Creality Halot resin
printers over the local network and shows their status. No Halot Box needed.

**Status: early, test with care.** On a real Halot Sky (firmware V2.238.2), slicing in
DragonFruit 0.3.3 and uploading work, and the printer's own check accepted the file. No file
from this plugin has been printed yet. **Set the exposure on the printer's screen before printing:**
the Sky showed 3 s and 40 s for two files with different exposures, so it does not show the
file's values (see "Resin settings"). Start, pause and stop have been tested on a fake
printer only.

## After installing

Save your scene, then quit and reopen DragonFruit before slicing. It only picks up new
file formats before its first slice, so otherwise slicing sticks at 0% (the log says
`unsupported output format: .cxdlp`).

## File names

The file on the printer is named after the plate, or after the first model if the plate has no name
(the pencil next to "Plate 1" sets it). Versions before 0.3.0 showed `dragonfruit-slice-` and a long number instead.
Sending the same name twice has not been tested on a real printer: it may replace the first file.

## Resin settings

The Halot Sky's files hold whole numbers only. Exposure must be whole seconds, so the
"Standard 405nm" resin DragonFruit adds (2.5 s) is refused: create a new resin with **New**,
which starts from 3 s, 30 s bottom exposure and 6 bottom layers, then tune it for yours.
Lift distance rounds up to a whole millimetre and speeds round down to a multiple of
60 mm/min. One lift setting covers every layer.

**The Sky's screen does not show the file's exposure.** A file holding 4 s normal and 25 s bottom
exposure still showed 3 s and 40 s. Assume it prints with what its screen shows, and set the
exposure there. DragonFruit's values are still written to the file, but we have not
confirmed that the printer uses any of them.

## Printers

| Printer | State |
|---|---|
| Halot Sky (CL-89) | Slicing and uploading work. Not printed yet. |
| Halot Lite (CL-89L) | Not supported yet. Best candidate: same resolution and build size, but files name the printer model and this plugin always writes `CL-89`. |
| Halot One, One Pro, One Plus, Sky Plus, Max, Ray | Not supported yet. Probably the same `.cxdlp` family. Each needs a preset, its model code and a test file. |
| Mage, Mage Pro, Play, R6, X1, Sky 2025 | Cannot be sliced for: they use `.cxdlpv4`, a different format. |

The network code is not tied to the Sky. ResinDeck tested the same protocol on a Halot R6;
no other model has been tried with this plugin.

## What it does

| DragonFruit operation | Halot command |
|---|---|
| `connect` | `VERSION_CHECK`, then `GET_PRINT_STATUS` |
| `status` | `GET_PRINT_STATUS` |
| `discover` | probes TCP 18188 and `VERSION_CHECK` on the local /24 |
| `upload` (begin/chunk/end/cancel) | `START_FILE`, 1 MiB data frames (qCompress'd when asked), `CHECK_DATA`, `CANCEL_FILE` |
| `start` | `START_PRINT` with the file uploaded last in this session |
| `pause` / `resume` | `PRINT_PAUSE`, only from the state it leaves (it toggles) |
| `cancel`, `emergencyStop` | `PRINT_STOP` |

`start` refuses when the printer is already printing, paused or stopping.

## Setting the network password

1. On the printer's touchscreen, set the network ("handshake") password:
   1 to 8 plain ASCII characters. Longer passwords fail, even in Halot Box.
2. Put it in the plugin's password file:

   | OS | File |
   |---|---|
   | macOS | `~/Library/Application Support/dragonfruit-creality-halot/printers.json` |
   | Windows | `%APPDATA%\dragonfruit-creality-halot\printers.json` |
   | Linux | `$XDG_CONFIG_HOME/dragonfruit-creality-halot/printers.json` (default `~/.config/...`) |

   ```json
   { "passwords": { "192.168.1.50": "yourpass", "*": "used-for-any-other-halot" } }
   ```

   The file is read on every request, so edits apply straight away. Set
   `DF_HALOT_CONFIG` to use a different path.

DragonFruit's network panels have no password field for plugin network modes,
which is why this lives in a file.

## Printer picture

`art/halot-sky.svg` is an original drawing, not a manufacturer image. After changing it, run
`rsvg-convert art/halot-sky.svg -o package/assets/halot-sky.png` and raise `profileVersion` in
`package/presets.json`, so existing profiles offer **Update Printer**.

## Development

```bash
cargo test                                   # unit tests + fake printer + plugin process
cargo run --example probe -- 192.168.1.50   # read-only check against a real printer
```

`tests/support/fake_halot.rs` is a fake printer on localhost. It covers a busy
printer, a wrong password, the short-token fallback, compressed and plain
uploads, a rejected checksum and a stalled upload. Automated tests never talk to
a real printer.

## Troubleshooting

- **"Wrong network password"**: the password file doesn't match the touchscreen.
- **"still receiving another file"**: an earlier upload was interrupted. Close
  Halot Box or any other app connected to the printer, or restart the printer.
- **Offline**: the Halot is 2.4 GHz Wi-Fi only and must be on the same network.

## Credits and licence

MIT. The protocol comes from [ResinDeck](https://github.com/alexandre-pansan/ResinDeck)'s
`docs/PROTOCOL.md` (MIT, © 2026 Alexandre Pansan), which builds on
[HalotMageProSharp](https://github.com/mrtska/HalotMageProSharp) (MIT). The token
test values come from ResinDeck's tests. No UVtools (AGPL) code is used.
