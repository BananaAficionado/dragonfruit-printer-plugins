# Creality Halot plugin for DragonFruit

A sideloaded DragonFruit plugin that sends sliced jobs to Creality Halot resin
printers over the local network and shows their status. No Halot Box needed.

**Status: early work in progress. It cannot slice for the Halot yet:** the `.cxdlp`
encoder is not written. Network operations are done and tested against a fake
printer. Against a real Halot Sky (firmware V2.238.2) only connection and status have
been checked; uploading and job control have not. The package includes a Halot Sky preset.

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
