use std::sync::Arc;

use anyhow::Result;
use ipnet::Ipv4Net;
use route_manager::{AsyncRouteManager, Route};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::parse_packet::{IpHeader, PacketData, ParsedPacket, ProtocolLayer};
use crate::server_nat::{Nat, NatKey, Protocol, RelaySocket};
use crate::spoof_packet::{spoof_packet_destination, spoof_packet_source};
use crate::{conf::Conf, routes::cleanup_routes};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};

pub struct ServerService {
    pub tun_device: Arc<AsyncDevice>,
    pub manager: AsyncRouteManager,
    pub global_route: Route,
}

pub async fn server_start(conf: Conf) -> Result<ServerService> {
    // todo may be worth checking if the route already exists

    // # network device
    let ip = "10.0.0.2";

    let net: Ipv4Net = conf.server.subnet.parse()?;

    let tun_device = DeviceBuilder::new()
        .name("LeapVPN")
        .ipv4(ip, 24, None)
        .mtu(1400) // needs to be <1500 so that packet size is not too big when socket is returned
        .build_async()?;

    println!("TUN device created! IP: {}", ip);

    // # routing tables
    let if_index = tun_device.if_index()?;

    let mut route_manager = AsyncRouteManager::new()?;

    let global_route = Route::new(net.addr().to_string().parse()?, net.prefix_len())
        .with_if_index(if_index)
        .with_metric(1);

    // todo this may also needs error handling
    route_manager.add(&global_route).await?;

    Ok(ServerService {
        tun_device: Arc::new(tun_device),
        manager: route_manager,
        global_route: global_route,
    })
}

// // spawned once
// // reads from a relay socket for incoming packets, removing the NAT entry if the connection is closed or an error occurs
// pub async fn recv_loop(table: Arc<RwLock<HashMap<NatKey, NatValue>>>) {
//     let result: anyhow::Result<()> = match &socket {
//         RelaySocket::Tcp(stream) => {
//             let mut buf = [0u8; 1500];
//             loop {
//                 match stream.readable().await {
//                     Err(e) => break Err(e.into()),
//                     Ok(()) => {}
//                 }
//                 match stream.try_read(&mut buf) {
//                     Ok(0) => break Ok(()),
//                     Ok(n) => {
//                         let return_packet = &buf[..n];
//
//                         receive(return_packet, &socket, &key).await;
//                     }
//                     Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
//                     Err(e) => break Err(e.into()),
//                 }
//             }
//         }
//         RelaySocket::Udp(sock) => {
//             let mut buf = [0u8; 1500];
//             loop {
//                 match sock.recv(&mut buf).await {
//                     Ok(n) => {
//                         let return_packet = &buf[..n];
//                         receive(return_packet, &socket, &key).await;
//                     }
//                     Err(e) => break Err(e.into()),
//                 }
//             }
//         }
//     };
//
//     if let Err(e) = result {
//         eprintln!("NAT recv_loop error for {:?}: {}", key, e);
//     }
//
//     // removes the NAT entry
//     table.write().await.remove(&key);
// }

/// send a packet to the destination service through a relay socket
/// will quit if packet is empty. ipv6 is not supported
pub async fn send(
    socket: RelaySocket,
    parsed_packet: ParsedPacket,
    tun: &Arc<AsyncDevice>,
) -> anyhow::Result<()> {
    let IpHeader::IPv4 { contents, .. } = parsed_packet.ip_header else {
        anyhow::bail!("IPv6 not supported");
    };

    // this was a bug as I think it blocks packets like TCP SYN packets
    // if contents.len == 0 {
    //     return Ok(());
    // }

    let payload = spoof_packet_source(parsed_packet, socket.ip, socket.port);

    if let Ok(payload) = payload {
        // let payload = &payload.data[..payload.len];
        println!("Writing payload to service");

        tun.send(&payload).await?;
    } else {
        anyhow::bail!("Failed to spoof packet source: {}", payload.err().unwrap());
    }

    // match &socket {
    // RelaySocket::Tcp(stream) => {
    //     let mut written = 0;
    //     while written < payload.len() {
    //         stream.writable().await?;
    //
    //         println!("Writing payload to service");
    //
    //         // write the payload, however not sure if this will handle ack counters in the
    //         // packet correctly
    //         match stream.try_write(&payload[written..]) {
    //             Ok(n) => written += n,
    //             Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
    //             Err(e) => return Err(e.into()),
    //         }
    //     }
    // }
    // RelaySocket::Udp(sock) => {
    //     sock.send(payload).await?;
    // }
    // }

    Ok(())
}

/// receive a packet from the destination service through a relay socket, and return the spoofed packet data , and the client IP address used, to send to the client through the TUN device
/// does not support IPv6
pub async fn receive(
    packet: ParsedPacket,
    nat: &Nat,
) -> anyhow::Result<(Vec<u8>, std::net::Ipv4Addr)> {
    let (_, dst_ip, _, dst_port, protocol) = match &packet.ip_header {
        IpHeader::IPv4 {
            src_ip,
            dst_ip,
            src_port,
            dst_port,
            protocol,
            ..
        } => (*src_ip, *dst_ip, *src_port, *dst_port, *protocol),
        IpHeader::IPv6 => return Err(anyhow::anyhow!("IPv6 is not supported in NAT table")),
    };

    let socket = RelaySocket {
        ip: dst_ip,
        port: dst_port,
        protocol: match protocol {
            ProtocolLayer::TCP { .. } => Protocol::TCP,
            ProtocolLayer::UDP => Protocol::UDP,
        },
    };
    let key: NatKey = nat
        .get_key(&socket)
        .await
        .ok_or_else(|| anyhow::anyhow!("No NAT entry found for packet from destination service"))?;

    println!(
        "send from {}:{}->{}:{} Packet: {}",
        key.dst_ip,
        key.dst_port,
        key.src_ip,
        key.src_port,
        String::from_utf8_lossy(&packet.data[..packet.length])
    );

    let packet_data = spoof_packet_destination(packet, key.src_ip, key.src_port)?;

    Ok((packet_data, key.src_ip))

    // reverse search to find packet from port
    // create new packet with same contents
    // reinject original src ip/port to packet dst ip/port (so it gets returned correctly)
    // ensure packet src ip/port is from the actual service
}
