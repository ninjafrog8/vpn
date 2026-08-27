use anyhow::Result;
use route_manager::{AsyncRouteManager, Route};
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

    loop {
        // accept a new connection and create a stream for it
        let (mut stream, addr) = listener.accept().await?;
        println!("Client connected from {}", addr);

        loop {
            let mut client_buffer = [0; 1500];
            let mut destination_service_buffer = [0; 1500];

            tokio::select! {

                // read from the destination service stream
                response = server.tun_device.recv(&mut destination_service_buffer) => {

                    match response {
                        Ok(n) => {
                            let packet = ParsedPacket::new(destination_service_buffer.clone(), n)?;
                            if let Ok(outbound_packet) = receive(packet, &nat).await {
                                let outbound_packet = &outbound_packet.data[..outbound_packet.len];
                                let outcome = server.tun_device.send(outbound_packet).await;
                                if let Err(e) = outcome {
                                    println!("Error sending packet to client: {}", e);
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

                // read from the client stream
                result = stream.read(&mut client_buffer) => {
                    match result {

                        // no data received, so connection is closed
                        Ok(0) => {
                            println!("Client {} disconnected safely.", addr);
                            break;
                        }
                        Ok(n) => {
                            let packet = ParsedPacket::new(client_buffer.clone(), n)?;

                            // insert packet into NAT
                            match nat.put(packet.clone()).await {
                                Err(e) => println!("NAT error for packet from {}: {}", addr, e),
                                Ok(socket) => {
                                    let outcome = send(socket, packet, &server.tun_device).await;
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
    cleanup_routes(&mut server.manager, &vec![server.global_route]).await;
    return Ok(());
}
