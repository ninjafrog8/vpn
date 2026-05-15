use std::env;

use anyhow::anyhow;
use route_manager::{AsyncRouteManager, Route};
use tokio::io::AsyncReadExt;
use tun_rs::DeviceBuilder;
use vpn::{client::run_client, conf::read_conf};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let conf = read_conf()?;

    let args: Vec<String> = env::args().collect();

    if args.len() != 3 {
        return Err(anyhow::anyhow!("invalid number of arguments"));
    }

    if args[2] != "start" {
        return Err(anyhow::anyhow!("command not recognised"));
    }

    match args[1].as_str() {
        "client" => run_client(conf).await,
        "server" => run_client(conf).await,
        _ => return Err(anyhow!("Command not recognised")),
    }
}
