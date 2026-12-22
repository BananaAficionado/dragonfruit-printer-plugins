# DragonFruit printer plugins

Community plugins that let [DragonFruit](https://github.com/Open-Resin-Alliance/DragonFruit)
send resin prints straight to two printers over the local network. They are sideloaded
`.dfplugin` packages, so the slicer itself is not modified. Not affiliated with the Open
Resin Alliance, Creality or Peopoly.

| | [Peopoly Phenom Noir](plugins/peopoly-noir/README.md) | [Creality Halot Sky](plugins/creality-halot/README.md) |
|---|---|---|
| Printer preset | Yes | Yes |
| Find, connect, status | Works on a real printer | Works on a real printer |
| Slice in DragonFruit | Yes, `.ctb` (opens on the printer, not printed yet) | New, `.cxdlp`: matches a known-good file, accepted by the printer, not printed yet |
| Send files | Works on a real printer | Tested on a fake printer only |
| Start, pause, stop | Not supported: use the printer's screen | Tested on a fake printer only |

**This is early software for machines with moving parts and UV light.** Check every file
on the printer's screen before printing, and don't rely on DragonFruit's Emergency Stop.

## Build and install

Needs DragonFruit 0.3.3 or later, Rust and git.

```bash
./setup.sh
cd plugins/peopoly-noir      # or plugins/creality-halot
cargo test
cargo build --release && cargo run --example pack_local
```

This writes a `.dfplugin` for the computer you built it on. In DragonFruit, **save your
scene first** (installing reloads the app), then open Settings → Plugins, turn on
sideloading and choose the file. On macOS, also allow DragonFruit under System Settings →
Privacy & Security → Local Network, or it cannot reach the printer.

## More

- [NOTES.md](NOTES.md): working notes, including the Phenom Noir's network protocol
- [handover/](handover/HANDOVER.md): the original plan

Written with AI assistance (Claude), and tested on the author's own printers.

## Licence

MIT. The Halot protocol work builds on
[ResinDeck](https://github.com/alexandre-pansan/ResinDeck) (MIT); its licence is in
[plugins/creality-halot/LICENSE-ResinDeck](plugins/creality-halot/LICENSE-ResinDeck).
