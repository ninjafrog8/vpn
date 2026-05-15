use anyhow::Result;
use route_manager::{AsyncRouteManager, Route};
use tun_rs::{AsyncDevice, DeviceBuilder};
use vpn::conf::Conf;

pub async fn cleanup(manager: &mut AsyncRouteManager, route: &Route) {
    if let Err(e) = manager.delete(route).await {
        eprintln!("WARNING: Failed to delete route: {}", e);
    }
}

pub async fn cleanup_routes(manager: &mut AsyncRouteManager, routes: &Vec<Route>) {
    println!("Cleaning up routes");

    for route in routes {
        cleanup(manager, route).await;
    }
}

pub struct ClientService {
    pub tun_device: AsyncDevice,
    pub manager: AsyncRouteManager,
    pub global_route: Route,
}

pub async fn client_start(conf: Conf) -> Result<ClientService> {
    // # network device
    let ip = "10.0.0.1";
    let tun_device = DeviceBuilder::new()
        .name("LeapVPN")
        .ipv4(ip, 24, None)
        .mtu(1400)
        .build_async()?;

    println!("TUN device created! IP: {}", ip);

    println!("Conf: {}, {}", conf.client.location, conf.server.location);

    // # routing tables
    let if_index = tun_device.if_index()?;

    let mut route_manager = AsyncRouteManager::new()?;

    let global_route = Route::new("0.0.0.0".parse()?, 0)
        .with_if_index(if_index)
        .with_metric(1);

    route_manager.add(&global_route).await?;

    Ok(ClientService {
        tun_device,
        manager: route_manager,
        global_route: global_route,
    })
}
