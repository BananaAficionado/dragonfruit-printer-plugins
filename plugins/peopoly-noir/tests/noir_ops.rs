//! The plugin's network operations against the fake printer.

#[path = "support/fake_noir.rs"]
mod fake_noir;

use std::path::{Path, PathBuf};
use std::time::Duration;

use fake_noir::{Behaviour, FakeNoir};
use peopoly_noir::client::Timing;
use peopoly_noir::ops::NoirOps;
use serde_json::{json, Value};

/// The chunk size DragonFruit's upload loop uses: not a multiple of 1280.
const HOST_CHUNK: u64 = 512 * 1024;

fn ops() -> NoirOps {
    let ms = Duration::from_millis;
    NoirOps::new(Timing { query: ms(300), query_tries: 2, packet: ms(150), packet_tries: 3, file: ms(500) })
}

fn sample(name: &str, len: usize, magic: u32) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("noir-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    data[..4].copy_from_slice(&magic.to_le_bytes());
    let path = dir.join(name);
    std::fs::write(&path, data).unwrap();
    path
}

fn ctb(name: &str, len: usize) -> PathBuf {
    sample(name, len, 0x12FD_0086)
}

fn begin(ops: &NoirOps, host: &str, path: &Path, name: &str) -> (u16, Value) {
    ops.handle(&json!({ "operation": "upload", "phase": "begin", "host": host, "path": name,
                        "sourcePath": path.to_str().unwrap(), "profileId": "p1" }))
}

/// Drives an upload the way DragonFruit's chunk loop does.
fn upload(ops: &NoirOps, host: &str, path: &Path) -> Result<Value, (u16, Value)> {
    let ok = |(code, body): (u16, Value)| if code == 200 { Ok(body) } else { Err((code, body)) };
    let total = std::fs::metadata(path).unwrap().len();
    let id = ok(begin(ops, host, path, path.file_name().unwrap().to_str().unwrap()))?["uploadId"].clone();
    let mut offset = 0;
    while offset < total {
        let length = HOST_CHUNK.min(total - offset);
        let r = ok(ops.handle(&json!({ "operation": "upload", "phase": "chunk", "uploadId": id,
                                       "offset": offset, "length": length })))?;
        offset += length;
        assert_eq!(r["received"], offset);
    }
    ok(ops.handle(&json!({ "operation": "upload", "phase": "end", "uploadId": id })))
}

#[test]
fn connects_and_reports_idle() {
    let f = FakeNoir::start(Behaviour::default());
    let (code, body) = ops().handle(&json!({ "operation": "connect", "host": f.host() }));
    assert_eq!(code, 200, "{body}");
    assert_eq!((&body["connected"], &body["statusText"]), (&json!(true), &json!("Idle")));
    assert_eq!(body["firmwareVersion"], "V4.4.3-h4_LCDH");
    let (_, st) = ops().handle(&json!({ "operation": "status", "ipAddress": f.host() }));
    assert_eq!((&st["stateText"], &st["isPrinting"]), (&json!("Idle"), &json!(false)));
}

#[test]
fn reports_printing_and_offline() {
    let f = FakeNoir::start(Behaviour { printing: true, ..Default::default() });
    let (_, st) = ops().handle(&json!({ "operation": "status", "host": f.host() }));
    assert_eq!((&st["isPrinting"], &st["progressPct"]), (&json!(true), &json!(25.0)));
    let unused = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let host = unused.local_addr().unwrap().to_string();
    let (code, st) = ops().handle(&json!({ "operation": "status", "host": host }));
    assert_eq!((code, &st["connected"]), (200, &json!(false)));
}

#[test]
fn uploads_byte_for_byte() {
    // Under a packet, exact packets, exact host chunks, and an uneven large file.
    for len in [700, 1280 * 4, 512 * 1024, 1_338_683] {
        let f = FakeNoir::start(Behaviour::default());
        let path = ctb(&format!("part{len}.ctb"), len);
        let end = upload(&ops(), &f.host(), &path).unwrap();
        assert_eq!((&end["ok"], &end["plateId"]), (&json!(true), &json!(1)));
        let rec = f.rec.lock().unwrap();
        assert_eq!(rec.files[0].0, format!("part{len}.ctb"));
        assert!(rec.files[0].1 == std::fs::read(&path).unwrap(), "contents differ at {len}");
        assert_eq!(rec.bad_packets, 0);
    }
}

#[test]
fn survives_a_lost_packet_and_a_lost_acknowledgement() {
    for b in [Behaviour { lose_packet: Some(2), ..Default::default() },
              Behaviour { lose_ack: Some(2), ..Default::default() }] {
        let f = FakeNoir::start(b);
        let path = ctb("lossy.ctb", 20_000);
        upload(&ops(), &f.host(), &path).unwrap();
        assert!(f.rec.lock().unwrap().files[0].1 == std::fs::read(&path).unwrap());
    }
}

#[test]
fn a_stalled_transfer_fails_and_warns_about_the_partial_file() {
    let f = FakeNoir::start(Behaviour { stall_at: Some(5), ..Default::default() });
    let ops = ops();
    let (code, body) = upload(&ops, &f.host(), &ctb("stall.ctb", 20_000)).unwrap_err();
    assert_eq!(code, 502);
    assert!(body["error"].as_str().unwrap().contains("Do not print \"stall.ctb\""), "{body}");
    let (_, st) = ops.handle(&json!({ "operation": "status", "host": f.host() }));
    assert_eq!(st["stateText"], "Idle", "a failed upload must not block status");
}

#[test]
fn a_wrong_saved_size_is_an_error() {
    let f = FakeNoir::start(Behaviour { short_save: true, ..Default::default() });
    let (code, body) = upload(&ops(), &f.host(), &ctb("short.ctb", 5000)).unwrap_err();
    assert_eq!(code, 502);
    assert!(body["error"].as_str().unwrap().contains("4999 bytes instead of 5000"), "{body}");
}

#[test]
fn refuses_to_send_unless_the_printer_is_idle() {
    for b in [Behaviour { printing: true, ..Default::default() }, Behaviour { silent_job: true, ..Default::default() }] {
        let f = FakeNoir::start(b);
        let (code, _) = upload(&ops(), &f.host(), &ctb("busy.ctb", 3000)).unwrap_err();
        assert_eq!(code, 409);
        assert!(!f.commands().iter().any(|c| c.starts_with("M28")), "{:?}", f.commands());
    }
}

#[test]
fn refuses_files_that_are_not_ctb_without_contacting_the_printer() {
    let f = FakeNoir::start(Behaviour::default());
    // The CBDDLP signature Chitubox sent in the recording.
    let (code, _) = upload(&ops(), &f.host(), &sample("old.ctb", 3000, 0x12FD_0019)).unwrap_err();
    assert_eq!(code, 400);
    assert!(f.commands().is_empty());
}

#[test]
fn a_missing_stick_is_explained() {
    let f = FakeNoir::start(Behaviour { no_stick: true, ..Default::default() });
    let (code, body) = upload(&ops(), &f.host(), &ctb("nostick.ctb", 3000)).unwrap_err();
    assert_eq!(code, 502);
    assert!(body["error"].as_str().unwrap().contains("USB stick"));
}

#[test]
fn keeps_existing_files_and_lists_only_ctb() {
    let f = FakeNoir::start(Behaviour::default());
    let ops = ops();
    let path = ctb("same.ctb", 3000);
    upload(&ops, &f.host(), &path).unwrap();
    let second = upload(&ops, &f.host(), &path).unwrap();
    assert_eq!((&second["filename"], &second["plateId"]), (&json!("same_2.ctb"), &json!(2)));
    let (_, body) = ops.handle(&json!({ "operation": "platesList", "host": f.host() }));
    assert_eq!(body["plates"], json!([{ "plateId": 1, "path": "same.ctb" }, { "plateId": 2, "path": "same_2.ctb" }]));
}

#[test]
fn an_incomplete_file_list_is_read_again() {
    let f = FakeNoir::start(Behaviour { lose_list_entry: true, ..Default::default() });
    f.rec.lock().unwrap().files.push(("a.ctb".into(), vec![0; 9]));
    let (_, body) = ops().handle(&json!({ "operation": "platesList", "host": f.host() }));
    assert_eq!(body["plates"], json!([{ "plateId": 1, "path": "a.ctb" }]));
}

#[test]
fn nothing_else_is_sent_during_an_upload() {
    let f = FakeNoir::start(Behaviour::default());
    let ops = ops();
    let path = ctb("quiet.ctb", 9000);
    let (_, b) = begin(&ops, &f.host(), &path, "quiet.ctb");
    let before = f.commands().len();
    for op in ["status", "connect", "platesList", "discover"] {
        ops.handle(&json!({ "operation": op, "host": f.host() }));
    }
    let (_, st) = ops.handle(&json!({ "operation": "status", "host": f.host() }));
    assert_eq!(st["stateText"], "Receiving a file");
    assert_eq!(f.commands().len(), before);
    ops.handle(&json!({ "operation": "upload", "phase": "cancel", "uploadId": b["uploadId"] }));
    let (_, st) = ops.handle(&json!({ "operation": "status", "host": f.host() }));
    assert_eq!(st["stateText"], "Idle");
}

#[test]
fn never_sends_job_control() {
    let f = FakeNoir::start(Behaviour::default());
    for op in ["start", "pause", "resume", "cancel", "emergencyStop", "deletePlate"] {
        let (code, _) = ops().handle(&json!({ "operation": op, "host": f.host(), "plateId": 1 }));
        assert_eq!(code, 501, "{op}");
    }
    assert!(f.commands().is_empty());
}

#[test]
fn discovers_by_host() {
    let f = FakeNoir::start(Behaviour::default());
    let (_, body) = ops().handle(&json!({ "operation": "discover", "scanScope": "local-hostnames",
                                          "localHostnames": [f.host()], "probeTimeoutMs": 200 }));
    assert_eq!(body["done"], true);
    assert_eq!(body["devices"][0]["ipAddress"], "127.0.0.1");
}

#[test]
fn reports_the_uploaded_file_ready() {
    let f = FakeNoir::start(Behaviour::default());
    let ops = ops();
    let poll = |ops: &NoirOps| ops.handle(&json!({ "operation": "platesList", "ipAddress": f.host(), "jobName": "ready" })).1;
    f.rec.lock().unwrap().files.push(("ready.ctb".into(), vec![0; 9]));
    assert_eq!(poll(&ops)["metadataReady"], false, "an older file of the same name is not this upload");
    upload(&ops, &f.host(), &ctb("ready.ctb", 3000)).unwrap();
    let body = poll(&ops);
    assert_eq!(body["metadataReady"], true);
    assert_eq!(body["matchedPlate"], json!({ "plateId": 2, "path": "ready_2.ctb" }));
}
