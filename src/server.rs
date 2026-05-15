use anyhow::Result;
use route_manager::{AsyncRouteManager, Route};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::{conf::Conf, routes::cleanup_routes};

pub struct ServerService {}

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};

async fn server_start(conf: Conf) -> Result<ServerService> {
    println!("Conf: {}, {}", conf.client.location, conf.server.location);

    Ok(ServerService {})
}

async fn server_process(server: &mut ServerService, conf: Conf) -> anyhow::Result<()> {
    let socket = TcpSocket::new_v4()?;
    socket
        .bind(format!("{}", conf.server.location).parse()?)
        .expect(format!("could not open port at {}", conf.server.location).as_str());
    println!(
        "Server up at {}! Waiting for a client...",
        conf.server.location
    );

    let listener: TcpListener = socket.listen(10)?;

    loop {
        let (mut stream, addr) = listener.accept().await?;
        println!("Client connected from {}", addr);

        let mut buffer = [0; 1024];
        let bytes_read = stream.read(&mut buffer).await?;

        println!(
            "Received from client: {}",
            String::from_utf8_lossy(&buffer[..bytes_read])
        );

        // Echo back
        stream.write_all(&buffer[..bytes_read]).await?;
    }
}

pub async fn run_server(conf: Conf) -> Result<()> {
    let mut server = server_start(conf.clone()).await?;

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {
            println!("Ctrl+C detected!");
        }
        result = server_process(&mut server, conf.clone()) => {
            result?;
        }
    }

    println!("Exiting...");
    return Ok(());
}
