//! DragonFruit sideloaded plugin for Creality Halot resin printers.
//!
//! - [`token`]: password → authentication token
//! - [`client`]: the Halot WebSocket protocol (TCP 18188)
//! - [`cxdlp`]: the Halot Sky's file format
//! - [`ops`]: DragonFruit network operations mapped onto the client
//! - [`config`]: where the user keeps each printer's network password

pub mod client;
pub mod config;
pub mod cxdlp;
pub mod ops;
pub mod token;

use dragonfruit_plugin_sdk::{Capability, Encoder, FormatDecl, PluginCapabilities, PluginIdentity};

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
        vec![Capability::NetworkOperations, Capability::SlicerEncoder]
    }
    fn formats(&self) -> Vec<FormatDecl> {
        vec![FormatDecl { ext: ".cxdlp".to_string() }]
    }
}

impl PluginCapabilities for HalotPlugin {
    fn network(&self, request: serde_json::Value) -> (u16, serde_json::Value) {
        self.ops.handle(&request)
    }
    fn encoder(&self) -> Option<Box<dyn Encoder>> {
        Some(Box::<cxdlp::CxdlpEncoder>::default())
    }
    fn preview(&self, archive: &std::path::Path, layer: u32) -> Result<Vec<u8>, String> {
        cxdlp::preview_png(archive, layer)
    }
}
