//! DragonFruit sideloaded plugin for the Peopoly Phenom Noir.
//!
//! - [`client`]: the printer's ChiTu UDP protocol (port 3000)
//! - [`ops`]: DragonFruit network operations mapped onto the client
//!
//! Slicing uses DragonFruit's built-in `.ctb` encoder; this plugin adds the
//! printer preset and the network side.

pub mod client;
pub mod ops;

use dragonfruit_plugin_sdk::{Capability, FormatDecl, PluginCapabilities, PluginIdentity};

pub const PLUGIN_ID: &str = "community.peopoly-noir";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct NoirPlugin {
    pub ops: ops::NoirOps,
}

impl PluginIdentity for NoirPlugin {
    fn plugin_id(&self) -> &str {
        PLUGIN_ID
    }
    fn version(&self) -> &str {
        VERSION
    }
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability::NetworkOperations]
    }
    fn formats(&self) -> Vec<FormatDecl> {
        Vec::new()
    }
}

impl PluginCapabilities for NoirPlugin {
    fn network(&self, request: serde_json::Value) -> (u16, serde_json::Value) {
        self.ops.handle(&request)
    }
}
