> **Superseded.** The protocol has since been recorded and confirmed; see "Noir protocol" in [NOTES.md](../../NOTES.md).

# Legacy ChiTu Ethernet "Network sending" (Peopoly Phenom Noir)

## Known
- The Phenom Noir uses a **ChiTu mainboard**. It has **Ethernet, no Wi‑Fi**. Peopoly support says the network port is for transferring files from a PC to the printer's USB stick.
- Firmware v2.11 (July 2020) prints **CTB only**. Peopoly recommended **Chitubox 1.6.4.3 beta** at the time. Older firmware printed CBDDLP.
- Chitubox sends to it with **Network sending**: after slicing, pick the printer from the list and the file is transferred. The printer then offers to print.
- The USB stick must stay in the printer; files are stored on it.
- Lychee's network support only covers newer ChiTu Wi‑Fi printers, so it probably won't work with the Noir.

## UNVERIFIED (community reports for other ChiTu boards; must be confirmed by packet capture)
- ChiTu boards commonly use **UDP port 3000** with G-code/M-code style text commands. Elegoo Saturn owners reported UDP 3000 open, carrying mostly standard G-code.
- The usual reported pattern for file transfer on older boards: open the file with something like `M28 <filename>`, send binary chunks with an offset and checksum, close with `M29`, start the print with something like `M6030 '<filename>'`, list files with `M20`. **Treat every one of these as a hypothesis.**
- Do **not** confuse this with newer ChiTu/Elegoo **SDCP** (`M99999` UDP discovery, then MQTT or WebSocket). The Noir almost certainly predates SDCP.

## Plan
1. The user runs Wireshark on the same LAN (filter `ip.addr == <noir_ip>`) while Chitubox does a Network send of a small file.
2. Save the pcap. Decode the discovery, file-open, chunk format (header, offset, checksum), close, and print-start steps.
3. Rewrite this file with the confirmed protocol, then build a fake server from the capture for tests.

## References
- Chitu network printing guide: https://shop.chitusystems.com/knowledge-base/network-printing/
- Peopoly forum (Phenom network): https://forum.peopoly.net/t/does-the-new-peopoly-phenom-have-wifi/4238
- OctoPrint-Chituboard (lists Phenom Noir; shows ChiTu serial commands): https://github.com/rudetrooper/Octoprint-Chituboard
- cassini (newer ChiTu SDCP, for contrast): https://github.com/vvuk/cassini
- mslicer remote printing (Rust, SDCP, for contrast): https://www.mintlify.com/connorslade/mslicer/features/remote-printing
