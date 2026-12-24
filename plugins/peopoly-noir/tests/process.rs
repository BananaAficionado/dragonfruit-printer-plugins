//! The built plugin binary, driven over stdio the way DragonFruit's host does:
//! hello → ready, one network request, shutdown.

#[path = "support/fake_noir.rs"]
#[allow(dead_code)]
mod fake_noir;

use std::process::{Command, Stdio};

use dragonfruit_plugin_sdk::{
    read_frame, write_frame, FrameKind, HostMessage, PluginMessage, Transport, PROTOCOL_VERSION,
};
use fake_noir::{Behaviour, FakeNoir};
use serde_json::json;

/// The built plugin, or the one named in `DF_PLUGIN_BIN` (used to test a packaged binary).
fn plugin_binary() -> std::ffi::OsString {
    std::env::var_os("DF_PLUGIN_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_peopoly-noir").into())
}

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
    let fake = FakeNoir::start(Behaviour::default());

    let mut child = Command::new(plugin_binary())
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
            assert_eq!(plugin_id, peopoly_noir::PLUGIN_ID);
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
