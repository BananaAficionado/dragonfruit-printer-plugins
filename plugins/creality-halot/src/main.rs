use std::time::Duration;

use creality_halot::{config, ops::HalotOps, HalotPlugin};
use dragonfruit_plugin_sdk::serve;

fn main() -> std::io::Result<()> {
    let plugin = HalotPlugin {
        ops: HalotOps::new(Box::new(config::password_for), Duration::from_secs(8)),
    };
    serve(std::io::stdin().lock(), std::io::stdout().lock(), &plugin, &plugin, None)
}
