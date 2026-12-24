//! Builds a `.dfplugin` for this computer's platform only, for local testing.
//!
//! DragonFruit runs `bin/<its own platform>/…` from a package, so a one-platform
//! package installs fine on that platform. Release packages need all three (the
//! SDK's reference packer insists on it).
//!
//! cargo build --release && cargo run --example pack_local
//!
//! The signing seed is created once in `.signing-seed` (gitignored) and reused, because
//! DragonFruit pins a plugin's publisher key on first import.

use std::collections::BTreeMap;
use std::path::Path;

use dragonfruit_plugin_package as pkg;

fn platform() -> &'static str {
    if cfg!(target_os = "windows") { "windows" } else if cfg!(target_os = "macos") { "macos" } else { "linux" }
}

fn seed(path: &Path) -> [u8; 32] {
    if let Ok(bytes) = std::fs::read(path) {
        if let Ok(seed) = <[u8; 32]>::try_from(bytes.as_slice()) {
            return seed;
        }
    }
    let mut seed = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut seed))
        .expect("random seed");
    std::fs::write(path, seed).expect("write seed");
    seed
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let exe = if cfg!(windows) { "creality-halot.exe" } else { "creality-halot" };
    let binary = root.join("target/release").join(exe);
    let binary_bytes = std::fs::read(&binary).expect("build first: cargo build --release");

    let key = pkg::signing_key_from_seed(seed(&root.join(".signing-seed")));
    let read = |name: &str| std::fs::read_to_string(root.join("package").join(name)).unwrap();

    let manifest = pkg::Manifest {
        format_version: pkg::FORMAT_VERSION,
        id: creality_halot::PLUGIN_ID.to_string(),
        name: "Creality Halot".to_string(),
        version: creality_halot::VERSION.to_string(),
        vendor: pkg::Vendor { name: "Community".to_string(), homepage: None },
        min_app_version: "0.3.3".to_string(),
        capabilities: vec![pkg::Capability::NetworkOperations, pkg::Capability::SlicerEncoder],
        entry: pkg::Entry { kind: pkg::EntryKind::Process, proto: pkg::PROTOCOL_VERSION, transport: pkg::Transport::Pipe },
        publisher: pkg::Publisher { key: pkg::publisher_key_for(&key) },
        payload: pkg::PayloadRef { sha256: String::new(), bytes: 0, seal: None },
        formats: vec![pkg::FormatDecl {
            id: "cxdlp".to_string(),
            extensions: vec![".cxdlp".to_string()],
            display_name: Some("Creality Halot Sky (.cxdlp)".to_string()),
            layers: Some(pkg::LayerKind::Rle),
            requires_area_stats: false,
            multi_tank: false,
            format_versions: Vec::new(),
            file_extension_from_version: false,
        }],
        network: Some(pkg::NetworkDecl {
            plugin_id: creality_halot::PLUGIN_ID.to_string(),
            mode: "creality-halot".to_string(),
            display_name: Some("Creality Halot (LAN)".to_string()),
            hostnames: Vec::new(),
            operations: Default::default(),
            remote_materials: None,
            // Halots on Wi-Fi can take over a second to answer.
            monitoring: Some(pkg::NetworkMonitoringDecl {
                busy_response_grace_ms: Some(45_000),
                inconclusive_reachability_max_polls: Some(4),
                ..Default::default()
            }),
        }),
        file_types: Vec::new(),
        printer_presets: serde_json::from_str(&read("presets.json")).unwrap(),
        material_templates: Vec::new(),
        material_settings: serde_json::from_str(&read("material_settings.json")).unwrap(),
        job_metadata_payloads: Vec::new(),
    };

    let mut files = BTreeMap::new();
    files.insert(format!("bin/{}/{exe}", platform()), binary_bytes);
    files.insert("README.md".to_string(), std::fs::read(root.join("README.md")).unwrap());
    files.insert("assets/halot-sky.png".to_string(), std::fs::read(root.join("package/assets/halot-sky.png")).unwrap());
    let payload = pkg::build_payload_zip(&files).expect("payload");
    let bytes = pkg::build_package(&manifest, &payload, None, [0u8; 24], [0u8; 16], &key).expect("package");

    let out = root.join(format!("creality-halot-{}-{}.dfplugin", creality_halot::VERSION, platform()));
    std::fs::write(&out, &bytes).unwrap();
    let inspected = pkg::inspect(&bytes).expect("inspect own package");
    println!("wrote {}", out.display());
    println!("publisher fingerprint: {}", inspected.publisher_fingerprint);
}
