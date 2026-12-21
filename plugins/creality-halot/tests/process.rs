//! The built plugin binary, driven over stdio the way DragonFruit's host does:
//! hello → ready, one network request, shutdown.

#[path = "support/fake_halot.rs"]
#[allow(dead_code)]
mod fake_halot;

use std::process::{Command, Stdio};

use dragonfruit_plugin_sdk::{
    read_frame, write_frame, FrameKind, HostMessage, PluginMessage, Transport, PROTOCOL_VERSION,
};
use fake_halot::{Behaviour, FakeHalot};
use serde_json::json;

fn send<W: std::io::Write>(w: &mut W, msg: &HostMessage) {
    write_frame(w, FrameKind::Json, &serde_json::to_vec(msg).unwrap()).unwrap();
    w.flush().unwrap();
}

fn recv<R: std::io::Read>(r: &mut R) -> PluginMessage {
    let frame = read_frame(r).unwrap().expect("plugin closed stdout");
    serde_json::from_slice(&frame.payload).unwrap()
}

#[test]
fn handshakes_and_answers_status() {
    let fake = FakeHalot::start(Behaviour { password: "secret1".into(), ..Default::default() });
    let dir = std::env::temp_dir().join(format!("halot-proc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("printers.json");
    std::fs::write(&config, json!({ "passwords": { "*": "secret1" } }).to_string()).unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_creality-halot"))
        .env("DF_HALOT_CONFIG", &config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();

    send(&mut stdin, &HostMessage::Hello {
        proto: PROTOCOL_VERSION,
        transport: Transport::Pipe,
        app_version: "0.3.3".into(),
    });
    match recv(&mut stdout) {
        PluginMessage::Ready { plugin_id, capabilities, .. } => {
            assert_eq!(plugin_id, creality_halot::PLUGIN_ID);
            assert_eq!(capabilities, vec![dragonfruit_plugin_sdk::Capability::NetworkOperations]);
        }
        other => panic!("expected ready, got {other:?}"),
    }

    send(&mut stdin, &HostMessage::Network {
        id: 7,
        request: json!({ "operation": "status", "host": fake.host() }),
    });
    match recv(&mut stdout) {
        PluginMessage::NetworkResult { id, status, body } => {
            assert_eq!((id, status), (7, 200));
            assert_eq!(body["stateText"], "Idle", "{body}");
        }
        other => panic!("expected networkResult, got {other:?}"),
    }

    send(&mut stdin, &HostMessage::Shutdown);
    assert!(child.wait().unwrap().success());
}
