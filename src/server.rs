use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use route_manager::{AsyncRouteManager, Route};
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::{Mutex, RwLock};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::parse_packet::{IpHeader, ParsedPacket, ProtocolLayer};
use crate::server_nat::{Nat, Protocol, RelaySocket};
use crate::server_tun::{ServerService, receive, send, server_start};
use crate::{conf::Conf, routes::cleanup_routes};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};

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

    let nat: Nat = Nat::new(conf.server.subnet)?;
    nat.start();

    // should use RWLOCK !!
    let nat = Arc::new(Mutex::new(nat));

    let tun_read = Arc::clone(&server.tun_device);
    // let tun_write = Arc::clone(&server.tun_device);
    let nat_for_receive = Arc::clone(&nat);

    let clients: Arc<RwLock<HashMap<std::net::Ipv4Addr, Arc<Mutex<OwnedWriteHalf>>>>> =
        Arc::new(RwLock::new(HashMap::new()));

    let clients_for_receive = Arc::clone(&clients);

    tokio::spawn(async move {
        let mut destination_service_buffer = [0; 1500];

        loop {
            // read from the destination service stream
            match tun_read.recv(&mut destination_service_buffer).await {
                Ok(n) => {
                    let packet = ParsedPacket::new(destination_service_buffer.clone(), n);
                    if let Err(e) = packet {
                        println!("Error parsing packet from destination service: {}", e);
                        continue;
                    }
                    let packet = packet.unwrap();

                    // // virtual ip
                    // let client_ip = match &packet.ip_header {
                    //     IpHeader::IPv4 { dst_ip, .. } => *dst_ip,
                    //     IpHeader::IPv6 => {
                    //         println!("IPv6 is not supported yet.");
                    //         continue;
                    //     }
                    // };

                    let receive_result = {
                        let nat_guard = nat_for_receive.lock().await;
                        receive(packet, &nat_guard).await
                    };

                    match receive_result {
                        Ok((outbound_packet, client_ip)) => {
                            // let outbound_packet = &outbound_packet.data[..outbound_packet.len];
                            println!("Sending returned packet to client: {:?}", outbound_packet);

                            let clients = clients_for_receive.read().await;
                            let stream = clients.get(&client_ip);

                            if stream.is_none() {
                                println!("No client found for IP: {}", client_ip);
                                continue;
                            }

                            let outcome = stream
                                .unwrap()
                                .lock()
                                .await
                                .write_all(&outbound_packet)
                                .await;

                            // let outcome = tun_write.send(&outbound_packet).await;

                            if let Err(e) = outcome {
                                println!("Error sending returned packet to client: {}", e);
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

        // if let Err(e) = stream.write_all(&buffer[..n]).await {
        //     println!("Failed to write to client: {}", e);
        //     break;
        // }
    });

    loop {
        // accept a new connection and create a stream for it
        let (mut stream, addr) = listener.accept().await?;
        println!("Client connected from {}", addr);

        // split the tcp stream into read and write halves
        let (mut stream_read, mut stream_write) = stream.into_split();

        let nat_for_put = Arc::clone(&nat);

        let tun_write2 = Arc::clone(&server.tun_device);

        let clients_for_receive2 = Arc::clone(&clients);

        let mut stream_write_arc = Arc::new(Mutex::new(stream_write));

        tokio::spawn(async move {
            let mut client_buffer = [0; 1500];

            loop {
                // read from the client stream
                match stream_read.read(&mut client_buffer).await {
                    // no data received, so connection is closed
                    Ok(0) => {
                        println!("Client {} disconnected safely.", addr);
                        break;
                    }
                    Ok(n) => {
                        let packet = ParsedPacket::new(client_buffer.clone(), n);
                        if let Err(e) = packet {
                            println!("Error parsing packet from client {}: {}", addr, e);
                            continue;
                        }
                        let packet = packet.unwrap();

                        // insert packet into NAT
                        let put_result = {
                            let nat_guard = nat_for_put.lock().await;
                            nat_guard.put(packet.clone()).await
                        };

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
                                    println!(
                                        "New connection from client {} with virtual IP {}",
                                        addr, client_ip
                                    );
                                    clients_for_receive2
                                        .write()
                                        .await
                                        .insert(client_ip, Arc::clone(&stream_write_arc));
                                    println!(
                                        "Added client {} with virtual IP {} to clients map",
                                        addr, client_ip
                                    )
                                }

                                let outcome = send(socket, packet, &tun_write2).await;
                                if let Err(e) = outcome {
                                    println!("Error sending packet to destination service: {}", e);
                                }
                                // nat.send(current_socket, packet.ip_version).await?;
                            }
                        }

                        // display receieved data
                        println!(
                            "Received from client: {}",
                            String::from_utf8_lossy(&client_buffer[..n])
                        );
                    }
                    Err(e) => {
                        println!("Error reading from client {}: {}", addr, e);
                        break;
                    }
                }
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
