//! The built plugin binary, driven over stdio the way DragonFruit's host does:
//! hello → ready, a network request or a slice, shutdown.

#[path = "support/fake_halot.rs"]
#[allow(dead_code)]
mod fake_halot;

use std::process::{Command, Stdio};

use creality_halot::cxdlp::Reader;
use dragonfruit_plugin_sdk::{
    encode_runs, init_ring, publish_slot, read_frame, write_frame, FrameKind, HostMessage, PluginMessage,
    RingLayout, Run, SlotKind, Transport, PROTOCOL_VERSION,
};
use fake_halot::{Behaviour, FakeHalot};
use serde_json::json;

/// The built plugin, or the one named in `DF_PLUGIN_BIN` (used to test a packaged binary).
fn plugin_binary() -> std::ffi::OsString {
    std::env::var_os("DF_PLUGIN_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_creality-halot").into())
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
    let fake = FakeHalot::start(Behaviour { password: "secret1".into(), ..Default::default() });
    let dir = std::env::temp_dir().join(format!("halot-proc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("printers.json");
    std::fs::write(&config, json!({ "passwords": { "*": "secret1" } }).to_string()).unwrap();

    let mut child = Command::new(plugin_binary())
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
            assert_eq!(capabilities, vec![
                dragonfruit_plugin_sdk::Capability::NetworkOperations,
                dragonfruit_plugin_sdk::Capability::SlicerEncoder,
            ]);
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

/// A whole slice at the Halot Sky's resolution, with layers passed through shared memory
/// as DragonFruit does, then a preview of the result.
#[test]
fn slices_through_shared_memory() {
    const W: usize = 3840;
    const H: usize = 2400;
    let dir = tempfile::tempdir().unwrap();
    let ring_path = dir.path().join("ring");
    let layout = RingLayout::new(4, 1 << 20);
    let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&ring_path).unwrap();
    file.set_len(layout.bytes_needed() as u64).unwrap();
    // SAFETY: only this test and the plugin it starts use the file.
    let mut ring = unsafe { memmap2::MmapMut::map_mut(&file) }.unwrap();
    init_ring(&mut ring, layout).unwrap();

    let mut child = Command::new(plugin_binary())
        .env("DF_PLUGIN_RING", &ring_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    send(&mut stdin, &HostMessage::Hello {
        proto: PROTOCOL_VERSION,
        transport: Transport::Shm,
        app_version: "0.3.3".into(),
    });
    assert!(matches!(recv(&mut stdout), PluginMessage::Ready { .. }));

    // Each layer is a rectangle that moves, so a mix-up or a flip shows.
    let images: Vec<Vec<u8>> = (0..6)
        .map(|i| {
            let mut img = vec![0u8; W * H];
            for y in 100 + i * 50..900 {
                img[y * W + 300..y * W + 700 + i * 400].fill(255 - i as u8);
            }
            img
        })
        .collect();
    let metadata = json!({ "material": {
        "normalExposureSec": 3, "bottomExposureSec": 30, "bottomLayerCount": 2,
        "liftDistanceMm": 7, "liftSpeedMmMin": 60, "retractSpeedMmMin": 60
    } });
    send(&mut stdin, &HostMessage::EncodeBegin {
        id: 1,
        format: ".cxdlp".into(),
        layers: images.len() as u32,
        job: json!({
            "source_width_px": W, "source_height_px": H, "build_width_mm": 192.0, "build_depth_mm": 120.0,
            "layer_height_mm": 0.05, "metadata_json": metadata.to_string(),
        }),
    });
    // DragonFruit sends layers as its threads finish them, so not in order.
    for (n, i) in [2, 0, 1, 5, 3, 4].into_iter().enumerate() {
        let img = &images[i];
        let runs: Vec<Run> =
            img.chunk_by(|a, b| a == b).map(|c| Run { length: c.len() as u32, value: c[0] }).collect();
        let bytes = encode_runs(&runs);
        let (index, slot) = (i as u32, n as u32 % 4);
        publish_slot(&mut ring, &layout, slot, SlotKind::Rle, index, 0, &bytes, W as u32, H as u32).unwrap();
        send(&mut stdin, &HostMessage::EncodeLayer {
            id: 1, index, tank: 0, slot, kind: SlotKind::Rle, bytes: bytes.len() as u64,
        });
        loop {
            match recv(&mut stdout) {
                PluginMessage::SlotFree { slot: freed } => {
                    assert_eq!(freed, slot);
                    break;
                }
                PluginMessage::Progress { .. } => {}
                other => panic!("expected slotFree, got {other:?}"),
            }
        }
    }
    let out = dir.path().join("out.cxdlp");
    send(&mut stdin, &HostMessage::EncodeEnd { id: 1, output: out.display().to_string() });
    let bytes = loop {
        match recv(&mut stdout) {
            PluginMessage::EncodeDone { bytes, .. } => break bytes,
            PluginMessage::Progress { .. } => {}
            other => panic!("expected encodeDone, got {other:?}"),
        }
    };
    assert_eq!(bytes, std::fs::metadata(&out).unwrap().len());

    let mut r = Reader::open(&out).unwrap();
    assert_eq!(r.layers, images.len());
    for (i, want) in images.iter().enumerate() {
        assert!(&r.next_layer().unwrap() == want, "layer {i} changed");
    }

    send(&mut stdin, &HostMessage::Shutdown);
    assert!(child.wait().unwrap().success());
}
