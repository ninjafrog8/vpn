use ipnet::Ipv4Net;
use std::collections::VecDeque;
use std::collections::hash_map::Entry;
use std::sync::Arc;
use std::{collections::HashMap, time::Instant};

use tokio::sync::RwLock;
use tokio::task::JoinHandle;

use crate::parse_packet::{IpHeader, ParsedPacket, ProtocolLayer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Protocol {
    TCP,
    UDP,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct NatKey {
    pub src_ip: std::net::Ipv4Addr,
    pub src_port: u16,
    pub dst_ip: std::net::Ipv4Addr,
    pub dst_port: u16,
    pub protocol: Protocol,
}

// #[derive(Clone)]
// enum RelaySocket {
//     Tcp(Arc<tokio::net::TcpStream>),
//     Udp(Arc<tokio::net::UdpSocket>),
// }

#[derive(Clone)]
struct RelaySocket {
    pub ip: std::net::Ipv4Addr,
    pub port: u16,
    pub protocol: Protocol,
}

struct NatValue {
    pub last_active: Instant,
    pub socket: RelaySocket,
}

pub struct Nat {
    table: Arc<RwLock<HashMap<NatKey, NatValue>>>,
    free_spots: Arc<RwLock<VecDeque<(std::net::Ipv4Addr, u16)>>>,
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

impl Nat {
    pub fn new(subnet: String) -> anyhow::Result<Self> {
        let net: Ipv4Net = subnet.parse()?;
        let addr = net
            .hosts()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No usable IP addresses in subnet"))?;

        let spots = (1..=65535u16)
            .map(|port| (addr, port))
            .collect::<VecDeque<_>>();

        Ok(Self {
            table: Arc::new(RwLock::new(HashMap::new())),
            free_spots: Arc::new(RwLock::new(spots)),
        })
    }

    // should be called on creation of the NAT. Creates an asynchronous process to automatically evict stale connections from the NAT table
    pub fn start(&self) -> JoinHandle<()> {
        let table_clone = Arc::clone(&self.table);
        let spots_clone = Arc::clone(&self.free_spots);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tokio::time::Duration::from_secs(30)).await;

                let mut table = table_clone.write().await;
                let now = Instant::now();

                let mut evicted = Vec::new();

                table.retain(|key, value| {
                    let alive = now.duration_since(value.last_active).as_secs() < 300;
                    if !alive {
                        println!("NAT evicting stale connection: {:?}", key);
                        evicted.push((value.socket.ip, value.socket.port));
                    }
                    alive
                });

                if !evicted.is_empty() {
                    let mut spots = spots_clone.write().await;
                    spots.extend(evicted);
                }
            }
        })
    }

    // reads from a relay socket for incoming packets, removing the NAT entry if the connection is closed or an error occurs
    async fn recv_loop(
        socket: RelaySocket,
        key: NatKey,
        table: Arc<RwLock<HashMap<NatKey, NatValue>>>,
    ) {
        let result: anyhow::Result<()> = match &socket {
            RelaySocket::Tcp(stream) => {
                let mut buf = [0u8; 1500];
                loop {
                    match stream.readable().await {
                        Err(e) => break Err(e.into()),
                        Ok(()) => {}
                    }
                    match stream.try_read(&mut buf) {
                        Ok(0) => break Ok(()),
                        Ok(n) => {
                            let return_packet = &buf[..n];

                            receive(return_packet, &socket, &key).await;
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                        Err(e) => break Err(e.into()),
                    }
                }
            }
            RelaySocket::Udp(sock) => {
                let mut buf = [0u8; 1500];
                loop {
                    match sock.recv(&mut buf).await {
                        Ok(n) => {
                            let return_packet = &buf[..n];
                            receive(return_packet, &socket, &key).await;
                        }
                        Err(e) => break Err(e.into()),
                    }
                }
            }
        };

        if let Err(e) = result {
            eprintln!("NAT recv_loop error for {:?}: {}", key, e);
        }

        // removes the NAT entry
        table.write().await.remove(&key);
    }

    // inserts a packet into the NAT table, creating a new entry and opening a relay socket if necessary, and returning the socket to use
    // currently does not support IPv6
    pub async fn put(
        &self,
        packet_data: [u8; 1500],
        packet_length: usize,
    ) -> anyhow::Result<RelaySocket> {
        let packet = ParsedPacket::new(packet_data, packet_length)?;

        let (src_ip, dst_ip, src_port, dst_port, protocol) = match &packet.ip_version {
            IpHeader::IPv4 {
                src_ip,
                dst_ip,
                src_port,
                dst_port,
                protocol,
                ..
            } => (*src_ip, *dst_ip, *src_port, *dst_port, *protocol),
            IpHeader::IPv6 => return Err(anyhow::anyhow!("IPv6 not supported in NAT table")),
        };

        let key = NatKey {
            src_ip,
            src_port,
            dst_ip,
            dst_port,
            protocol: match protocol {
                ProtocolLayer::TCP { .. } => Protocol::TCP,
                ProtocolLayer::UDP => Protocol::UDP,
            },
        };

        let existing = {
            let mut table = self.table.write().await;
            if let Entry::Occupied(mut e) = table.entry(key) {
                e.get_mut().last_active = Instant::now();
                Some(e.get().socket.clone())
            } else {
                None
            }
        };

        let current_socket = match existing {
            Some(socket) => socket,
            None => {
                let (relay_socket_addr, relay_socket_port) =
                    self.free_spots.write().await.pop_front().ok_or_else(|| {
                        anyhow::anyhow!("No free spots available in NAT table for new connection")
                    })?;
                // let socket: RelaySocket = match protocol {
                //     ProtocolLayer::TCP { .. } => {
                //         let stream =
                //             tokio::net::TcpStream::connect(format!("{}:{}", dst_ip, dst_port))
                //                 .await?;
                //         RelaySocket::Tcp(Arc::new(stream))
                //     }
                //     ProtocolLayer::UDP => {
                //         let udp = tokio::net::UdpSocket::bind("0.0.0.0:0").await?;
                //         udp.connect(format!("{}:{}", dst_ip, dst_port)).await?;
                //         RelaySocket::Udp(Arc::new(udp))
                //     }
                // };

                let mut table = self.table.write().await;
                match table.entry(key) {
                    Entry::Occupied(mut e) => {
                        e.get_mut().last_active = Instant::now();
                        e.get().socket.clone()
                    }
                    Entry::Vacant(e) => {
                        let entry = e.insert(NatValue {
                            socket: RelaySocket {
                                ip: relay_socket_addr,
                                port: relay_socket_port,
                                protocol: match protocol {
                                    ProtocolLayer::TCP { .. } => Protocol::TCP,
                                    ProtocolLayer::UDP => Protocol::UDP,
                                },
                            },
                            last_active: Instant::now(),
                        });
                        let socket_clone = entry.socket.clone();

                        println!(
                            "Creating entry for service request from {}:{}",
                            key.src_ip, key.src_port
                        );

                        tokio::spawn(Self::recv_loop(
                            socket_clone.clone(),
                            key,
                            Arc::clone(&self.table),
                        ));

                        socket_clone
                    }
                }
            }
        };

        Ok(current_socket)
    }
}
