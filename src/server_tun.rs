use anyhow::Result;
use ipnet::Ipv4Net;
use route_manager::{AsyncRouteManager, Route};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::parse_packet::IpHeader;
use crate::server_nat::{Nat, RelaySocket};
use crate::{conf::Conf, routes::cleanup_routes};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};

pub struct ServerService {
    pub tun_device: AsyncDevice,
    pub manager: AsyncRouteManager,
    pub global_route: Route,
}

pub async fn server_start(conf: Conf) -> Result<ServerService> {
    // todo may be worth checking if the route already exists

    // # network device
    let ip = "10.0.0.1";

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
        tun_device,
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

// send a packet to the destination service through a relay socket
// will quit if packet is empty. ipv6 is not supported
pub async fn send(socket: RelaySocket, ip_header: IpHeader) -> anyhow::Result<()> {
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

pub async fn receive(packet: &[u8], socket: &RelaySocket, key: &NatKey) {
    println!(
        "send from {}:{}->{}:{} Packet: {}",
        key.dst_ip,
        key.dst_port,
        key.src_ip,
        key.src_port,
        String::from_utf8_lossy(packet)
    )

    // reverse search to find packet from port
    // create new packet with same contents
    // reinject original src ip/port to packet dst ip/port (so it gets returned correctly)
    // ensure packet src ip/port is from the actual service
}
