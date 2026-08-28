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

    let payload = spoof_packet_source(parsed_packet, socket.ip, socket.port);

    if let Ok(payload) = payload {
        println!("Writing payload to service");

        tun.send(&payload).await?;
    } else {
        anyhow::bail!("Failed to spoof packet source: {}", payload.err().unwrap());
    }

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
        "Preparing packet with {} bytes for route: {}:{}->{}:{}",
        packet.length, key.dst_ip, key.dst_port, key.src_ip, key.src_port,
    );

    let packet_data = spoof_packet_destination(packet, key.src_ip, key.src_port)?;

    Ok((packet_data, key.src_ip))
}
