use std::sync::{Arc, RwLock};

use anyhow::Result;
use route_manager::{AsyncRouteManager, Route};
use tokio::sync::Mutex;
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
    let tun_write = Arc::clone(&server.tun_device);
    let nat_for_receive = Arc::clone(&nat);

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

                    let receive_result = {
                        let nat_guard = nat_for_receive.lock().await;
                        receive(packet, &nat_guard).await
                    };

                    if let Ok(outbound_packet) = receive_result {
                        // let outbound_packet = &outbound_packet.data[..outbound_packet.len];
                        println!("Sending returned packet to client: {:?}", outbound_packet);
                        let outcome = tun_write.send(&outbound_packet).await;
                        if let Err(e) = outcome {
                            println!("Error sending returned packet to client: {}", e);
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

        let nat_for_put = Arc::clone(&nat);

        let tun_write2 = Arc::clone(&server.tun_device);

        tokio::spawn(async move {
            let mut client_buffer = [0; 1500];

            loop {
                // read from the client stream
                match stream.read(&mut client_buffer).await {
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
                            Ok(socket) => {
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
