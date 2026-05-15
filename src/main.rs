pub mod routes;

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
    Ok(())
}
