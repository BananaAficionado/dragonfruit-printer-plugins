//! A fake Halot printer on 127.0.0.1, speaking the protocol as ResinDeck documents
//! it. Tests drive the plugin against this, never against a real printer.

use std::io::Read;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use creality_halot::token::{token, TokenForm};
use serde_json::{json, Value};
use tungstenite::Message;

#[derive(Clone, Default)]
pub struct Behaviour {
    pub password: String,
    /// Accept only the 8-byte token form.
    pub short_token_only: bool,
    /// Ask for qCompress'd chunks.
    pub compress: bool,
    /// Answer START_FILE with errorcode 1.
    pub busy: bool,
    /// Never acknowledge data chunks.
    pub stall: bool,
    /// Answer CHECK_DATA with this checkstate instead of 1.
    pub checkstate: Option<i64>,
}

#[derive(Default)]
pub struct Recorded {
    pub commands: Vec<String>,
    pub start_file: Option<Value>,
    pub data: Vec<u8>,
    pub frames: usize,
    pub cancelled: bool,
    pub print_status: String,
    pub printing_file: String,
}

pub struct FakeHalot {
    pub port: u16,
    pub rec: Arc<Mutex<Recorded>>,
}

impl FakeHalot {
    pub fn start(b: Behaviour) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let rec = Arc::new(Mutex::new(Recorded {
            print_status: "PRINT_GENERAL".into(),
            ..Default::default()
        }));
        let rec2 = rec.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let b = b.clone();
                let rec = rec2.clone();
                thread::spawn(move || serve(stream, b, rec));
            }
        });
        Self { port, rec }
    }

    pub fn host(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").to_string()
}

fn serve(stream: std::net::TcpStream, b: Behaviour, rec: Arc<Mutex<Recorded>>) {
    let Ok(mut ws) = tungstenite::accept(stream) else { return };
    let good_long = token(&b.password, TokenForm::Long).unwrap();
    let good_short = token(&b.password, TokenForm::Short).unwrap();
    let token_ok = |t: &str| t == good_short || (!b.short_token_only && t == good_long);
    let mut upload: Option<(String, u64)> = None; // (key, size)

    loop {
        let msg = match ws.read() {
            Ok(m) => m,
            Err(_) => return,
        };
        let reply = match msg {
            Message::Text(text) => {
                let v: Value = serde_json::from_str(&text).unwrap();
                let cmd = s(&v, "cmd");
                rec.lock().unwrap().commands.push(cmd.clone());
                let authed = token_ok(&s(&v, "token"));
                match cmd.as_str() {
                    "VERSION_CHECK" => json!({ "version": "1" }),
                    "GET_PRINT_STATUS" if !authed => json!({
                        "cmd": "GET_PRINT_STATUS", "printStatus": "TOKEN_ERROR", "filename": "",
                        "curSliceLayer": "", "sliceLayerCount": "", "printRemainTime": ""
                    }),
                    "GET_PRINT_STATUS" => {
                        let r = rec.lock().unwrap();
                        json!({
                            "cmd": "GET_PRINT_STATUS", "printStatus": r.print_status,
                            "filename": r.printing_file, "curSliceLayer": "10",
                            "sliceLayerCount": "100", "printRemainTime": "600"
                        })
                    }
                    "START_FILE" if b.busy => json!({ "cmd": "START_FILE", "errorcode": 1, "wifistate": 1 }),
                    "START_FILE" => {
                        let size: u64 = s(&v, "size").parse().unwrap();
                        upload = Some((s(&v, "key"), size));
                        let mut r = rec.lock().unwrap();
                        r.start_file = Some(v.clone());
                        r.data.clear();
                        json!({ "cmd": "START_FILE", "compress": b.compress, "errorcode": 0,
                                "filename": s(&v, "filename"), "key": s(&v, "key"),
                                "offset": "0", "size": size.to_string() })
                    }
                    "CANCEL_FILE" => {
                        upload = None;
                        rec.lock().unwrap().cancelled = true;
                        json!({ "cmd": "CANCEL_FILE", "errorcode": 0 })
                    }
                    "START_PRINT" if authed => {
                        let mut r = rec.lock().unwrap();
                        r.print_status = "PRINT_PROCESSING".into();
                        r.printing_file = s(&v, "filename");
                        json!({ "cmd": "START_PRINT", "errorcode": 0 })
                    }
                    "PRINT_PAUSE" if authed => {
                        let mut r = rec.lock().unwrap();
                        r.print_status = if r.print_status == "PRINT_PAUSE" { "PRINT_PROCESSING" } else { "PRINT_PAUSE" }.into();
                        json!({ "cmd": "PRINT_PAUSE", "errorcode": 0 })
                    }
                    "PRINT_STOP" if authed => {
                        rec.lock().unwrap().print_status = "PRINT_STOP".into();
                        json!({ "cmd": "PRINT_STOP", "errorcode": 0 })
                    }
                    // Unauthenticated job control: the real printer's answer is not
                    // documented, so the fake stays silent.
                    _ => continue,
                }
            }
            Message::Binary(frame) => {
                let Some((key, size)) = upload.clone() else { continue };
                if b.stall {
                    continue;
                }
                let chunk = if b.compress {
                    let declared = u32::from_be_bytes(frame[..4].try_into().unwrap()) as usize;
                    let mut out = Vec::new();
                    flate2::read::ZlibDecoder::new(&frame[4..]).read_to_end(&mut out).unwrap();
                    assert_eq!(out.len(), declared, "qCompress length prefix");
                    out
                } else {
                    frame.to_vec()
                };
                assert!(chunk.len() <= 1024 * 1024, "chunk larger than 1 MiB");
                let received = {
                    let mut r = rec.lock().unwrap();
                    r.data.extend_from_slice(&chunk);
                    r.frames += 1;
                    r.data.len() as u64
                };
                let ack = json!({ "cmd": "START_DATA", "errorcode": 0, "key": key,
                                  "received": received.to_string(), "size": size.to_string() });
                if ws.send(Message::Text(ack.to_string())).is_err() {
                    return;
                }
                if received >= size {
                    upload = None;
                    json!({ "cmd": "CHECK_DATA", "checkstate": b.checkstate.unwrap_or(1), "key": key })
                } else {
                    continue;
                }
            }
            Message::Close(_) => return,
            _ => continue,
        };
        if ws.send(Message::Text(reply.to_string())).is_err() {
            return;
        }
    }
}
