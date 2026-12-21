//! Runs the subnet discovery the way DragonFruit's panel does (batches of 96).
//! Read-only: TCP connect plus VERSION_CHECK.
use std::time::Duration;
use creality_halot::{config, ops::HalotOps};
use serde_json::json;

fn main() {
    let ops = HalotOps::new(Box::new(config::password_for), Duration::from_secs(8));
    let mut start = 0u64;
    loop {
        let t = std::time::Instant::now();
        let (code, body) = ops.handle(&json!({
            "operation": "discover", "scanScope": "subnet", "progressive": true,
            "batchStart": start, "batchSize": 96, "probeTimeoutMs": 1200, "ports": [80, 8080],
        }));
        println!("{code} in {:?}: devices={} next={} done={}", t.elapsed(), body["devices"], body["nextBatchStart"], body["done"]);
        if code != 200 || body["done"] == true { break; }
        start = body["nextBatchStart"].as_u64().unwrap();
    }
}
