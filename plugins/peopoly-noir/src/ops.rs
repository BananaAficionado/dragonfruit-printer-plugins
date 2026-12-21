//! DragonFruit network operations mapped onto the Noir's protocol. Operation names
//! and reply keys follow `docs/dev/plugins-sdk/network.md` in the DragonFruit
//! repository.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::client::{parse_identity, FileEntry, JobState, Noir, NoirError, Timing, PACKET_BYTES, PORT};

type Reply = (u16, Value);

/// An upload with no activity for this long was abandoned by the host.
const UPLOAD_IDLE: Duration = Duration::from_secs(120);
/// First four bytes of CTB files (v2/v3, v4/v5, encrypted), little-endian.
const CTB_MAGICS: [u32; 3] = [0x12FD_0086, 0x12FD_0106, 0x12FD_0107];

const NOT_REMOTE: &str =
    "Not supported over the network yet. Use the Phenom Noir's own screen to start, pause or stop prints.";

struct Upload {
    id: String,
    noir: Noir,
    host: String,
    file: File,
    filename: String,
    size: u64,
    /// File bytes the printer has acknowledged.
    sent: u64,
    /// Bytes read but not yet enough for a full packet.
    buffer: Vec<u8>,
    touched: Instant,
}

pub struct NoirOps {
    timing: Timing,
    /// One at a time: the host serializes requests anyway.
    upload: Mutex<Option<Upload>>,
    /// Name each printer's last verified upload was saved under.
    last_file: Mutex<HashMap<String, String>>,
    next_id: Mutex<u64>,
}

impl Default for NoirOps {
    fn default() -> Self {
        Self::new(Timing::default())
    }
}

fn err(status: u16, message: impl Into<String>) -> Reply {
    (status, json!({ "error": message.into() }))
}

fn noir_err(e: NoirError) -> Reply {
    err(502, e.to_string())
}

fn get_str<'a>(req: &'a Value, key: &str) -> Option<&'a str> {
    req.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn split_host(raw: &str) -> (String, Option<u16>) {
    let bare = raw.split_once("://").map_or(raw, |(_, r)| r).split('/').next().unwrap_or("");
    match bare.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().ok()),
        None => (bare.to_string(), None),
    }
}

/// `(name, host:port)`. 80 and 8080 are the panel's defaults for other printers.
fn target(req: &Value) -> Option<(String, String)> {
    let (name, port) = split_host(get_str(req, "host").or_else(|| get_str(req, "ipAddress"))?);
    let given = req.get("port").and_then(|p| p.as_u64().or_else(|| p.as_str()?.parse().ok()));
    let port = port
        .or(given.and_then(|p| u16::try_from(p).ok()))
        .filter(|p| !matches!(p, 0 | 80 | 8080))
        .unwrap_or(PORT);
    (!name.is_empty()).then(|| (name.clone(), format!("{name}:{port}")))
}

/// A name the printer can take: ASCII, no spaces (the file list is space-separated),
/// at most 60 characters, ending in `.ctb`.
fn safe_name(raw: &str) -> String {
    let base = Path::new(raw).file_name().and_then(|n| n.to_str()).unwrap_or("");
    let stem = if base.to_ascii_lowercase().ends_with(".ctb") { &base[..base.len() - 4] } else { base };
    let stem: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .take(56)
        .collect();
    let stem = stem.trim_matches('.');
    format!("{}.ctb", if stem.is_empty() { "dragonfruit" } else { stem })
}

/// Keeps files already on the stick: `part.ctb`, `part_2.ctb`, ...
fn unused_name(name: &str, files: &[FileEntry]) -> String {
    let taken: HashSet<String> = files.iter().map(|f| f.name.to_ascii_lowercase()).collect();
    let stem = name.trim_end_matches(".ctb");
    std::iter::once(name.to_string())
        .chain((2..).map(|n| format!("{stem}_{n}.ctb")))
        .find(|n| !taken.contains(&n.to_ascii_lowercase()))
        .unwrap()
}

/// Printable files in listing order; a plate id is the position, from 1.
fn plates(files: &[FileEntry]) -> Vec<&FileEntry> {
    files.iter().filter(|f| !f.name.starts_with('.') && f.name.to_ascii_lowercase().ends_with(".ctb")).collect()
}

fn state_text(state: JobState) -> &'static str {
    match state {
        JobState::Idle => "Idle",
        JobState::Printing { .. } => "Printing",
        JobState::Unknown => "Connected",
    }
}

impl NoirOps {
    pub fn new(timing: Timing) -> Self {
        Self { timing, upload: Mutex::new(None), last_file: Mutex::default(), next_id: Mutex::new(1) }
    }

    fn open(&self, addr: &str) -> Result<Noir, Reply> {
        Noir::connect(addr, self.timing).map_err(noir_err)
    }

    pub fn handle(&self, req: &Value) -> Reply {
        let op = get_str(req, "operation").unwrap_or("").trim_matches('/');
        match op {
            "connect" => self.connect(req),
            "discover" => self.discover(req),
            "status" => self.status(req),
            "upload" => self.upload(req),
            "platesList" => self.plates_list(req),
            "start" | "pause" | "resume" | "cancel" | "emergencyStop" | "deletePlate" => err(501, NOT_REMOTE),
            "webcamInfo" => (200, json!({ "available": false, "message": "The Phenom Noir has no webcam." })),
            "materials" => (200, json!({ "materials": [] })),
            other => err(404, format!("unknown operation: {other}")),
        }
    }

    /// Progress of an upload to this printer. While one runs, nothing else is sent:
    /// how the printer treats other commands in the middle of a file is unknown.
    fn receiving(&self, host: &str) -> Option<f64> {
        let mut slot = self.upload.lock().unwrap();
        if slot.as_ref().is_some_and(|u| u.touched.elapsed() > UPLOAD_IDLE) {
            slot.take().unwrap().noir.abandon_file();
        }
        slot.as_ref().filter(|u| u.host == host).map(|u| u.sent as f64 / u.size as f64 * 100.0)
    }

    fn connect(&self, req: &Value) -> Reply {
        let Some((name, addr)) = target(req) else { return err(400, "connect needs host") };
        if self.receiving(&name).is_some() {
            return (200, json!({ "connected": true, "ipAddress": name, "printerName": "Phenom Noir",
                                 "printerModel": "Phenom Noir", "statusText": "Receiving a file" }));
        }
        let result = self.open(&addr).and_then(|noir| {
            noir.identity().map_err(noir_err)?;
            let firmware = noir.firmware().unwrap_or_default();
            let state = noir.job_state().map_err(noir_err)?;
            Ok((200, json!({
                "connected": true,
                "ipAddress": name,
                "printerName": "Phenom Noir",
                "printerModel": "Phenom Noir",
                "statusText": state_text(state),
                "firmwareVersion": firmware,
            })))
        });
        result.unwrap_or_else(|r| r)
    }

    fn status(&self, req: &Value) -> Reply {
        let Some((name, addr)) = target(req) else { return err(400, "status needs host") };
        if self.receiving(&name).is_some() {
            return (200, json!({ "connected": true, "stateText": "Receiving a file",
                                 "isPrinting": false, "isPaused": false }));
        }
        let state = self.open(&addr).and_then(|n| n.job_state().map_err(noir_err));
        let Ok(state) = state else {
            return (200, json!({ "connected": false, "stateText": "Offline" }));
        };
        let mut body = json!({
            "connected": true,
            "stateText": state_text(state),
            "isPrinting": matches!(state, JobState::Printing { .. }),
            "isPaused": false,
        });
        if let JobState::Printing { done, total } = state {
            if total > 0 {
                let pct = (done as f64 / total as f64 * 100.0).clamp(0.0, 100.0);
                body["progressPct"] = json!((pct * 10.0).round() / 10.0);
            }
        }
        (200, body)
    }

    fn plates_list(&self, req: &Value) -> Reply {
        let Some((name, addr)) = target(req) else { return err(400, "platesList needs host") };
        if self.receiving(&name).is_some() {
            return err(409, "The printer is receiving a file.");
        }
        match self.open(&addr).and_then(|n| n.list_files().map_err(noir_err)) {
            Ok(files) => {
                let plates: Vec<Value> = plates(&files)
                    .iter()
                    .enumerate()
                    .map(|(i, f)| json!({ "plateId": i + 1, "path": f.name }))
                    .collect();
                let mut body = json!({ "plates": plates });
                // After an upload DragonFruit polls this with the job's name until
                // `metadataReady`. `upload` has already checked the saved file, so it
                // is ready as soon as it is listed.
                if get_str(req, "jobName").is_some() {
                    let sent = self.last_file.lock().unwrap().get(&name).cloned();
                    let matched = plates.iter().find(|p| p["path"].as_str() == sent.as_deref());
                    body["metadataReady"] = json!(matched.is_some());
                    body["matchedPlate"] = matched.cloned().unwrap_or(Value::Null);
                }
                (200, body)
            }
            Err(r) => r,
        }
    }

    // --- upload --------------------------------------------------------------

    fn upload(&self, req: &Value) -> Reply {
        match get_str(req, "phase").unwrap_or("") {
            "begin" => self.upload_begin(req).unwrap_or_else(|r| r),
            "chunk" => self.upload_chunk(req),
            "end" => self.upload_end(req),
            "cancel" => {
                let mut slot = self.upload.lock().unwrap();
                if slot.as_ref().is_some_and(|u| Some(u.id.as_str()) == get_str(req, "uploadId")) {
                    slot.take().unwrap().noir.abandon_file();
                }
                (200, json!({ "ok": true }))
            }
            other => err(400, format!("unknown upload phase: {other}")),
        }
    }

    fn upload_begin(&self, req: &Value) -> Result<Reply, Reply> {
        let (host, addr) = target(req).ok_or_else(|| err(400, "upload needs host"))?;
        let source = get_str(req, "sourcePath").ok_or_else(|| err(400, "upload begin needs sourcePath"))?;

        let read = |e: std::io::Error| err(400, format!("Cannot read the sliced file: {e}"));
        let mut file = File::open(source).map_err(read)?;
        let size = file.metadata().map_err(read)?.len();
        let mut magic = [0u8; 4];
        file.read_exact(&mut magic).map_err(read)?;
        if !CTB_MAGICS.contains(&u32::from_le_bytes(magic)) {
            return Err(err(400, "The Phenom Noir prints .ctb files only, and this is not one. Check the printer's output format."));
        }
        if size > u64::from(u32::MAX) {
            return Err(err(400, "The sliced file is over 4 GB, more than the printer's protocol can carry."));
        }

        let mut slot = self.upload.lock().unwrap();
        // A new upload replaces an abandoned one.
        if let Some(old) = slot.take() {
            old.noir.abandon_file();
        }

        let noir = self.open(&addr)?;
        match noir.job_state().map_err(noir_err)? {
            JobState::Idle => {}
            JobState::Printing { .. } => return Err(err(409, "The printer is printing. Send the file when it has finished.")),
            JobState::Unknown => return Err(err(409, "Could not confirm that the printer is idle, so nothing was sent.")),
        }
        let files = noir.list_files().map_err(noir_err)?;
        let filename = unused_name(&safe_name(get_str(req, "path").unwrap_or(source)), &files);
        noir.open_file(&filename)
            .map_err(|e| err(502, format!("{e}. Check that a USB stick is in the printer and has free space.")))?;

        let id = {
            let mut n = self.next_id.lock().unwrap();
            *n += 1;
            format!("noir-upload-{}", *n - 1)
        };
        let reply = json!({ "uploadId": id, "totalBytes": size, "filename": filename });
        *slot = Some(Upload {
            id, noir, host, file, filename, size, sent: 0,
            buffer: Vec::new(),
            touched: Instant::now(),
        });
        Ok((200, reply))
    }

    fn upload_chunk(&self, req: &Value) -> Reply {
        let offset = req.get("offset").and_then(Value::as_u64).unwrap_or(0);
        let length = req.get("length").and_then(Value::as_u64).unwrap_or(0);
        let mut slot = self.upload.lock().unwrap();
        let Some(up) = slot.as_mut().filter(|u| Some(u.id.as_str()) == get_str(req, "uploadId")) else {
            return err(404, "unknown upload id");
        };
        let result = push_range(up, offset, length);
        up.touched = Instant::now();
        match result {
            Ok(()) => (200, json!({ "received": offset + length })),
            Err(e) => fail(slot.take().unwrap(), e),
        }
    }

    fn upload_end(&self, req: &Value) -> Reply {
        let mut slot = self.upload.lock().unwrap();
        if slot.as_ref().is_none_or(|u| Some(u.id.as_str()) != get_str(req, "uploadId")) {
            return err(404, "unknown upload id");
        }
        let mut up = slot.take().unwrap();
        let result = (|| {
            if !up.buffer.is_empty() {
                up.noir.send_packet(&up.buffer, up.sent as u32)?;
                up.sent += up.buffer.len() as u64;
            }
            if up.sent != up.size {
                return Err(NoirError::Printer(format!("Only {} of {} bytes were sent", up.sent, up.size)));
            }
            up.noir.close_file(up.size)?;
            // The printer's own listing is the final word on what it saved.
            let files = up.noir.list_files()?;
            let list = plates(&files);
            match list.iter().position(|f| f.name.eq_ignore_ascii_case(&up.filename)) {
                Some(i) if list[i].size == up.size => Ok(i + 1),
                Some(i) => Err(NoirError::Printer(format!(
                    "The printer saved {} bytes instead of {}", list[i].size, up.size))),
                None => Err(NoirError::Printer("The file is missing from the printer's list".to_string())),
            }
        })();
        match result {
            Ok(plate) => {
                self.last_file.lock().unwrap().insert(up.host.clone(), up.filename.clone());
                (200, json!({ "ok": true, "plateId": plate, "filename": up.filename }))
            }
            Err(e) => fail(up, e),
        }
    }

    // --- discovery -----------------------------------------------------------

    fn discover(&self, req: &Value) -> Reply {
        let wait = Duration::from_millis(
            req.get("probeTimeoutMs").and_then(Value::as_u64).unwrap_or(1200).clamp(200, 5000));
        let list = |key: &str| -> Vec<String> {
            req.get(key).and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default()
        };
        let mut targets = Vec::new();
        if get_str(req, "scanScope") == Some("subnet") {
            // One broadcast reaches every printer, so there are no batches.
            targets.push(format!("255.255.255.255:{PORT}"));
            if let Some(ip) = local_ipv4() {
                let o = ip.octets();
                targets.push(format!("{}.{}.{}.255:{PORT}", o[0], o[1], o[2]));
            }
        } else {
            targets.extend(list("localHostnames").iter().map(String::as_str).chain(get_str(req, "host")).map(|h| {
                let (name, port) = split_host(h);
                format!("{name}:{}", port.unwrap_or(PORT))
            }));
        }
        // A broadcast would reach a printer in the middle of a transfer.
        let busy = self.upload.lock().unwrap().as_ref().is_some_and(|u| u.touched.elapsed() <= UPLOAD_IDLE);
        let found = if busy || targets.is_empty() { Ok(Vec::new()) } else { find(&targets, wait) };
        let exclude = list("excludeHosts");
        match found {
            Ok(ips) => {
                let devices: Vec<Value> = ips.iter().filter(|(ip, _)| !exclude.contains(ip)).map(|(ip, name)| json!({
                    "ipAddress": ip,
                    // The board does not report the printer model, only its own name.
                    "printerName": "Phenom Noir / ChiTu printer",
                    "printerModel": name,
                    "statusText": "Found",
                })).collect();
                (200, json!({ "devices": devices, "done": true }))
            }
            Err(e) => err(500, format!("Searching the network failed: {e}")),
        }
    }
}

fn fail(up: Upload, e: NoirError) -> Reply {
    up.noir.abandon_file();
    err(502, format!("{e}. Do not print \"{}\": it may be incomplete. Delete it from the USB stick.", up.filename))
}

/// Reads `[offset, offset+length)` and sends every full packet.
fn push_range(up: &mut Upload, offset: u64, length: u64) -> Result<(), NoirError> {
    let io = |e: std::io::Error| NoirError::Printer(format!("Reading the sliced file failed: {e}"));
    if offset != up.sent + up.buffer.len() as u64 || offset.saturating_add(length) > up.size {
        return Err(NoirError::Printer("DragonFruit asked for an unexpected part of the file".to_string()));
    }
    let start = up.buffer.len();
    up.buffer.resize(start + length as usize, 0);
    up.file.seek(SeekFrom::Start(offset)).map_err(io)?;
    up.file.read_exact(&mut up.buffer[start..]).map_err(io)?;
    let full = up.buffer.len() / PACKET_BYTES * PACKET_BYTES;
    for packet in up.buffer[..full].chunks(PACKET_BYTES) {
        up.noir.send_packet(packet, up.sent as u32)?;
        up.sent += packet.len() as u64;
    }
    up.buffer.drain(..full);
    Ok(())
}

/// Sends the identity query to every target and collects `(ip, board name)`.
fn find(targets: &[String], wait: Duration) -> std::io::Result<Vec<(String, String)>> {
    let socket = UdpSocket::bind("0.0.0.0:0")?;
    socket.set_broadcast(true)?;
    let mut last = Ok(());
    let mut sent = 0;
    for t in targets {
        match socket.send_to(b"M99999", t.as_str()) {
            Ok(_) => sent += 1,
            Err(e) => last = Err(e),
        }
    }
    if sent == 0 {
        // Names that do not resolve are normal for the hostname pass.
        return if targets.iter().any(|t| t.contains(".255:")) { last.map(|_| Vec::new()) } else { Ok(Vec::new()) };
    }
    let deadline = Instant::now() + wait;
    let mut found: Vec<(String, String)> = Vec::new();
    let mut buf = [0u8; 2048];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(found);
        }
        socket.set_read_timeout(Some(left))?;
        let Ok((n, from)) = socket.recv_from(&mut buf) else { continue };
        if let Some(id) = parse_identity(&String::from_utf8_lossy(&buf[..n])) {
            let ip = from.ip().to_string();
            if !found.iter().any(|(f, _)| *f == ip) {
                found.push((ip, id.name));
            }
        }
    }
}

fn local_ipv4() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.255.255.255:1").ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_default_ports_become_the_noir_port() {
        let t = |v: Value| target(&v).unwrap().1;
        assert_eq!(t(json!({ "ipAddress": "192.168.1.60", "port": 80 })), "192.168.1.60:3000");
        assert_eq!(t(json!({ "host": "http://192.168.1.60:8080/" })), "192.168.1.60:3000");
        assert_eq!(t(json!({ "host": "127.0.0.1:40001" })), "127.0.0.1:40001");
    }

    #[test]
    fn names_are_safe_and_do_not_replace_files() {
        assert_eq!(safe_name("/tmp/My part (v2).CTB"), "My_part__v2_.ctb");
        assert_eq!(safe_name("ring"), "ring.ctb");
        assert_eq!(safe_name("ünïcode é.ctb"), "_n_code__.ctb");
        assert_eq!(safe_name(".ctb"), "dragonfruit.ctb");
        assert!(safe_name(&"x".repeat(300)).len() <= 60);
        let files = ["part.ctb", "PART_2.ctb"].map(|n| FileEntry { name: n.into(), size: 1 });
        assert_eq!(unused_name("part.ctb", &files), "part_3.ctb");
        assert_eq!(unused_name("other.ctb", &files), "other.ctb");
    }
}
