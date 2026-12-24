//! The plugin's network operations against the fake printer.

#[path = "support/fake_halot.rs"]
mod fake_halot;

use std::path::PathBuf;
use std::time::Duration;

use creality_halot::client::file_key;
use creality_halot::ops::HalotOps;
use fake_halot::{Behaviour, FakeHalot};
use serde_json::{json, Value};

const PASSWORD: &str = "secret1";
/// The chunk size DragonFruit's upload loop uses.
const HOST_CHUNK: u64 = 512 * 1024;

fn ops_with(password: Option<&'static str>, timeout: Duration) -> HalotOps {
    HalotOps::new(Box::new(move |_| password.map(str::to_string)), timeout)
}

fn ops() -> HalotOps {
    ops_with(Some(PASSWORD), Duration::from_secs(5))
}

fn fake(b: Behaviour) -> FakeHalot {
    FakeHalot::start(Behaviour { password: PASSWORD.into(), ..b })
}

fn call(ops: &HalotOps, req: Value) -> (u16, Value) {
    ops.handle(&req)
}

/// A file with a recognisable pattern and a known 4-byte footer.
fn sample_file(name: &str, len: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("halot-test-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    let mut data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
    let n = data.len();
    data[n - 4..].copy_from_slice(&(-0x307ee63f_i32).to_le_bytes());
    std::fs::write(&path, data).unwrap();
    path
}

/// Drives an upload the way DragonFruit's chunk loop does.
fn upload(ops: &HalotOps, host: &str, path: &PathBuf) -> Result<Value, (u16, Value)> {
    let total = std::fs::metadata(path).unwrap().len();
    let (code, begin) = call(ops, json!({
        "operation": "upload", "phase": "begin", "host": host,
        // DragonFruit sends the job's name without its extension.
        "path": path.file_stem().unwrap().to_str().unwrap(),
        "sourcePath": path.to_str().unwrap(), "totalBytes": total, "profileId": "p1",
    }));
    if code != 200 {
        return Err((code, begin));
    }
    let id = begin["uploadId"].as_str().unwrap().to_string();
    let mut offset = 0;
    while offset < total {
        let length = HOST_CHUNK.min(total - offset);
        let (code, chunk) = call(ops, json!({
            "operation": "upload", "phase": "chunk", "uploadId": id, "offset": offset, "length": length,
        }));
        if code != 200 {
            return Err((code, chunk));
        }
        offset += length;
        assert_eq!(chunk["received"], offset);
    }
    let (code, end) = call(ops, json!({ "operation": "upload", "phase": "end", "uploadId": id }));
    if code != 200 {
        return Err((code, end));
    }
    Ok(end)
}

#[test]
fn connect_reports_version_and_state() {
    let f = fake(Behaviour::default());
    let (code, body) = call(&ops(), json!({ "operation": "connect", "host": f.host() }));
    assert_eq!(code, 200, "{body}");
    assert_eq!(body["connected"], true);
    assert_eq!(body["protocolVersion"], "1");
    assert_eq!(body["statusText"], "Idle");
}

#[test]
fn status_maps_the_printer_state() {
    let f = fake(Behaviour::default());
    let (_, body) = call(&ops(), json!({ "operation": "status", "host": f.host() }));
    assert_eq!(body["connected"], true);
    assert_eq!(body["stateText"], "Idle");
    assert_eq!(body["isPrinting"], false);
}

#[test]
fn wrong_password_is_reported_not_offline() {
    let f = fake(Behaviour::default());
    let ops = ops_with(Some("nope123"), Duration::from_secs(5));
    let (_, body) = call(&ops, json!({ "operation": "status", "host": f.host() }));
    assert_eq!(body["connected"], true);
    assert_eq!(body["stateText"], "Wrong network password");
}

#[test]
fn missing_password_says_how_to_fix_it() {
    let f = fake(Behaviour::default());
    let ops = ops_with(None, Duration::from_secs(5));
    let (_, body) = call(&ops, json!({ "operation": "status", "host": f.host() }));
    assert!(body["stateText"].as_str().unwrap().contains("No network password"), "{body}");
}

#[test]
fn falls_back_to_the_short_token() {
    let f = fake(Behaviour { short_token_only: true, ..Default::default() });
    let (_, body) = call(&ops(), json!({ "operation": "status", "host": f.host() }));
    assert_eq!(body["stateText"], "Idle", "{body}");
}

#[test]
fn offline_printer_is_not_an_error() {
    let ops = ops_with(Some(PASSWORD), Duration::from_millis(500));
    // Port 9 on localhost: nothing listens.
    let (code, body) = call(&ops, json!({ "operation": "status", "host": "127.0.0.1:9" }));
    assert_eq!(code, 200);
    assert_eq!(body["connected"], false);
}

#[test]
fn uploads_uncompressed_in_one_mib_frames() {
    let f = fake(Behaviour::default());
    let path = sample_file("plain.cxdlp", 2 * 1024 * 1024 + 300_000);
    let end = upload(&ops(), &f.host(), &path).expect("upload");
    assert_eq!(end["ok"], true);
    assert_eq!(end["plateId"], 1);

    let r = f.rec.lock().unwrap();
    assert_eq!(r.data, std::fs::read(&path).unwrap(), "printer got the exact file");
    assert_eq!(r.frames, 3);
    let start = r.start_file.as_ref().unwrap();
    assert_eq!(start["filename"], "plain.cxdlp");
    assert_eq!(start["key"], "-307ee63f");
    assert_eq!(start["key"], file_key((-0x307ee63f_i32).to_le_bytes()));
    assert_eq!(start["size"], r.data.len().to_string());
}

#[test]
fn the_printer_shows_the_job_name_not_the_temporary_file() {
    let f = fake(Behaviour::default());
    let ops = ops();
    let path = sample_file("dragonfruit-slice-1766000000000000000.cxdlp", 1000);
    for (job, shown) in [("Four_rings", "Four_rings.cxdlp"), ("size 18.5", "size_18.5.cxdlp")] {
        let (code, begin) = call(&ops, json!({
            "operation": "upload", "phase": "begin", "host": f.host(), "path": job,
            "sourcePath": path.to_str().unwrap(), "totalBytes": 1000, "profileId": "p1",
        }));
        assert_eq!(code, 200, "{begin}");
        assert_eq!(f.rec.lock().unwrap().start_file.as_ref().unwrap()["filename"], shown);
        let id = begin["uploadId"].as_str().unwrap();
        assert_eq!(call(&ops, json!({ "operation": "upload", "phase": "cancel", "uploadId": id })).0, 200);
    }
}

#[test]
fn uploads_compressed_when_asked() {
    let f = fake(Behaviour { compress: true, ..Default::default() });
    let path = sample_file("packed.cxdlp", 1024 * 1024 + 17);
    upload(&ops(), &f.host(), &path).expect("upload");
    let r = f.rec.lock().unwrap();
    assert_eq!(r.data, std::fs::read(&path).unwrap());
    assert_eq!(r.frames, 2);
}

#[test]
fn small_file_is_one_frame() {
    let f = fake(Behaviour::default());
    let path = sample_file("tiny.cxdlp", 1000);
    upload(&ops(), &f.host(), &path).expect("upload");
    assert_eq!(f.rec.lock().unwrap().frames, 1);
}

#[test]
fn busy_printer_refuses_the_upload() {
    let f = fake(Behaviour { busy: true, ..Default::default() });
    let path = sample_file("busy.cxdlp", 1000);
    let (code, body) = upload(&ops(), &f.host(), &path).unwrap_err();
    assert_eq!(code, 502);
    assert!(body["error"].as_str().unwrap().contains("still receiving another file"), "{body}");
}

#[test]
fn rejected_checksum_fails_and_cancels() {
    let f = fake(Behaviour { checkstate: Some(2), ..Default::default() });
    let path = sample_file("bad.cxdlp", 5000);
    let (code, body) = upload(&ops(), &f.host(), &path).unwrap_err();
    assert_eq!(code, 502);
    assert!(body["error"].as_str().unwrap().contains("checkstate 2"), "{body}");
    assert!(f.rec.lock().unwrap().cancelled);
}

#[test]
fn stalled_upload_times_out_and_cancels() {
    let f = fake(Behaviour { stall: true, ..Default::default() });
    let ops = ops().with_upload_timeout(Duration::from_millis(500));
    let path = sample_file("stall.cxdlp", 2 * 1024 * 1024);
    let (code, body) = upload(&ops, &f.host(), &path).unwrap_err();
    assert_eq!(code, 502);
    assert!(body["error"].as_str().unwrap().contains("did not answer"), "{body}");
    assert!(f.rec.lock().unwrap().cancelled);
}

#[test]
fn cancelled_upload_is_gone() {
    let f = fake(Behaviour::default());
    let ops = ops();
    let path = sample_file("cancel.cxdlp", 5000);
    let (_, begin) = call(&ops, json!({
        "operation": "upload", "phase": "begin", "host": f.host(),
        "sourcePath": path.to_str().unwrap(), "totalBytes": 5000,
    }));
    let id = begin["uploadId"].as_str().unwrap();
    assert_eq!(call(&ops, json!({ "operation": "upload", "phase": "cancel", "uploadId": id })).0, 200);
    assert!(f.rec.lock().unwrap().cancelled);
    let (code, _) = call(&ops, json!({ "operation": "upload", "phase": "chunk", "uploadId": id, "offset": 0, "length": 10 }));
    assert_eq!(code, 404);
}

#[test]
fn start_pause_resume_cancel_against_the_fake() {
    let f = fake(Behaviour::default());
    let ops = ops();
    let host = f.host();
    let status = || f.rec.lock().unwrap().print_status.clone();

    let (code, body) = call(&ops, json!({ "operation": "start", "ipAddress": host, "plateId": 1 }));
    assert_eq!(code, 409, "nothing uploaded yet: {body}");

    let path = sample_file("job.cxdlp", 4000);
    upload(&ops, &host, &path).expect("upload");

    let (code, body) = call(&ops, json!({ "operation": "start", "ipAddress": host, "plateId": 1 }));
    assert_eq!(code, 200, "{body}");
    assert_eq!(status(), "PRINT_PROCESSING");
    assert_eq!(f.rec.lock().unwrap().printing_file, "job.cxdlp");

    let (code, _) = call(&ops, json!({ "operation": "start", "ipAddress": host, "plateId": 1 }));
    assert_eq!(code, 409, "refuses to start over a running print");

    assert_eq!(call(&ops, json!({ "operation": "resume", "host": host })).0, 409);
    assert_eq!(call(&ops, json!({ "operation": "pause", "host": host })).0, 200);
    assert_eq!(status(), "PRINT_PAUSE");
    assert_eq!(call(&ops, json!({ "operation": "pause", "host": host })).0, 409, "pause does not toggle back");
    assert_eq!(call(&ops, json!({ "operation": "resume", "host": host })).0, 200);
    assert_eq!(status(), "PRINT_PROCESSING");
    assert_eq!(call(&ops, json!({ "operation": "cancel", "host": host })).0, 200);
    assert_eq!(status(), "PRINT_STOP");
}

#[test]
fn discovers_a_named_host() {
    let f = fake(Behaviour::default());
    let (code, body) = call(&ops(), json!({
        "operation": "discover", "scanScope": "local-hostnames", "localHostnames": [f.host()],
    }));
    assert_eq!(code, 200);
    assert_eq!(body["done"], true);
    assert_eq!(body["devices"][0]["ipAddress"], "127.0.0.1");
}

#[test]
fn plates_list_is_the_session_upload() {
    let f = fake(Behaviour::default());
    let ops = ops();
    let (code, body) = call(&ops, json!({ "operation": "platesList", "ipAddress": f.host() }));
    assert_eq!(code, 200);
    assert_eq!(body["plates"], json!([]));
    upload(&ops, &f.host(), &sample_file("listed.cxdlp", 3000)).expect("upload");
    let (_, body) = call(&ops, json!({ "operation": "platesList", "ipAddress": f.host() }));
    assert_eq!(body["plates"], json!([{ "plateId": 1, "path": "listed.cxdlp" }]));
    let (_, body) = call(&ops, json!({ "operation": "platesList", "ipAddress": f.host(), "jobName": "listed" }));
    assert_eq!(body["metadataReady"], true);
    assert_eq!(body["matchedPlate"]["plateId"], 1);
}

#[test]
fn unknown_operation_is_404() {
    assert_eq!(call(&ops(), json!({ "operation": "frobnicate" })).0, 404);
}
