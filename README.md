# DragonFruit printer plugins

Community plugins that let [DragonFruit](https://github.com/Open-Resin-Alliance/DragonFruit)
send resin prints straight to two printers over the local network. They are sideloaded
`.dfplugin` packages, so the slicer itself is not modified. Not affiliated with the Open
Resin Alliance, Creality or Peopoly.

> **Work in progress.** These are early test versions and may have bugs. Neither printer has
> printed a file made this way yet. Check every file and its exposure on the printer's own
> screen, stay with the first prints, and don't rely on DragonFruit's Emergency Stop button.

| | [Peopoly Phenom Noir](plugins/peopoly-noir/README.md) | [Creality Halot Sky](plugins/creality-halot/README.md) |
|---|---|---|
| Printer profile with picture | Yes | Yes |
| Find, connect, status | Works on a real printer | Works on a real printer |
| Slice in DragonFruit | Yes, `.ctb`: opens on the printer | Yes, `.cxdlp`: accepted by the printer |
| Send files | Works on a real printer | Works on a real printer |
| Print a file made this way | **Not tried yet** | **Not tried yet** |
| Start, pause, stop | Not supported: use the printer's screen | Tested on a fake printer only |

Other models from these makers are not supported yet. Each plugin's page lists the likely ones.

## Install

You need **DragonFruit 0.3.3 or later**. At the time of writing that is a pre-release: look for
v0.3.3 on [DragonFruit's releases page](https://github.com/Open-Resin-Alliance/DragonFruit/releases).

1. Download the `.dfplugin` file for your printer from
   [Releases](https://github.com/BananaAficionado/dragonfruit-printer-plugins/releases).
   The same file works on Windows, macOS and Linux.
2. In DragonFruit, **save your scene**. Installing a plugin reloads the app.
3. Open **Settings → Plugins**, click the package button at the top right and turn on
   sideloading. This lets DragonFruit run code its makers have not checked, so only do it
   if you are happy to trust this project.
4. Under **Import package**, click **Choose file...** and pick the download. Compare the signing key
   with the one in the release notes, then click **Install**.
5. **Quit DragonFruit and open it again** before you slice.
6. Click the printer name at the top left, then **Add printer**, and choose your printer.
7. Halot Sky only: set up the [network password](plugins/creality-halot/README.md#setting-the-network-password).

If DragonFruit cannot find the printer on macOS, allow it under System Settings → Privacy &
Security → Local Network. On Windows, your antivirus may warn about the plugin, because
its programs are not signed with a Microsoft certificate. Only the Mac version has been used with
real printers. The Windows and Linux versions pass the same automated tests.

To update, install the newer file the same way, then click **Update Printer** if it appears in the
printer window.

## Name your prints

DragonFruit names the file on the printer after the **plate**, or after the first model if the plate
has no name. It does not tell plugins the scene's name. To choose the name, click the pencil next to
"Plate 1" and type it before slicing.

## Report a problem

[Open an issue](https://github.com/BananaAficionado/dragonfruit-printer-plugins/issues) with your
printer model, its firmware version, your computer's system and what happened. Leave out network passwords.

## Build it yourself

Needs Rust and git.

```bash
./setup.sh
cd plugins/peopoly-noir      # or plugins/creality-halot
cargo test
cargo build --release && cargo run --example pack_local
```

This makes a package for your own computer's system, signed with a new key of your own. DragonFruit
refuses to replace a plugin with one signed by a different key, so remove the released version first.

## More

- [NOTES.md](NOTES.md): working notes, including the Phenom Noir's network protocol
- [handover/](handover/HANDOVER.md): the original plan

Written with AI assistance (Claude), and tested on the author's own printers.

## Licence

MIT. The Halot protocol work builds on
[ResinDeck](https://github.com/alexandre-pansan/ResinDeck) (MIT); its licence is in
[plugins/creality-halot/LICENSE-ResinDeck](plugins/creality-halot/LICENSE-ResinDeck).
