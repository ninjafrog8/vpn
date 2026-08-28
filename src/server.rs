use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::{Mutex, RwLock};
use tun_rs::AsyncDevice;

use crate::parse_packet::{IpHeader, ParsedPacket};
use crate::server_nat::Nat;
use crate::server_tun::{ServerService, receive, send, server_start};
use crate::{conf::Conf, routes::cleanup_routes};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};

#[derive(Clone)]
struct Shared {
    nat: Arc<Nat>,
    tun: Arc<AsyncDevice>,
    clients: Arc<RwLock<HashMap<std::net::Ipv4Addr, Arc<Mutex<OwnedWriteHalf>>>>>,
}

async fn server_process(server: &mut ServerService, conf: Conf) -> anyhow::Result<()> {
    let socket = TcpSocket::new_v4()?;

    socket.set_reuseaddr(true)?;
    socket
        .bind(format!("{}", conf.server.location).parse()?)
        .expect(&format!("could not open port at {}", conf.server.location));
    println!(
        "Server up at {}! Waiting for a client...",
        conf.server.location
    );

    // creates a listener which creates tcp streams upon connection
    let listener: TcpListener = socket.listen(10)?;

    let nat = Nat::new(conf.server.subnet)?;
    nat.start();

    let shared = Shared {
        nat: Arc::new(nat),
        tun: Arc::clone(&server.tun_device),
        clients: Arc::new(RwLock::new(HashMap::new())),
    };

    let shared_for_receive = shared.clone();

    tokio::spawn(async move {
        let shared = shared_for_receive;
        let mut destination_service_buffer = [0u8; 1500];

        loop {
            // read from the destination service stream
            match shared.tun.recv(&mut destination_service_buffer).await {
                Ok(n) => {
                    let packet = match ParsedPacket::new(destination_service_buffer.clone(), n) {
                        Ok(packet) => packet,
                        Err(e) => {
                            println!("Error parsing packet from destination service: {}", e);
                            continue;
                        }
                    };
                    let receive_result = receive(packet, &shared.nat).await;

                    match receive_result {
                        Ok((outbound_packet, client_ip)) => {
                            verbose_println!(
                                "Sending returned packet of {} bytes to client",
                                outbound_packet.len()
                            );

                            let client_stream = {
                                let clients = shared.clients.read().await;
                                clients.get(&client_ip).cloned()
                            };

                            if client_stream.is_none() {
                                println!("No client found for IP: {}", client_ip);
                                continue;
                            }

                            let client_stream = client_stream.unwrap();
                            let mut stream_guard = client_stream.lock().await;

                            if let Err(e) =
                                stream_guard.write_u16(outbound_packet.len() as u16).await
                            {
                                println!("Error sending returned packet to client: {}", e);
                                continue;
                            }

                            if let Err(e) = stream_guard.write_all(&outbound_packet).await {
                                println!("Error sending returned packet to client: {}", e);
                                continue;
                            }
                        }
                        Err(e) => {
                            println!("Error processing packet from destination service: {}", e);
                        }
                    }
                }
                Err(e) => {
                    println!("Error reading from destination service: {}", e);
                    break;
                }
            }
        }
    });

    loop {
        // accept a new connection and create a stream for it
        let (stream, addr) = listener.accept().await?;
        stream.set_nodelay(true)?;
        println!("Client connected from {}", addr);

        // split the tcp stream into read and write halves
        let (mut stream_read, stream_write) = stream.into_split();

        let shared = shared.clone();

        let stream_write_arc = Arc::new(Mutex::new(stream_write));

        tokio::spawn(async move {
            let mut client_buffer = [0u8; 1500];

            loop {
                let n = match stream_read.read_u16().await {
                    Ok(n) => n as usize,
                    Err(e) => {
                        println!("Error reading from client {}: {}", addr, e);
                        break;
                    }
                };

                if n > client_buffer.len() {
                    println!(
                        "Received packet size {} from client {} exceeds buffer size {}",
                        n,
                        addr,
                        client_buffer.len()
                    );
                    break;
                }

                if let Err(e) = stream_read.read_exact(&mut client_buffer[..n]).await {
                    println!("Error reading from client {}: {}", addr, e);
                    break;
                }

                let packet = match ParsedPacket::new(client_buffer.clone(), n) {
                    Ok(packet) => packet,
                    Err(e) => {
                        println!("Error parsing packet from client {}: {}", addr, e);
                        continue;
                    }
                };

                // insert packet into NAT
                let put_result = shared.nat.put(&packet).await;

                match put_result {
                    Err(e) => println!("NAT error for packet from {}: {}", addr, e),
                    Ok((socket, is_new_connection)) => {
                        // this could be simplified by moving it up, by force reading the
                        // first packet when the client first connects
                        if is_new_connection {
                            // virtual ip
                            let client_ip = match &packet.ip_header {
                                IpHeader::IPv4 { src_ip, .. } => *src_ip,
                                IpHeader::IPv6 => {
                                    println!("IPv6 is not supported yet.");
                                    continue;
                                }
                            };
                            let result = shared
                                .clients
                                .write()
                                .await
                                .insert(client_ip, Arc::clone(&stream_write_arc));

                            if result.is_none() {
                                println!(
                                    "New connection from client {} with virtual IP {}",
                                    addr, client_ip
                                );
                                verbose_println!(
                                    "Added client {} with virtual IP {} to clients map",
                                    addr,
                                    client_ip
                                )
                            }
                        }

                        let outcome = send(socket, packet, &shared.tun).await;
                        if let Err(e) = outcome {
                            println!("Error sending packet to destination service: {}", e);
                        }
                    }
                }

                // display receieved data
                verbose_println!("Received packet of {} bytes from client", n);
            }
        });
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
    cleanup_routes(&mut server.manager, &vec![server.global_route]).await;
    return Ok(());
}
