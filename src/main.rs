use std::env;

use anyhow::anyhow;
use vpn::server::run_server;
use vpn::{client::run_client, conf::read_conf};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let conf = read_conf()?;

    let args: Vec<String> = env::args().collect();

    if args.len() != 3 {
        return Err(anyhow::anyhow!("invalid number of arguments"));
    }

    if args[2] != "start" {
        return Err(anyhow::anyhow!("Command verb not recognised"));
    }

    match args[1].as_str() {
        "client" => run_client(conf).await,
        "server" => run_server(conf).await,
        _ => return Err(anyhow!("Command not recognised")),
    }
}
