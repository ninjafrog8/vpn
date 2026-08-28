use ipnet::Ipv4Net;
use std::collections::VecDeque;
use std::collections::hash_map::Entry;
use std::sync::Arc;
use std::{collections::HashMap, time::Instant};

use tokio::sync::RwLock;
use tokio::task::JoinHandle;

use crate::parse_packet::{IpHeader, ParsedPacket, ProtocolLayer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Protocol {
    TCP,
    UDP,
}

/// the original true source and destination of the packet
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NatKey {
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

/// the location of the proxy socket used to disguise the packets
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RelaySocket {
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
    rev_table: Arc<RwLock<HashMap<RelaySocket, NatKey>>>,
    free_spots: Arc<RwLock<VecDeque<(std::net::Ipv4Addr, u16)>>>,
}

impl Nat {
    // currently only uses the first available IP address in the subnet. Should be expanded to support all of them.
    pub fn new(subnet: String) -> anyhow::Result<Self> {
        let net: Ipv4Net = subnet.parse()?;
        let addr = net
            .hosts()
            .next()
            .ok_or_else(|| anyhow::anyhow!("No usable IP addresses in subnet"))?;

        // picked as range of ephimeral ports valid for both linux and windows
        let spots = (49152u16..=60999u16)
            .map(|port| (addr, port))
            .collect::<VecDeque<_>>();

        Ok(Self {
            table: Arc::new(RwLock::new(HashMap::new())),
            rev_table: Arc::new(RwLock::new(HashMap::new())),
            free_spots: Arc::new(RwLock::new(spots)),
        })
    }

    pub async fn get_key(&self, socket: &RelaySocket) -> Option<NatKey> {
        let rev_table = self.rev_table.read().await;
        rev_table.get(socket).cloned()
    }

    // should be called on creation of the NAT. Creates an asynchronous process to automatically evict stale connections from the NAT table
    pub fn start(&self) -> JoinHandle<()> {
        let table_clone = Arc::clone(&self.table);
        let rev_table_clone = Arc::clone(&self.rev_table);
        let spots_clone = Arc::clone(&self.free_spots);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tokio::time::Duration::from_secs(30)).await;

                // maybe could be improved by only taking a read lock if any modifications are
                // actually needed
                let mut table = table_clone.write().await;
                let now = Instant::now();

                let mut evicted = Vec::new();

                table.retain(|key, value| {
                    let alive = now.duration_since(value.last_active).as_secs() < 300;
                    if !alive {
                        println!("NAT evicting stale connection: {:?}", key);
                        evicted.push(value.socket.clone());
                    }
                    alive
                });

                // could become a remove entry function and reused when connections are closed
                if !evicted.is_empty() {
                    let mut rev_table = rev_table_clone.write().await;
                    for socket in &evicted {
                        rev_table.remove(socket);
                    }

                    let mut spots = spots_clone.write().await;
                    spots.extend(evicted.into_iter().map(|socket| (socket.ip, socket.port)));
                }
            }
        })
    }

    // inserts a packet into the NAT table, creating a new entry and opening a relay socket if necessary, and returning the socket to use
    // currently does not support IPv6
    pub async fn put(&self, packet: ParsedPacket) -> anyhow::Result<(RelaySocket, bool)> {
        let (src_ip, dst_ip, src_port, dst_port, protocol) = match &packet.ip_header {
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

        let mut is_new_connection = false;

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
                    // this code might be repeated at line 147?
                    Entry::Occupied(mut e) => {
                        e.get_mut().last_active = Instant::now();
                        e.get().socket.clone()
                    }
                    Entry::Vacant(e) => {
                        is_new_connection = true;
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

                        self.rev_table
                            .write()
                            .await
                            .insert(entry.socket.clone(), key);

                        let socket_clone = entry.socket.clone();

                        println!(
                            "Creating entry for service request at {}:{} for ({}): {}:{}->{}:{}",
                            socket_clone.ip,
                            socket_clone.port,
                            match protocol {
                                ProtocolLayer::TCP { .. } => "TCP",
                                ProtocolLayer::UDP => "UDP",
                            },
                            key.src_ip,
                            key.src_port,
                            key.dst_ip,
                            key.dst_port,
                        );

                        // tokio::spawn(Self::recv_loop(
                        //     socket_clone.clone(),
                        //     key,
                        //     Arc::clone(&self.table),
                        // ));

                        socket_clone
                    }
                }
            }
        };

        Ok((current_socket, is_new_connection))
    }
}
