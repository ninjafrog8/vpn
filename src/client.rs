use std::sync::Arc;

use anyhow::{Context, Result};
use default_net::interface::get_default_interface_index;
use route_manager::{AsyncRouteManager, Route};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpSocket, TcpStream},
};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::{
    conf::Conf,
    parse_packet::{ParsedPacket, should_display},
    routes::cleanup_routes,
};

pub struct ClientService {
    tun_device: Arc<AsyncDevice>,
    manager: AsyncRouteManager,
    routes: Vec<Route>,
}

async fn client_start(conf: Conf) -> Result<ClientService> {
    // todo may be worth checking if the route already exists

    // # network device
    let ip = "10.0.0.1";
    let tun_device: AsyncDevice = DeviceBuilder::new()
        .name("LeapVPN")
        .ipv4(ip, 24, None)
        .mtu(1400)
        .build_async()?;

    println!("TUN device created! IP: {}", ip);

    // # routing tables
    let if_index = tun_device.if_index()?;

    let mut route_manager = AsyncRouteManager::new()?;

    // let default_gateway = get_default_gateway()
    //     .map_err(|e| anyhow::anyhow!("Failed to get default gateway: {}", e))?;
    // let physical_if_index = default_gateway.interface_index;

    let physical_interface_index = get_default_interface_index()
        .ok_or_else(|| anyhow::anyhow!("Failed to get default interface"))?;

    let server_ip = conf
        .server
        .location
        .split(':')
        .next()
        .ok_or(anyhow::anyhow!("Malformed server location in conf"))?
        .parse()?;

    verbose_println!("{}", server_ip);

    let server_route = Route::new(server_ip, 32).with_if_index(physical_interface_index);

    route_manager
        .add(&server_route)
        .await
        .context("Failed to add server /32 route")?;

    // good for testing
    // let global_route = Route::new("1.1.1.1".parse()?, 32)
    //     .with_if_index(if_index)
    //     .with_metric(1);
    // // todo this may also needs error handling
    // route_manager.add(&global_route).await?;

    // apparently safer
    let global_route_1 = Route::new("0.0.0.0".parse()?, 1)
        .with_if_index(if_index)
        .with_metric(1);
    let global_route_2 = Route::new("128.0.0.0".parse()?, 1)
        .with_if_index(if_index)
        .with_metric(1);

    route_manager
        .add(&global_route_1)
        .await
        .context("Failed to add 0.0.0.0/1 route")?;
    route_manager
        .add(&global_route_2)
        .await
        .context("Failed to add 128.0.0.0/1 route")?;

    println!("Routing tables set up! Server route: {}", server_route);

    Ok(ClientService {
        tun_device: Arc::new(tun_device),
        manager: route_manager,
        routes: vec![global_route_1, global_route_2, server_route],
    })
}

async fn client_process(client: &mut ClientService, conf: Conf) -> anyhow::Result<()> {
    let socket = TcpSocket::new_v4()?;
    println!("Client up. Supposed to use {}", conf.client.location);

    // open tcp connection at server
    let stream: TcpStream = socket.connect(conf.server.location.parse()?).await?;
    stream.set_nodelay(true)?;

    // split the tcp stream into read and write halves
    let (mut tcp_read, mut tcp_write) = stream.into_split();

    let device_read = Arc::clone(&client.tun_device);
    let device_write = Arc::clone(&client.tun_device);

    let mut read_tun = tokio::spawn(async move {
        // buffer of packets read from TUN device
        let mut tun_buf = [0u8; 1500];
        loop {
            // checks if any packets captured from TUN, and writes them to the server
            let n = match device_read.recv(&mut tun_buf).await {
                Ok(n) => n,
                Err(e) => {
                    println!("Error reading from TUN device: {}", e);
                    return Err(e.into());
                }
            };

            let packet = &tun_buf[..n];

            if let Ok(p) = ParsedPacket::new(tun_buf, n) {
                if should_display(&p) {
                    verbose_println!(
                        "Sending packet of {} bytes to server:\n  ({})",
                        n,
                        p.display()
                    );

                    if let Err(e) = tcp_write.write_u16(n as u16).await {
                        println!("Error writing to server: {}", e);
                        return Err(e.into());
                    }

                    if let Err(e) = tcp_write.write_all(packet).await {
                        println!("Error writing to server: {}", e);
                        return Err(e.into());
                    }
                }
            }
        }
    });

    let mut read_server = tokio::spawn(async move {
        // buffer of packets read from stream (from server)
        let mut net_buf = [0u8; 1500];

        loop {
            // reads any packets from the server
            let n = match tcp_read.read_u16().await {
                Ok(n) => n as usize,
                Err(e) => {
                    println!("Error reading from server: {}", e);
                    return Err(e.into());
                }
            };

            if n > net_buf.len() {
                println!(
                    "Received packet size {} exceeds buffer size {}",
                    n,
                    net_buf.len()
                );
                return Err(anyhow::anyhow!("Received packet size exceeds buffer size"));
            }

            match tcp_read.read_exact(&mut net_buf[..n]).await {
                Ok(n) => n,
                Err(e) => {
                    println!("Error reading from server: {}", e);
                    return Err(e.into());
                }
            };

            if n == 0 {
                println!("End");
                return Ok(());
            }

            verbose_println!("Received packet of {} bytes from server", n);

            let packet = &net_buf[..n];
            if let Err(e) = device_write.send(packet).await {
                println!("Error sending packet to TUN device: {}", e);
                return Err(e.into());
            }
        }
    });

    let result = tokio::select! {
        res = &mut read_tun => res.map_err(anyhow::Error::from).and_then(|r| r),
        res = &mut read_server => res.map_err(anyhow::Error::from).and_then(|r| r),
    };

    read_tun.abort();
    read_server.abort();

    result
}

pub async fn run_client(conf: Conf) -> Result<()> {
    let mut client = client_start(conf.clone()).await?;

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            println!("Ctrl+C detected!");
        }
        result = client_process(&mut client, conf.clone()) => {
            result.unwrap_or_else(|e| {
                println!("Error in client process: {}", e);
            });
        }
    }

    println!("Exiting...");
    cleanup_routes(&mut client.manager, &client.routes).await;
    return Ok(());
}
