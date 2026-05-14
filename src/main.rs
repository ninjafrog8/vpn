use route_manager::{AsyncRouteManager, Route};
use tokio::io::AsyncReadExt;
use tun_rs::DeviceBuilder;

async fn cleanup(manager: &mut AsyncRouteManager, route: &Route) {
    println!("Cleaning up routing tables...");
    if let Err(e) = manager.delete(route).await {
        eprintln!("WARNING: Failed to delete route: {}", e);
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // # network device
    let ip = "10.0.0.1";
    let dev = DeviceBuilder::new()
        .name("UnnamedVPN")
        .ipv4(ip, 24, None)
        .mtu(1400)
        .build_async()?;

    println!("TUN device created! IP: {}", ip);

    // # routing tables
    let if_index = dev.if_index()?;
    let mut route_manager = AsyncRouteManager::new()?;

    let global_route = Route::new("0.0.0.0".parse()?, 0)
        .with_if_index(if_index)
        .with_metric(1);

    route_manager.add(&global_route).await?;

    let mut v = 0;
    let mut buf = [0u8; 1500];
    loop {
        if v > 100 {
            cleanup(&mut route_manager, &global_route).await;
            return Err(anyhow::anyhow!("too many packets"));
        }

        let n = dev.recv(&mut buf).await?;
        let packet = &buf[..n];

        println!("Captured packet! Size: {} bytes", n);

        if n > 20 {
            println!("Protocol: {}", packet[9]);
        }
        v += 1;
    }
}
