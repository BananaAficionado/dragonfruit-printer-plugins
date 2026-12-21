//! The Phenom Noir's network protocol, as recorded from Chitubox 1.9.5 talking to
//! a real printer (firmware V4.4.3-h4_LCDH) and from our own read-only queries.
//!
//! Plain ASCII commands over UDP port 3000, one reply (or a short burst) each:
//!
//! - `M99999` identity, `M4002` firmware, `M4000` status, `M27` print progress
//! - `M20` file list: `Begin file list`, one `<name> <size>` each, `End file list`, `ok L:<n>`
//! - upload: `M28 <name>`, data packets each answered `ok`, `M4012 I1 T<size>`, `M29`
//!
//! A data packet is up to 1280 file bytes, the u32 LE file offset, the XOR of
//! everything before it, and `0x83`.

use std::fmt;
use std::net::{ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

pub const PORT: u16 = 3000;
pub const PACKET_BYTES: usize = 1280;
const PACKET_END: u8 = 0x83;

#[derive(Debug, Clone, PartialEq)]
pub enum NoirError {
    /// No usable answer from the printer.
    Network(String),
    /// The printer answered with an error.
    Printer(String),
}

impl fmt::Display for NoirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoirError::Network(m) | NoirError::Printer(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for NoirError {}

type Result<T> = std::result::Result<T, NoirError>;

#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Identity {
    pub mac: String,
    pub ip: String,
    pub version: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum JobState {
    Idle,
    /// `M27` answered something other than "not printing". The wording while
    /// printing has not been recorded.
    Printing { done: u64, total: u64 },
    /// The printer answers, but not about its job.
    Unknown,
}

/// Timeouts and retries, shortened in tests.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub query: Duration,
    pub query_tries: u32,
    pub packet: Duration,
    pub packet_tries: u32,
    /// Opening and closing a file touches the USB stick.
    pub file: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            query: Duration::from_millis(1500),
            query_tries: 2,
            packet: Duration::from_millis(1000),
            packet_tries: 8,
            file: Duration::from_secs(15),
        }
    }
}

pub struct Noir {
    socket: UdpSocket,
    timing: Timing,
}

fn net(e: std::io::Error) -> NoirError {
    NoirError::Network(format!("Cannot reach the printer: {e}"))
}

/// Bytes to text one to one; the printer uses a single-byte code page.
fn text(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect::<String>().trim_end_matches(['\r', '\n', '\0']).to_string()
}

pub fn encode_packet(data: &[u8], offset: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(data.len() + 6);
    p.extend_from_slice(data);
    p.extend_from_slice(&offset.to_le_bytes());
    p.push(p.iter().fold(0, |x, b| x ^ b));
    p.push(PACKET_END);
    p
}

/// `ok MAC:.. IP:.. VER:.. ID:.. NAME:..`. Newer ChiTu boards answer the same
/// broadcast with JSON; those are other printers and give `None`.
pub fn parse_identity(reply: &str) -> Option<Identity> {
    let rest = reply.strip_prefix("ok ")?;
    let (head, name) = rest.split_once(" NAME:").unwrap_or((rest, ""));
    let mut id = Identity { name: name.trim().to_string(), ..Default::default() };
    for word in head.split_whitespace() {
        match word.split_once(':') {
            Some(("MAC", v)) => id.mac = v.to_string(),
            Some(("IP", v)) => id.ip = v.to_string(),
            Some(("VER", v)) => id.version = v.to_string(),
            _ => {}
        }
    }
    (!id.mac.is_empty()).then_some(id)
}

/// The first `<a>/<b>` in a reply, after `prefix`.
fn ratio(reply: &str, prefix: &str) -> Option<(u64, u64)> {
    let tail = &reply[reply.find(prefix)? + prefix.len()..];
    let mut parts = tail.split(|c: char| !c.is_ascii_digit() && c != '/').find(|w| w.contains('/'))?.split('/');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

impl Noir {
    pub fn connect(addr: &str, timing: Timing) -> Result<Self> {
        let target = addr
            .to_socket_addrs()
            .map_err(net)?
            .find(|a| a.is_ipv4())
            .ok_or_else(|| NoirError::Network(format!("No IPv4 address for {addr}")))?;
        let socket = UdpSocket::bind("0.0.0.0:0").map_err(net)?;
        // A connected socket only receives from this printer.
        socket.connect(target).map_err(net)?;
        Ok(Self { socket, timing })
    }

    /// Discards late replies so they are not taken for the next answer.
    fn drain(&self) -> Result<()> {
        self.socket.set_nonblocking(true).map_err(net)?;
        let mut buf = [0u8; 2048];
        while self.socket.recv(&mut buf).is_ok() {}
        self.socket.set_nonblocking(false).map_err(net)
    }

    /// One datagram before `deadline`, or `None`.
    fn recv(&self, deadline: Instant) -> Result<Option<String>> {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        self.socket.set_read_timeout(Some(left)).map_err(net)?;
        let mut buf = [0u8; 2048];
        match self.socket.recv(&mut buf) {
            Ok(n) => Ok(Some(text(&buf[..n]))),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => Ok(None),
            Err(e) => Err(net(e)),
        }
    }

    fn send(&self, bytes: &[u8]) -> Result<()> {
        self.socket.send(bytes).map(|_| ()).map_err(net)
    }

    /// Sends a read-only query until a reply satisfies `accept`.
    fn query(&self, command: &str, accept: impl Fn(&str) -> bool) -> Result<String> {
        for _ in 0..self.timing.query_tries {
            self.drain()?;
            self.send(command.as_bytes())?;
            let deadline = Instant::now() + self.timing.query;
            while let Some(reply) = self.recv(deadline)? {
                if accept(&reply) {
                    return Ok(reply);
                }
            }
        }
        Err(NoirError::Network(format!("The printer did not answer {command}")))
    }

    pub fn identity(&self) -> Result<Identity> {
        let reply = self.query("M99999", |r| parse_identity(r).is_some())?;
        Ok(parse_identity(&reply).unwrap_or_default())
    }

    pub fn firmware(&self) -> Result<String> {
        self.query("M4002", |r| r.starts_with("ok V")).map(|r| r[3..].trim().to_string())
    }

    pub fn job_state(&self) -> Result<JobState> {
        // `M4000` first: it answers in every state, so silence means offline.
        let status = self.query("M4000", |r| r.starts_with("ok B:"))?;
        let progress = match self.query("M27", |r| !r.starts_with("ok")) {
            Ok(r) => r,
            Err(_) => return Ok(JobState::Unknown),
        };
        if progress.to_ascii_lowercase().contains("not printing") {
            return Ok(JobState::Idle);
        }
        if progress.starts_with("Error") {
            return Ok(JobState::Unknown);
        }
        let (done, total) = ratio(&progress, "").or_else(|| ratio(&status, "D:")).unwrap_or((0, 0));
        Ok(JobState::Printing { done, total })
    }

    pub fn list_files(&self) -> Result<Vec<FileEntry>> {
        for _ in 0..self.timing.query_tries {
            self.drain()?;
            self.send(b"M20")?;
            let mut files = Vec::new();
            let mut open = false;
            // Every packet extends the wait: a full stick takes a while to list.
            while let Some(line) = self.recv(Instant::now() + self.timing.query)? {
                if line.starts_with("Begin file list") {
                    open = true;
                    files.clear();
                } else if line.starts_with("End file list") {
                    open = false;
                } else if let Some(n) = line.strip_prefix("ok L:") {
                    // The count catches entries lost on the network.
                    if n.trim().parse() == Ok(files.len()) {
                        return Ok(files);
                    }
                    break;
                } else if open {
                    if let Some((name, size)) = line.rsplit_once(' ') {
                        files.push(FileEntry { name: name.to_string(), size: size.parse().unwrap_or(0) });
                    }
                }
            }
        }
        Err(NoirError::Network("The printer did not send a complete file list".to_string()))
    }

    /// Sends a command once and waits for `ok`; used for steps that must not repeat.
    fn step(&self, command: &str, what: &str) -> Result<String> {
        self.drain()?;
        self.send(command.as_bytes())?;
        let deadline = Instant::now() + self.timing.file;
        while let Some(reply) = self.recv(deadline)? {
            if reply.starts_with("ok") {
                return Ok(reply);
            }
            if reply.starts_with("Error") {
                return Err(NoirError::Printer(format!("The printer could not {what}: {reply}")));
            }
        }
        Err(NoirError::Network(format!("The printer did not answer when asked to {what}")))
    }

    pub fn open_file(&self, name: &str) -> Result<()> {
        self.step(&format!("M28 {name}"), "create the file").map(|_| ())
    }

    /// Sends one data packet and waits for its acknowledgement. The offset in the
    /// packet makes a resend describe the same bytes; `close_file` and the file
    /// list check the total afterwards.
    pub fn send_packet(&self, data: &[u8], offset: u32) -> Result<()> {
        let packet = encode_packet(data, offset);
        self.drain()?;
        for _ in 0..self.timing.packet_tries {
            self.send(&packet)?;
            let deadline = Instant::now() + self.timing.packet;
            while let Some(reply) = self.recv(deadline)? {
                if reply.starts_with("ok") {
                    return Ok(());
                }
                if reply.starts_with("Error") {
                    return Err(NoirError::Printer(format!("The printer stopped the transfer: {reply}")));
                }
                if let Some(wanted) = reply.strip_prefix("resend") {
                    // Reported for other ChiTu boards; not seen on a Noir.
                    if wanted.trim().parse() == Ok(offset) {
                        break;
                    }
                    return Err(NoirError::Printer(format!("The printer lost its place in the file ({reply})")));
                }
            }
        }
        Err(NoirError::Network("The printer stopped answering during the transfer".to_string()))
    }

    /// Announces the size, checks the printer agrees, and closes the file.
    pub fn close_file(&self, size: u64) -> Result<()> {
        let reply = self.step(&format!("M4012 I1 T{size}"), "check the file size")?;
        let received = ratio(&reply, "ok ").map(|(n, _)| n);
        self.step("M29", "save the file")?;
        match received {
            Some(n) if n == size => Ok(()),
            _ => Err(NoirError::Printer(format!("The printer received a different amount of data than was sent ({reply})"))),
        }
    }

    /// Best effort: closes a file after a failed transfer. The partial file stays
    /// on the stick, because deleting has not been confirmed on a Noir.
    pub fn abandon_file(&self) {
        let _ = self.send(b"M29");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_the_packet_recorded_from_chitubox() {
        // The last data packet of the recorded upload: 1083 bytes at offset 1,337,600.
        let recorded = include_bytes!("../tests/fixtures/last_packet.bin");
        let data = &recorded[..recorded.len() - 6];
        assert_eq!(encode_packet(data, 1_337_600), recorded);
    }

    #[test]
    fn parses_the_real_identity_reply() {
        let id = parse_identity("ok MAC:00:e0:4c:00:00:01 IP:192.168.1.60 VER:V1.4.1 ID:01,00,00,00,10,47,39,33 NAME:CBD").unwrap();
        assert_eq!((id.mac.as_str(), id.ip.as_str()), ("00:e0:4c:00:00:01", "192.168.1.60"));
        assert_eq!((id.version.as_str(), id.name.as_str()), ("V1.4.1", "CBD"));
        assert_eq!(parse_identity("{\"Id\":\"x\",\"Data\":{}}"), None);
        assert_eq!(parse_identity("ok N:0"), None);
    }

    #[test]
    fn finds_ratios() {
        assert_eq!(ratio("ok 1338683/1", "ok "), Some((1_338_683, 1)));
        assert_eq!(ratio("SD printing byte 50/200", ""), Some((50, 200)));
        assert_eq!(ratio("ok B:0/0 X:0.000 F:0/0 D:5/10/0 ", "D:"), Some((5, 10)));
    }
}
