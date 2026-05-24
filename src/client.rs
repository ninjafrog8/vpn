use anyhow::Result;
use route_manager::{AsyncRouteManager, Route};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpSocket, TcpStream},
    stream,
};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::{
    conf::{self, Conf},
    parse_packet::{Packet, is_packet_important},
    routes::cleanup_routes,
};

pub struct ClientService {
    tun_device: AsyncDevice,
    manager: AsyncRouteManager,
    global_route: Route,
}

async fn client_start(conf: Conf) -> Result<ClientService> {
    // todo may be worth checking if the route already exists

    // # network device
    let ip = "10.0.0.1";
    let tun_device = DeviceBuilder::new()
        .name("LeapVPN")
        .ipv4(ip, 24, None)
        .mtu(1400)
        .build_async()?;

    println!("TUN device created! IP: {}", ip);

    // # routing tables
    let if_index = tun_device.if_index()?;

    let mut route_manager = AsyncRouteManager::new()?;

    let global_route = Route::new("198.18.0.0".parse()?, 15)
        .with_if_index(if_index)
        .with_metric(1);

    // todo this may also needs error handling
    route_manager.add(&global_route).await?;

    Ok(ClientService {
        tun_device,
        manager: route_manager,
        global_route: global_route,
    })
}

async fn client_process(client: &mut ClientService, conf: Conf) -> anyhow::Result<()> {
    let socket = TcpSocket::new_v4()?;
    socket
        .bind(format!("{}", conf.client.location).parse()?)
        .expect("could not connect to server");
    println!("Client up at {}", conf.client.location);

    let mut stream: TcpStream = socket.connect(conf.server.location.parse()?).await?;

    let (mut tcp_read, mut tcp_write) = stream.into_split();

    let mut count = 0;

    loop {
        let mut tun_buf = [0u8; 1500];
        let mut net_buf = [0u8; 1500];

        tokio::select! {

            response = client.tun_device.recv(&mut tun_buf) => {

                if count > 100 {
                    break Err(anyhow::anyhow!("too many packets"));
                }

                let n = response?;

                let packet = &tun_buf[..n];

                match Packet::new(tun_buf, n) {
                    Ok(p) => {
                        if is_packet_important(&p) {
                            println!("{}", p.display());
                        }
                    }
                    Err(e) => println!("parse error: {}", e),
                }

                tcp_write.write_all(packet).await?;

                count += 1;
            }

            response = tcp_read.read(&mut net_buf) => {
                let n = response?;
                if n == 0 {
                    println!("End");
                    break Ok(());
                }

                // println!(
                //     "Recieved packet {} from server",
                //     String::from_utf8_lossy(&net_buf)
                // );
            }
        }
    }
}

pub async fn run_client(conf: Conf) -> Result<()> {
    let mut client = client_start(conf.clone()).await?;

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            println!("Ctrl+C detected!");
        }
        result = client_process(&mut client, conf.clone()) => {
            result?;
        }
    }

    println!("Exiting...");
    cleanup_routes(&mut client.manager, &vec![client.global_route]).await;
    return Ok(());
}
