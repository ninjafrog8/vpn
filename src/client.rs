use anyhow::Result;
use route_manager::{AsyncRouteManager, Route};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::{conf::Conf, routes::cleanup_routes};

pub struct ClientService {
    tun_device: AsyncDevice,
    manager: AsyncRouteManager,
    global_route: Route,
}

async fn client_start(conf: Conf) -> Result<ClientService> {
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

    // todo this also needs error handling
    route_manager.add(&global_route).await?;

    Ok(ClientService {
        tun_device,
        manager: route_manager,
        global_route: global_route,
    })
}

async fn client_run(client: &mut ClientService) -> anyhow::Result<()> {
    let mut count = 0;
    let mut buf = [0u8; 1500];

    loop {
        if count > 100 {
            break Err(anyhow::anyhow!("too many packets"));
        }

        let n = client.tun_device.recv(&mut buf).await?;
        let packet = &buf[..n];

        count += 1;
    }
}

pub async fn run_client(conf: Conf) -> Result<()> {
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
