use dragonfruit_plugin_sdk::serve;
use peopoly_noir::{ops::NoirOps, NoirPlugin};

fn main() -> std::io::Result<()> {
    let plugin = NoirPlugin { ops: NoirOps::default() };
    serve(std::io::stdin().lock(), std::io::stdout().lock(), &plugin, &plugin, None)
}
