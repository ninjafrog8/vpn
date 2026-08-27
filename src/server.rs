use anyhow::Result;
use route_manager::{AsyncRouteManager, Route};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::server_nat::Nat;
use crate::{conf::Conf, routes::cleanup_routes};

pub struct ServerService {}

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};

async fn server_start(conf: Conf) -> Result<ServerService> {
    Ok(ServerService {})
}

// send a packet to the destination service through a relay socket
// will quit if packet is empty. ipv6 is not supported
pub async fn send(&self, socket: RelaySocket, ip_header: IpHeader) -> anyhow::Result<()> {
    let IpHeader::IPv4 { contents, .. } = ip_header else {
        anyhow::bail!("IPv6 not supported");
    };

    if contents.len == 0 {
        return Ok(());
    }

    let payload = &contents.data[..contents.len];

    match &socket {
        RelaySocket::Tcp(stream) => {
            let mut written = 0;
            while written < payload.len() {
                stream.writable().await?;

                println!("Writing payload to service");

                // write the payload, however not sure if this will handle ack counters in the
                // packet correctly
                match stream.try_write(&payload[written..]) {
                    Ok(n) => written += n,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        RelaySocket::Udp(sock) => {
            sock.send(payload).await?;
        }
    }

    Ok(())
}

async fn server_process(server: &mut ServerService, conf: Conf) -> anyhow::Result<()> {
    let socket = TcpSocket::new_v4()?;

    socket.set_reuseaddr(true)?;
    socket
        .bind(format!("{}", conf.server.location).parse()?)
        .expect(format!("could not open port at {}", conf.server.location).as_str());
    println!(
        "Server up at {}! Waiting for a client...",
        conf.server.location
    );

    // creates a listener which creates tcp streams upon connection
    let listener: TcpListener = socket.listen(10)?;

    let nat: Nat = Nat::new();
    nat.start();

    loop {
        // accept a new connection and create a stream for it
        let (mut stream, addr) = listener.accept().await?;
        println!("Client connected from {}", addr);

        loop {
            let mut buffer = [0; 1500];

            match stream.read(&mut buffer).await {
                // no data received, so connection is closed
                Ok(0) => {
                    println!("Client {} disconnected safely.", addr);
                    break;
                }
                Ok(bytes_read) => {
                    // insert packet into NAT

                    match nat.put(buffer.clone(), bytes_read).await {
                        Err(e) => println!("NAT error for packet from {}: {}", addr, e),
                        Ok(_) => {
                            nat.send(current_socket, packet.ip_version).await?;
                        }
                    }

                    // display receieved data
                    println!(
                        "Received from client: {}",
                        String::from_utf8_lossy(&buffer[..bytes_read])
                    );

                    // if let Err(e) = stream.write_all(&buffer[..bytes_read]).await {
                    //     println!("Failed to write to client: {}", e);
                    //     break;
                    // }
                }
                Err(e) => {
                    println!("Error reading from client {}: {}", addr, e);
                    break;
                }
            }
        }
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
