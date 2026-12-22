use creality_halot::cxdlp::{largest_area, preview_png, settings_from, CxdlpEncoder, Line, Reader};
use dragonfruit_plugin_sdk::{encode_runs, EncodeStart, Encoder, LayerRef, Run, SlotKind};
use serde_json::{json, Value};

const W: usize = 200;
const H: usize = 90;

fn material() -> Value {
    json!({ "material": {
        "normalExposureSec": 3, "bottomExposureSec": 30, "bottomLayerCount": 6,
        "liftDistanceMm": 7, "liftSpeedMmMin": 60, "retractSpeedMmMin": 60
    } })
}

fn job(metadata: Value) -> Value {
    json!({
        "source_width_px": W, "source_height_px": H, "build_width_mm": 192.0, "build_depth_mm": 120.0,
        "layer_height_mm": 0.05, "metadata_json": metadata.to_string(),
    })
}

fn runs(img: &[u8]) -> Vec<u8> {
    let runs: Vec<Run> =
        img.chunk_by(|a, b| a == b).map(|c| Run { length: c.len() as u32, value: c[0] }).collect();
    encode_runs(&runs)
}

fn encode(layers: &[Vec<u8>], path: &std::path::Path) -> Result<u64, String> {
    let mut e = CxdlpEncoder::default();
    e.begin(EncodeStart { format: ".cxdlp", layers: layers.len() as u32, job: &job(material()) })?;
    for (i, img) in layers.iter().enumerate() {
        let bytes = runs(img);
        e.layer(LayerRef {
            index: i as u32, tank: 0, kind: SlotKind::Rle, width: W as u32, height: H as u32, bytes: &bytes,
        })?;
    }
    e.finish(path)
}

/// An asymmetric shape with gray edges, an empty layer, a full one, and noise.
fn layers() -> Vec<Vec<u8>> {
    let mut l = vec![0u8; W * H];
    for y in 10..70 {
        for x in 5..20 {
            l[y * W + x] = if x == 5 { 102 } else { 255 };
        }
    }
    for y in 60..70 {
        l[y * W + 20..y * W + 150].fill(255);
    }
    let mut seed = 1u32;
    let noise = (0..W * H)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            if seed >> 30 == 0 { (seed >> 20) as u8 } else { 0 }
        })
        .collect();
    vec![l, vec![0; W * H], vec![255; W * H], noise]
}

#[test]
fn layers_survive_a_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.cxdlp");
    let layers = layers();
    let bytes = encode(&layers, &path).unwrap();
    let data = std::fs::read(&path).unwrap();
    assert_eq!(bytes, data.len() as u64);

    let mut r = Reader::open(&path).unwrap();
    assert_eq!((r.layers, r.header.width, r.header.height), (4, W, H));
    assert_eq!(r.header.settings, settings_from(&material()).unwrap());
    for (i, want) in layers.iter().enumerate() {
        assert!(&r.next_layer().unwrap() == want, "layer {i} changed");
    }

    // XOR over signed bytes, checked with a different method from the writer's.
    let sum = data[..data.len() - 4].iter().fold(0i32, |s, &b| s ^ (b as i8 as i32));
    assert_eq!(data[data.len() - 4..], sum.to_be_bytes());

    // DragonFruit asks for previews counting from 1.
    for (i, want) in layers.iter().enumerate() {
        let png = preview_png(&path, i as u32 + 1).unwrap();
        let mut r = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut img = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut img).unwrap();
        assert!(&img == want, "preview {i}");
    }
    assert!(preview_png(&path, 0).is_err() && preview_png(&path, 5).is_err());
}

#[test]
fn header_matches_the_known_layout() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.cxdlp");
    encode(&layers(), &path).unwrap();
    let data = std::fs::read(&path).unwrap();
    assert_eq!(&data[..31], b"\0\0\0\x09CXSW3DV2\0\0\x02\0\0\0\x06CL-89\0\0\x04\0\xc8\0\x5a");
    // Offsets of the size text and settings in the file the Halot Sky printed.
    assert_eq!(&data[363413..363429], b"\0\0\0\x0c\x001\x009\x002\0.\x000\x000");
    let settings: Vec<u16> =
        data[363459..363481].chunks(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect();
    assert_eq!(settings, [3, 1, 30, 6, 7, 1, 7, 1, 1, 255, 255]);
}

#[test]
fn area_is_the_largest_region_with_diagonals_joined() {
    let l = |x, y0, y1, gray| Line { y0, y1, x, gray };
    assert_eq!(largest_area(&[]), 0);
    // Two regions: 10 pixels, and 3 + 4 joined only at a corner.
    assert_eq!(largest_area(&[l(0, 0, 9, 255), l(5, 0, 2, 255), l(6, 3, 6, 90)]), 10);
    assert_eq!(largest_area(&[l(0, 0, 4, 255), l(5, 0, 2, 255), l(6, 3, 6, 90)]), 7);
    // Gray changes do not split a region; a gap does.
    assert_eq!(largest_area(&[l(0, 0, 4, 255), l(0, 5, 6, 90), l(0, 8, 9, 255)]), 7);
}

#[test]
fn fractions_of_a_second_are_refused() {
    let mut m = material();
    m["material"]["normalExposureSec"] = json!(2.5);
    let e = settings_from(&m).unwrap_err();
    assert!(e.contains("2.5 s") && e.contains("whole seconds"), "{e}");
    m["material"]["normalExposureSec"] = json!(0);
    assert!(settings_from(&m).is_err());
    m["material"]["normalExposureSec"] = Value::Null;
    assert!(settings_from(&m).is_err());
}

#[test]
fn motion_rounds_to_the_gentler_value() {
    let mut m = material();
    m["material"]["liftDistanceMm"] = json!(6.2);
    m["material"]["liftSpeedMmMin"] = json!(170);
    m["material"]["retractSpeedMmMin"] = json!(30);
    let s = settings_from(&m).unwrap();
    assert_eq!((s.lift_mm, s.lift_mm_s, s.retract_mm_s), (7, 2, 1));
}

#[test]
fn incomplete_jobs_fail() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = CxdlpEncoder::default();
    e.begin(EncodeStart { format: ".cxdlp", layers: 2, job: &job(material()) }).unwrap();
    assert!(e.finish(&dir.path().join("x.cxdlp")).is_err(), "missing layers");
    e.begin(EncodeStart { format: ".cxdlp", layers: 1, job: &job(material()) }).unwrap();
    let short = runs(&[255; 50]);
    let layer = |index, bytes| LayerRef { index, tank: 0, kind: SlotKind::Rle, width: 0, height: 0, bytes };
    assert!(e.layer(layer(0, &short)).is_err(), "short layer");
    assert!(e.layer(layer(3, &short)).is_err(), "beyond the last layer");
    let full = runs(&vec![255; W * H]);
    e.layer(layer(0, &full)).unwrap();
    assert!(e.layer(layer(0, &full)).is_err(), "sent twice");
}
