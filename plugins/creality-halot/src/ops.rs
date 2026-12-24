//! DragonFruit network operations for a declared network mode, mapped onto the
//! Halot protocol. Operation names and reply keys follow
//! `docs/dev/plugins-sdk/network.md` in the DragonFruit repository.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Map, Value};

use crate::client::{file_key, split_host, str_field, as_i64, Halot, HalotError, CHUNK_BYTES, PORT};

type Reply = (u16, Value);

/// Looks up the network password for a printer address.
pub type PasswordLookup = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

struct Upload {
    client: Halot,
    host: String,
    file: File,
    filename: String,
    key: String,
    size: u64,
    compress: bool,
    buffer: Vec<u8>,
}

pub struct HalotOps {
    passwords: PasswordLookup,
    timeout: Duration,
    /// Reply wait during uploads: the printer checks the whole file before it
    /// acknowledges the last chunk.
    upload_timeout: Duration,
    uploads: Mutex<HashMap<String, Upload>>,
    /// Last file uploaded to each printer: `start` prints it.
    last_file: Mutex<HashMap<String, String>>,
    next_id: Mutex<u64>,
}

fn err(status: u16, message: impl Into<String>) -> Reply {
    (status, json!({ "error": message.into() }))
}

fn halot_err(e: HalotError) -> Reply {
    match e {
        HalotError::WrongPassword => err(401, e.to_string()),
        _ => err(502, e.to_string()),
    }
}

fn get_str<'a>(req: &'a Value, key: &str) -> Option<&'a str> {
    req.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// The printer address from a request, as `host:port`. Ports 80 and 8080 are the
/// panel's defaults for other printers, not the Halot's, so they are replaced.
fn target(req: &Value) -> Option<(String, String)> {
    let raw = get_str(req, "host").or_else(|| get_str(req, "ipAddress"))?;
    let (name, mut port) = split_host(raw);
    if let Some(p) = req.get("port").and_then(as_i64) {
        if raw.rsplit_once(':').is_none() {
            port = p as u16;
        }
    }
    if port == 80 || port == 8080 || port == 0 {
        port = PORT;
    }
    Some((name.clone(), format!("{name}:{port}")))
}

pub fn status_reply(st: &Map<String, Value>) -> Value {
    let code = str_field(st, "printStatus");
    let layer = st.get("curSliceLayer").and_then(as_i64).unwrap_or(0);
    let total = st.get("sliceLayerCount").and_then(as_i64).unwrap_or(0);
    let progress = if total > 0 { (layer as f64 / total as f64 * 100.0).clamp(0.0, 100.0) } else { 0.0 };
    let filename = str_field(st, "filename");
    let state_text = match code.as_str() {
        "PRINT_GENERAL" => "Idle",
        "PRINT_PROCESSING" => "Printing",
        "PRINT_PAUSE" => "Paused",
        "PRINT_STOPING" | "PRINT_STOPPING" => "Stopping",
        "PRINT_STOP" => "Stopped",
        "PRINT_COMPLETING" => "Finishing",
        "PRINT_COMPLETE" | "PRINT_END" => "Finished",
        "PRINT_FAIL" => "Failed",
        _ => "Unknown",
    };
    json!({
        "connected": true,
        "stateText": state_text,
        "isPrinting": code == "PRINT_PROCESSING" || code == "PRINT_PAUSE",
        "isPaused": code == "PRINT_PAUSE",
        "finished": matches!(code.as_str(), "PRINT_COMPLETE" | "PRINT_END"),
        "progressPct": (progress * 10.0).round() / 10.0,
        "currentLayer": layer,
        "totalLayers": total,
        "jobName": if filename.is_empty() { Value::Null } else { Value::String(filename) },
        "etaSec": st.get("printRemainTime").and_then(as_i64),
        "printStatus": code,
    })
}

impl HalotOps {
    pub fn new(passwords: PasswordLookup, timeout: Duration) -> Self {
        Self {
            passwords,
            timeout,
            upload_timeout: timeout.max(Duration::from_secs(60)),
            uploads: Mutex::new(HashMap::new()),
            last_file: Mutex::new(HashMap::new()),
            next_id: Mutex::new(1),
        }
    }

    pub fn with_upload_timeout(mut self, timeout: Duration) -> Self {
        self.upload_timeout = timeout;
        self
    }

    fn open(&self, name: &str, addr: &str) -> Result<Halot, Reply> {
        let password = (self.passwords)(name);
        Halot::connect(addr, password.as_deref(), self.timeout).map_err(halot_err)
    }

    pub fn handle(&self, req: &Value) -> Reply {
        let op = get_str(req, "operation").unwrap_or("").trim_matches('/');
        match op {
            "connect" => self.connect(req),
            "discover" => self.discover(req),
            "status" => self.status(req),
            "upload" => self.upload(req),
            "start" => self.start(req),
            "pause" => self.toggle_pause(req, "PRINT_PROCESSING", "pause"),
            "resume" => self.toggle_pause(req, "PRINT_PAUSE", "resume"),
            "cancel" | "emergencyStop" => self.stop(req),
            "webcamInfo" => (200, json!({ "available": false, "message": "Halot printers have no webcam." })),
            "materials" => (200, json!({ "materials": [] })),
            "platesList" => self.plates_list(req),
            other => err(404, format!("unknown operation: {other}")),
        }
    }

    fn connect(&self, req: &Value) -> Reply {
        let Some((name, addr)) = target(req) else { return err(400, "connect needs host") };
        let mut c = match self.open(&name, &addr) {
            Ok(c) => c,
            Err(r) => return r,
        };
        let version = match c.version() {
            Ok(v) => v,
            Err(e) => return halot_err(e),
        };
        // Status needs the password; without one the printer is still reachable.
        let status_text = match c.status() {
            Ok(st) => status_reply(&st)["stateText"].as_str().unwrap_or("Unknown").to_string(),
            Err(HalotError::WrongPassword) => "Wrong network password".to_string(),
            Err(HalotError::Printer(m)) => m,
            Err(e) => return halot_err(e),
        };
        c.close();
        (200, json!({
            "connected": true,
            "ipAddress": name,
            "printerName": "Creality Halot",
            "printerModel": "HALOT",
            "statusText": status_text,
            "protocolVersion": version,
        }))
    }

    fn status(&self, req: &Value) -> Reply {
        let Some((name, addr)) = target(req) else { return err(400, "status needs host") };
        let mut c = match self.open(&name, &addr) {
            Ok(c) => c,
            Err(_) => return (200, json!({ "connected": false, "stateText": "Offline" })),
        };
        let reply = match c.status() {
            Ok(st) => (200, status_reply(&st)),
            Err(HalotError::WrongPassword) => {
                (200, json!({ "connected": true, "stateText": "Wrong network password" }))
            }
            Err(HalotError::Printer(m)) => (200, json!({ "connected": true, "stateText": m })),
            Err(_) => (200, json!({ "connected": false, "stateText": "Offline" })),
        };
        c.close();
        reply
    }

    // --- upload --------------------------------------------------------------

    fn upload(&self, req: &Value) -> Reply {
        match get_str(req, "phase").unwrap_or("") {
            "begin" => self.upload_begin(req),
            "chunk" => self.upload_chunk(req),
            "end" => self.upload_end(req),
            "cancel" => self.upload_cancel(req),
            other => err(400, format!("unknown upload phase: {other}")),
        }
    }

    fn upload_begin(&self, req: &Value) -> Reply {
        let Some((name, addr)) = target(req) else { return err(400, "upload needs host") };
        let Some(source) = get_str(req, "sourcePath") else { return err(400, "upload begin needs sourcePath") };
        let filename = safe_name(get_str(req, "path").unwrap_or(source));

        let mut file = match File::open(source) {
            Ok(f) => f,
            Err(e) => return err(400, format!("Cannot open {source}: {e}")),
        };
        let size = match file.metadata() {
            Ok(m) => m.len(),
            Err(e) => return err(500, e.to_string()),
        };
        if size < 4 {
            return err(400, "The sliced file is too small to be a Halot file");
        }
        let mut tail = [0u8; 4];
        if file.seek(SeekFrom::End(-4)).and_then(|_| file.read_exact(&mut tail)).is_err() {
            return err(500, "Could not read the end of the sliced file");
        }
        let key = file_key(tail);

        // One upload per printer: a new one replaces an abandoned one.
        let stale: Vec<String> = {
            let uploads = self.uploads.lock().unwrap();
            uploads.iter().filter(|(_, u)| u.host == name).map(|(id, _)| id.clone()).collect()
        };
        for id in stale {
            self.drop_upload(&id, true);
        }

        let mut client = match self.open(&name, &addr) {
            Ok(c) => c,
            Err(r) => return r,
        };
        client.set_reply_timeout(self.upload_timeout);
        let compress = match client.start_file(&filename, &key, size) {
            Ok(c) => c,
            Err(e) => {
                client.close();
                return halot_err(e);
            }
        };

        let id = {
            let mut n = self.next_id.lock().unwrap();
            let id = format!("halot-upload-{}", *n);
            *n += 1;
            id
        };
        self.uploads.lock().unwrap().insert(id.clone(), Upload {
            client,
            host: name,
            file,
            filename: filename.clone(),
            key,
            size,
            compress,
            buffer: Vec::with_capacity(CHUNK_BYTES),
        });
        (200, json!({ "uploadId": id, "totalBytes": size, "filename": filename }))
    }

    fn upload_chunk(&self, req: &Value) -> Reply {
        let Some(id) = get_str(req, "uploadId") else { return err(400, "upload chunk needs uploadId") };
        let offset = req.get("offset").and_then(Value::as_u64).unwrap_or(0);
        let length = req.get("length").and_then(Value::as_u64).unwrap_or(0) as usize;
        let result = {
            let mut uploads = self.uploads.lock().unwrap();
            let Some(up) = uploads.get_mut(id) else { return err(404, "unknown upload id") };
            Self::push_range(up, offset, length)
        };
        match result {
            Ok(()) => (200, json!({ "received": offset + length as u64 })),
            Err(e) => {
                self.drop_upload(id, true);
                halot_err(e)
            }
        }
    }

    /// Reads `[offset, offset+length)` into the buffer and sends every full chunk.
    fn push_range(up: &mut Upload, offset: u64, length: usize) -> Result<(), HalotError> {
        let io = |e: std::io::Error| HalotError::Printer(format!("Reading the sliced file failed: {e}"));
        if offset + length as u64 > up.size {
            return Err(HalotError::Printer("Chunk is past the end of the file".to_string()));
        }
        let start = up.buffer.len();
        up.buffer.resize(start + length, 0);
        up.file.seek(SeekFrom::Start(offset)).map_err(io)?;
        up.file.read_exact(&mut up.buffer[start..]).map_err(io)?;
        while up.buffer.len() >= CHUNK_BYTES {
            let rest = up.buffer.split_off(CHUNK_BYTES);
            up.client.send_chunk(&up.buffer, up.compress)?;
            up.buffer = rest;
        }
        Ok(())
    }

    fn upload_end(&self, req: &Value) -> Reply {
        let Some(id) = get_str(req, "uploadId") else { return err(400, "upload end needs uploadId") };
        let Some(mut up) = self.uploads.lock().unwrap().remove(id) else { return err(404, "unknown upload id") };
        let result = (|| {
            if !up.buffer.is_empty() {
                let rest = std::mem::take(&mut up.buffer);
                up.client.send_chunk(&rest, up.compress)?;
            }
            up.client.wait_check()
        })();
        match result {
            Ok(0) | Ok(1) => {
                self.last_file.lock().unwrap().insert(up.host.clone(), up.filename.clone());
                up.client.close();
                (200, json!({ "ok": true, "plateId": 1, "filename": up.filename }))
            }
            Ok(state) => {
                let _ = up.client.cancel_file(&up.filename, &up.key);
                up.client.close();
                err(502, format!("The printer rejected the uploaded file (checkstate {state})"))
            }
            Err(e) => {
                let _ = up.client.cancel_file(&up.filename, &up.key);
                up.client.close();
                halot_err(e)
            }
        }
    }

    fn upload_cancel(&self, req: &Value) -> Reply {
        let Some(id) = get_str(req, "uploadId") else { return err(400, "upload cancel needs uploadId") };
        self.drop_upload(id, true);
        (200, json!({ "ok": true }))
    }

    fn drop_upload(&self, id: &str, cancel: bool) {
        if let Some(mut up) = self.uploads.lock().unwrap().remove(id) {
            if cancel {
                let _ = up.client.cancel_file(&up.filename, &up.key);
            }
            up.client.close();
        }
    }

    /// The Halot protocol cannot list the printer's files, so the list is the file
    /// uploaded in this session (plate 1, the one `start` prints), or empty.
    fn plates_list(&self, req: &Value) -> Reply {
        let Some((name, _)) = target(req) else { return err(400, "platesList needs host") };
        let plates: Vec<Value> = self
            .last_file
            .lock()
            .unwrap()
            .get(&name)
            .map(|f| json!({ "plateId": 1, "path": f }))
            .into_iter()
            .collect();
        let mut body = json!({ "plates": plates });
        // After an upload DragonFruit polls this with the job's name until
        // `metadataReady`; `upload` only records files the printer has checked.
        if get_str(req, "jobName").is_some() {
            body["metadataReady"] = json!(!plates.is_empty());
            body["matchedPlate"] = plates.first().cloned().unwrap_or(Value::Null);
        }
        (200, body)
    }

    // --- job control ---------------------------------------------------------

    /// Opens a connection and settles the token with a status read.
    fn controlled(&self, req: &Value) -> Result<(Halot, Map<String, Value>, String), Reply> {
        let Some((name, addr)) = target(req) else { return Err(err(400, "needs host")) };
        let mut c = self.open(&name, &addr)?;
        match c.status() {
            Ok(st) => Ok((c, st, name)),
            Err(e) => {
                c.close();
                Err(halot_err(e))
            }
        }
    }

    fn start(&self, req: &Value) -> Reply {
        let (mut c, st, name) = match self.controlled(req) {
            Ok(v) => v,
            Err(r) => return r,
        };
        let code = str_field(&st, "printStatus");
        if matches!(code.as_str(), "PRINT_PROCESSING" | "PRINT_PAUSE" | "PRINT_STOPING" | "PRINT_STOPPING") {
            c.close();
            return err(409, "The printer is busy with another print.");
        }
        let filename = get_str(req, "filename")
            .map(str::to_string)
            .or_else(|| self.last_file.lock().unwrap().get(&name).cloned());
        let Some(filename) = filename else {
            c.close();
            return err(409, "No file has been sent to this printer yet in this session.");
        };
        let reply = c.command("START_PRINT", &[("filename", &filename)]);
        c.close();
        match reply {
            Ok(_) => (200, json!({ "ok": true })),
            Err(e) => halot_err(e),
        }
    }

    /// `PRINT_PAUSE` toggles, so only send it from the state it leaves.
    fn toggle_pause(&self, req: &Value, from: &str, verb: &str) -> Reply {
        let (mut c, st, _) = match self.controlled(req) {
            Ok(v) => v,
            Err(r) => return r,
        };
        if str_field(&st, "printStatus") != from {
            c.close();
            return err(409, format!("The printer is not in a state it can {verb} from."));
        }
        let reply = c.command("PRINT_PAUSE", &[]);
        c.close();
        match reply {
            Ok(_) => (200, json!({ "ok": true })),
            Err(e) => halot_err(e),
        }
    }

    fn stop(&self, req: &Value) -> Reply {
        let (mut c, _, _) = match self.controlled(req) {
            Ok(v) => v,
            Err(r) => return r,
        };
        let reply = c.command("PRINT_STOP", &[]);
        c.close();
        match reply {
            Ok(_) => (200, json!({ "ok": true })),
            Err(e) => halot_err(e),
        }
    }

    // --- discovery -----------------------------------------------------------

    fn discover(&self, req: &Value) -> Reply {
        let probe_ms = req.get("probeTimeoutMs").and_then(Value::as_u64).unwrap_or(1200).clamp(200, 5000);
        let probe = Duration::from_millis(probe_ms);

        if get_str(req, "scanScope") != Some("subnet") {
            let mut hosts: Vec<String> = req
                .get("localHostnames")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            if let Some(h) = get_str(req, "host") {
                hosts.push(h.to_string());
            }
            let devices = probe_all(&hosts, probe);
            return (200, json!({ "devices": devices, "done": true }));
        }

        let Some(local) = local_ipv4() else { return err(500, "Could not work out this computer's LAN address") };
        let o = local.octets();
        let exclude: Vec<String> = req
            .get("excludeHosts")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let all: Vec<String> = (1u8..=254)
            .map(|i| format!("{}.{}.{}.{i}", o[0], o[1], o[2]))
            .filter(|h| *h != local.to_string())
            .collect();
        let start = req.get("batchStart").and_then(Value::as_u64).unwrap_or(0) as usize;
        let size = req.get("batchSize").and_then(Value::as_u64).unwrap_or(96).clamp(1, 254) as usize;
        let end = (start + size).min(all.len());
        let batch: Vec<String> = all[start.min(end)..end]
            .iter()
            .filter(|h| !exclude.contains(h))
            .cloned()
            .collect();
        let devices = probe_all(&batch, probe);
        (200, json!({
            "devices": devices,
            "done": end >= all.len(),
            "nextBatchStart": end,
            "scannedEndpoints": end,
            "totalEndpoints": all.len(),
        }))
    }
}

/// Probes hosts in parallel: TCP 18188 open, then a `VERSION_CHECK` reply.
fn probe_all(hosts: &[String], timeout: Duration) -> Vec<Value> {
    std::thread::scope(|s| {
        let handles: Vec<_> = hosts
            .iter()
            .map(|h| s.spawn(move || probe(h, timeout).then(|| h.clone())))
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok().flatten())
            .map(|ip| {
                json!({
                    "ipAddress": split_host(&ip).0,
                    "printerName": "Creality Halot",
                    "printerModel": "HALOT",
                    "statusText": "Found",
                })
            })
            .collect()
    })
}

fn probe(host: &str, timeout: Duration) -> bool {
    let (name, port) = split_host(host);
    let Ok(ip) = name.parse::<IpAddr>() else {
        // Hostnames: let the client resolve them.
        return Halot::connect(host, None, timeout).and_then(|mut c| c.version()).is_ok();
    };
    if TcpStream::connect_timeout(&SocketAddr::new(ip, port), timeout).is_err() {
        return false;
    }
    // Wi-Fi Halots can take over a second to answer.
    Halot::connect(host, None, timeout * 3).and_then(|mut c| {
        let v = c.version();
        c.close();
        v
    }).is_ok()
}

fn local_ipv4() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("10.255.255.255:1").ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// The name shown on the printer. DragonFruit sends the job's name in `path`, without an
/// extension; `sourcePath` is only a temporary `dragonfruit-slice-<time>.cxdlp`.
fn safe_name(raw: &str) -> String {
    let base = Path::new(raw).file_name().and_then(|n| n.to_str()).unwrap_or("");
    let stem = if base.to_ascii_lowercase().ends_with(".cxdlp") { &base[..base.len() - 6] } else { base };
    let stem: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .take(56)
        .collect();
    let stem = stem.trim_matches('.');
    format!("{}.cxdlp", if stem.is_empty() { "dragonfruit" } else { stem })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_default_ports_become_the_halot_port() {
        let t = |v: Value| target(&v).unwrap().1;
        assert_eq!(t(json!({ "host": "192.168.1.50" })), "192.168.1.50:18188");
        assert_eq!(t(json!({ "ipAddress": "192.168.1.50", "port": 80 })), "192.168.1.50:18188");
        assert_eq!(t(json!({ "host": "http://192.168.1.50:8080" })), "192.168.1.50:18188");
        assert_eq!(t(json!({ "host": "127.0.0.1:40001" })), "127.0.0.1:40001");
    }

    #[test]
    fn maps_status() {
        let st: Map<String, Value> = serde_json::from_value(json!({
            "cmd": "GET_PRINT_STATUS", "printStatus": "PRINT_PROCESSING", "filename": "part.cxdlpv4",
            "curSliceLayer": "200", "sliceLayerCount": "400", "printRemainTime": "2700"
        })).unwrap();
        let r = status_reply(&st);
        assert_eq!(r["stateText"], "Printing");
        assert_eq!(r["isPrinting"], true);
        assert_eq!(r["progressPct"], 50.0);
        assert_eq!(r["etaSec"], 2700);
        assert_eq!(r["jobName"], "part.cxdlpv4");
    }
}
