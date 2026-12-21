//! DragonFruit sideloaded plugin for Creality Halot resin printers.
//!
//! - [`token`]: password → authentication token
//! - [`client`]: the Halot WebSocket protocol (TCP 18188)
//! - [`ops`]: DragonFruit network operations mapped onto the client
//! - [`config`]: where the user keeps each printer's network password

pub mod client;
pub mod config;
pub mod ops;
pub mod token;

use dragonfruit_plugin_sdk::{Capability, FormatDecl, PluginCapabilities, PluginIdentity};

pub const PLUGIN_ID: &str = "community.creality-halot";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct HalotPlugin {
    pub ops: ops::HalotOps,
}

impl PluginIdentity for HalotPlugin {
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
        // The .cxdlp encoder lands once it is checked against a Halot Box file.
        Vec::new()
    }
}

impl PluginCapabilities for HalotPlugin {
    fn network(&self, request: serde_json::Value) -> (u16, serde_json::Value) {
        self.ops.handle(&request)
    }
}
