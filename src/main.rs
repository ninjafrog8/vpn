pub mod routes;

use std::env;

use anyhow::anyhow;
use route_manager::{AsyncRouteManager, Route};
use tokio::io::AsyncReadExt;
use tun_rs::DeviceBuilder;
use vpn::{
    client::{client_run, client_start},
    conf::read_conf,
};

use crate::routes::cleanup_routes;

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
        "client" => {
            let mut client = client_start(conf).await?;

            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    println!("Ctrl+C detected!");
                }
                result = client_run(&mut client) => {
                    result?;
                }
            }

            println!("Exiting...");
            cleanup_routes(&mut client.manager, &vec![client.global_route]).await;
            return Ok(());
        }
        "server" => {
            let mut server = client_start(conf).await?;

            tokio::select! {
                _ = tokio::signal::ctrl_c() => {
                    println!("Ctrl+C detected!");
                }
                result = client_run(&mut server) => {
                    result?;
                }
            }

            println!("Exiting...");
            cleanup_routes(&mut server.manager, &vec![server.global_route]).await;
            return Ok(());
        }
        _ => {
            return Err(anyhow!("Command not recognised"));
        }
    }
}
