pub mod routes;

use route_manager::{AsyncRouteManager, Route};
use tokio::io::AsyncReadExt;
use tun_rs::DeviceBuilder;
use vpn::conf::read_conf;

use crate::routes::{cleanup_routes, client_start};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let conf = read_conf()?;

    let mut client = client_start(conf).await?;

    let run = async {
        let mut v = 0;
        let mut buf = [0u8; 1500];

        loop {
            if v > 100 {
                break Err(anyhow::anyhow!("too many packets"));
            }

            let n = client.tun_device.recv(&mut buf).await?;
            let packet = &buf[..n];

            println!("Captured packet! Size: {} bytes", n);

            if n > 20 {
                println!("Protocol: {}", packet[9]);
            }
            v += 1;
        }
    };

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            println!("Ctrl+C detected!");
        }
        result = run => {
            result?;
        }
    }

    println!("Cleaning up routes...");
    cleanup_routes(&mut client.manager, &vec![client.global_route]).await;
    Ok(())
}
