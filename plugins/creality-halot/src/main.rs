use std::time::Duration;

use creality_halot::{config, ops::HalotOps, HalotPlugin};
use dragonfruit_plugin_sdk::serve;

fn main() -> std::io::Result<()> {
    let plugin = HalotPlugin {
        ops: HalotOps::new(Box::new(config::password_for), Duration::from_secs(8)),
    };
    // DragonFruit shares layers through this file while slicing; it is unset otherwise.
    let mut ring = match std::env::var_os("DF_PLUGIN_RING") {
        Some(path) => {
            let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
            // SAFETY: DragonFruit creates the file for this process and is its only other
            // user; the SDK's slot states keep the two sides apart.
            Some(unsafe { memmap2::MmapMut::map_mut(&file) }?)
        }
        None => None,
    };
    serve(std::io::stdin().lock(), std::io::stdout().lock(), &plugin, &plugin, ring.as_deref_mut())
}
