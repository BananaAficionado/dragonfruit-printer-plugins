//! Read-only check against a real printer: `connect` then `status`.
//! Sends only VERSION_CHECK and GET_PRINT_STATUS; never uploads or starts anything.
//!
//! cargo run --example probe -- 192.168.1.50

use std::time::Duration;

use creality_halot::{config, ops::HalotOps};
use serde_json::json;

fn main() {
    let host = std::env::args().nth(1).expect("usage: probe <printer-ip>");
    let ops = HalotOps::new(Box::new(config::password_for), Duration::from_secs(8));
    for op in ["connect", "status"] {
        let (code, body) = ops.handle(&json!({ "operation": op, "host": host }));
        println!("{op}: {code} {body}");
    }
}
