//! Read-only check of a real printer: discovery, connect, status and file list.
//! Never uploads. `cargo run --example probe -- 192.168.1.60`

use peopoly_noir::ops::NoirOps;
use serde_json::json;

fn main() {
    let host = std::env::args().nth(1).expect("usage: probe <printer ip>");
    let ops = NoirOps::default();
    println!("discover: {}", ops.handle(&json!({ "operation": "discover", "scanScope": "subnet" })).1);
    for op in ["connect", "status", "platesList"] {
        let (code, body) = ops.handle(&json!({ "operation": op, "host": host }));
        println!("{op}: {code} {body}");
    }
}
