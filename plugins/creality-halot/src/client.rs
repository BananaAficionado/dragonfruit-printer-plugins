//! Blocking client for the Halot WebSocket protocol on TCP 18188.
//!
//! Protocol reference: ResinDeck `docs/PROTOCOL.md` (MIT), confirmed there on a
//! HALOT-R6. Commands are JSON text frames whose values are all strings; file data
//! goes in binary frames.

use std::io::{ErrorKind, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use flate2::write::ZlibEncoder;
use flate2::Compression;
use serde_json::{json, Map, Value};
use tungstenite::{Message, WebSocket};

use crate::token::{token, TokenForm};

pub const PORT: u16 = 18188;
/// Upload chunk size the printer expects.
pub const CHUNK_BYTES: usize = 1024 * 1024;

#[derive(Debug)]
pub enum HalotError {
    /// Could not reach the printer, or it stopped answering.
    Network(String),
    /// The printer rejected the token.
    WrongPassword,
    /// The printer answered, but with something we do not accept.
    Printer(String),
}

impl std::fmt::Display for HalotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HalotError::Network(m) => write!(f, "{m}"),
            HalotError::WrongPassword => write!(
                f,
                "The printer rejected the network password (TOKEN_ERROR). Check the password on the printer screen."
            ),
            HalotError::Printer(m) => write!(f, "{m}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, HalotError>;

fn net<E: std::fmt::Display>(context: &str) -> impl Fn(E) -> HalotError + '_ {
    move |e| HalotError::Network(format!("{context}: {e}"))
}

/// Splits `host` or `host:port`.
pub fn split_host(host: &str) -> (String, u16) {
    let host = host.trim().trim_start_matches("ws://").trim_start_matches("http://");
    let host = host.split('/').next().unwrap_or(host);
    if let Some((h, p)) = host.rsplit_once(':') {
        if !h.contains(':') {
            if let Ok(port) = p.parse() {
                return (h.to_string(), port);
            }
        }
    }
    (host.to_string(), PORT)
}

/// The upload `key`: the file's last 4 bytes (its CRC footer) as a signed
/// little-endian i32, in lowercase hex with a leading `-` when negative.
pub fn file_key(file_tail: [u8; 4]) -> String {
    let v = i32::from_le_bytes(file_tail) as i64;
    if v < 0 {
        format!("-{:x}", -v)
    } else {
        format!("{v:x}")
    }
}

/// Qt's `qCompress`: 4-byte big-endian uncompressed length, then a zlib stream.
pub fn qcompress(data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    let mut enc = ZlibEncoder::new(&mut out, Compression::default());
    enc.write_all(data).expect("compress to memory");
    enc.finish().expect("compress to memory");
    out
}

pub struct Halot {
    ws: WebSocket<TcpStream>,
    password: Option<String>,
    form: TokenForm,
    reply_timeout: Duration,
}

impl Halot {
    /// Opens the WebSocket. `timeout` bounds the TCP connect and every reply wait.
    pub fn connect(host: &str, password: Option<&str>, timeout: Duration) -> Result<Self> {
        let (name, port) = split_host(host);
        let addr: SocketAddr = (name.as_str(), port)
            .to_socket_addrs()
            .map_err(net("Could not resolve printer address"))?
            .next()
            .ok_or_else(|| HalotError::Network(format!("No address for {name}")))?;
        let stream = TcpStream::connect_timeout(&addr, timeout)
            .map_err(net("Could not connect to the printer"))?;
        stream.set_nodelay(true).ok();
        stream.set_read_timeout(Some(timeout)).ok();
        stream.set_write_timeout(Some(timeout)).ok();
        let url = format!("ws://{name}:{port}/");
        let (ws, _) = tungstenite::client(url.as_str(), stream)
            .map_err(net("WebSocket handshake with the printer failed"))?;
        Ok(Self {
            ws,
            password: password.map(str::to_string),
            form: TokenForm::Long,
            reply_timeout: timeout,
        })
    }

    pub fn set_reply_timeout(&mut self, timeout: Duration) {
        self.reply_timeout = timeout;
    }

    fn token(&self) -> Result<String> {
        let password = self.password.as_deref().ok_or_else(|| {
            HalotError::Printer(
                "No network password is configured for this printer. See the plugin README.".to_string(),
            )
        })?;
        token(password, self.form).map_err(HalotError::Printer)
    }

    fn send(&mut self, msg: Message) -> Result<()> {
        self.ws.send(msg).map_err(net("Sending to the printer failed"))
    }

    fn send_json(&mut self, value: &Value) -> Result<()> {
        self.send(Message::Text(value.to_string()))
    }

    /// Waits for a JSON reply accepted by `want`, skipping anything else the
    /// printer sends meanwhile.
    fn wait_for(&mut self, what: &str, want: impl Fn(&Map<String, Value>) -> bool) -> Result<Map<String, Value>> {
        let deadline = Instant::now() + self.reply_timeout;
        loop {
            if Instant::now() >= deadline {
                return Err(HalotError::Network(format!("The printer did not answer {what} in time")));
            }
            match self.ws.read() {
                Ok(Message::Text(text)) => {
                    if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&text) {
                        if want(&obj) {
                            return Ok(obj);
                        }
                    }
                }
                Ok(Message::Close(_)) => {
                    return Err(HalotError::Network("The printer closed the connection".to_string()))
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    return Err(HalotError::Network(format!("The printer did not answer {what} in time")));
                }
                Err(e) => return Err(HalotError::Network(format!("Reading from the printer failed: {e}"))),
            }
        }
    }

    fn wait_cmd(&mut self, cmd: &str) -> Result<Map<String, Value>> {
        self.wait_for(cmd, |o| o.get("cmd").and_then(Value::as_str) == Some(cmd))
    }

    /// `VERSION_CHECK`: needs no token. Returns the protocol version string.
    pub fn version(&mut self) -> Result<String> {
        self.send_json(&json!({ "cmd": "VERSION_CHECK" }))?;
        let reply = self.wait_for("VERSION_CHECK", |o| o.contains_key("version"))?;
        Ok(str_field(&reply, "version"))
    }

    /// `GET_PRINT_STATUS`, falling back to the short token form on `TOKEN_ERROR`.
    pub fn status(&mut self) -> Result<Map<String, Value>> {
        let reply = self.status_once()?;
        if str_field(&reply, "printStatus") != "TOKEN_ERROR" {
            return Ok(reply);
        }
        if self.form == TokenForm::Long && self.password.as_deref().is_some_and(|p| p.len() > 4) {
            self.form = TokenForm::Short;
            let reply = self.status_once()?;
            if str_field(&reply, "printStatus") != "TOKEN_ERROR" {
                return Ok(reply);
            }
        }
        Err(HalotError::WrongPassword)
    }

    fn status_once(&mut self) -> Result<Map<String, Value>> {
        let token = self.token()?;
        self.send_json(&json!({ "cmd": "GET_PRINT_STATUS", "token": token }))?;
        self.wait_cmd("GET_PRINT_STATUS")
    }

    /// A job-control command (`START_PRINT`, `PRINT_PAUSE`, `PRINT_STOP`). Call
    /// `status` first so the token form is settled.
    pub fn command(&mut self, cmd: &str, extra: &[(&str, &str)]) -> Result<Map<String, Value>> {
        let mut body = Map::new();
        body.insert("cmd".into(), cmd.into());
        body.insert("token".into(), self.token()?.into());
        for (k, v) in extra {
            body.insert((*k).into(), (*v).into());
        }
        self.send_json(&Value::Object(body))?;
        self.wait_cmd(cmd)
    }

    /// `START_FILE`. Returns whether the printer wants compressed chunks.
    pub fn start_file(&mut self, filename: &str, key: &str, size: u64) -> Result<bool> {
        self.send_json(&json!({
            "cmd": "START_FILE", "filename": filename, "key": key,
            "offset": "0", "size": size.to_string(),
        }))?;
        let reply = self.wait_cmd("START_FILE")?;
        match reply.get("errorcode").and_then(as_i64) {
            Some(0) => Ok(reply.get("compress").and_then(Value::as_bool).unwrap_or(false)),
            Some(1) => Err(HalotError::Printer(
                "The printer is still receiving another file. Close other apps connected to it, or restart the printer."
                    .to_string(),
            )),
            other => Err(HalotError::Printer(format!("The printer refused the upload (errorcode {other:?})"))),
        }
    }

    /// Sends one chunk (at most [`CHUNK_BYTES`]) and waits for its `START_DATA`
    /// acknowledgement. Returns the uncompressed byte count the printer has.
    pub fn send_chunk(&mut self, data: &[u8], compress: bool) -> Result<u64> {
        let frame = if compress { qcompress(data) } else { data.to_vec() };
        self.send(Message::Binary(frame))?;
        let reply = self.wait_cmd("START_DATA")?;
        if let Some(code) = reply.get("errorcode").and_then(as_i64) {
            if code != 0 {
                return Err(HalotError::Printer(format!("The printer rejected a file chunk (errorcode {code})")));
            }
        }
        Ok(reply.get("received").and_then(as_i64).unwrap_or(0).max(0) as u64)
    }

    /// Waits for `CHECK_DATA` after the last chunk. Returns its `checkstate`.
    pub fn wait_check(&mut self) -> Result<i64> {
        let reply = self.wait_cmd("CHECK_DATA")?;
        Ok(reply.get("checkstate").and_then(as_i64).unwrap_or(-1))
    }

    /// `CANCEL_FILE`: abandons an upload in progress on this connection.
    pub fn cancel_file(&mut self, filename: &str, key: &str) -> Result<()> {
        self.send_json(&json!({ "cmd": "CANCEL_FILE", "key": key, "filename": filename }))?;
        self.wait_cmd("CANCEL_FILE").map(|_| ())
    }

    pub fn close(mut self) {
        let _ = self.ws.close(None);
        let _ = self.ws.flush();
    }
}

pub fn str_field(obj: &Map<String, Value>, key: &str) -> String {
    match obj.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// Numbers arrive as strings, sometimes as JSON numbers.
pub fn as_i64(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_signed_little_endian_hex() {
        // 0x307ee63f negated, as in ResinDeck's example `-307ee63f`.
        let v: i32 = -0x307ee63f;
        assert_eq!(file_key(v.to_le_bytes()), "-307ee63f");
        assert_eq!(file_key(0x1234abcd_i32.to_le_bytes()), "1234abcd");
        assert_eq!(file_key([0, 0, 0, 0]), "0");
    }

    #[test]
    fn qcompress_has_length_prefix_and_round_trips() {
        let data = vec![7u8; 5000];
        let packed = qcompress(&data);
        assert_eq!(&packed[..4], &5000u32.to_be_bytes());
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(&packed[4..]), &mut out).unwrap();
        assert_eq!(out, data);
    }

    #[test]
    fn splits_hosts() {
        assert_eq!(split_host("192.168.1.50"), ("192.168.1.50".into(), PORT));
        assert_eq!(split_host("192.168.1.50:9000"), ("192.168.1.50".into(), 9000));
        assert_eq!(split_host("ws://halot.local:18188/"), ("halot.local".into(), 18188));
    }
}
