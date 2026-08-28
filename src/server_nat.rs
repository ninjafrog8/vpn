use ipnet::Ipv4Net;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{collections::HashMap, time::Instant};

use tokio::sync::RwLock;
use tokio::task::JoinHandle;

use crate::parse_packet::{IpHeader, ParsedPacket, ProtocolLayer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Protocol {
    TCP,
    UDP,
}

impl From<ProtocolLayer> for Protocol {
    fn from(protocol: ProtocolLayer) -> Self {
        match protocol {
            ProtocolLayer::TCP { .. } => Protocol::TCP,
            ProtocolLayer::UDP => Protocol::UDP,
        }
    }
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
    pub last_active: AtomicU64,
    pub socket: RelaySocket,
}

pub struct Nat {
    table: Arc<RwLock<HashMap<NatKey, Arc<NatValue>>>>,
    rev_table: Arc<RwLock<HashMap<RelaySocket, NatKey>>>,
    free_spots: Arc<RwLock<VecDeque<(std::net::Ipv4Addr, u16)>>>,
    start: Instant,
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
            start: Instant::now(),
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
        let start = self.start;

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tokio::time::Duration::from_secs(30)).await;

                let mut table = table_clone.write().await;
                let now_ms = start.elapsed().as_millis() as u64;

                let mut evicted = Vec::new();

                table.retain(|key, value| {
                    let alive =
                        now_ms.saturating_sub(value.last_active.load(Ordering::Relaxed)) < 300_000;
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
    pub async fn put(&self, packet: &ParsedPacket) -> anyhow::Result<(RelaySocket, bool)> {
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
            protocol: protocol.into(),
        };

        let now_ms = self.start.elapsed().as_millis() as u64;

        {
            let table = self.table.read().await;
            if let Some(entry) = table.get(&key) {
                entry.last_active.store(now_ms, Ordering::Relaxed);
                return Ok((entry.socket.clone(), false));
            }
        }

        let mut table = self.table.write().await;

        if let Some(entry) = table.get(&key) {
            entry.last_active.store(now_ms, Ordering::Relaxed);
            return Ok((entry.socket.clone(), false));
        }

        let (relay_socket_addr, relay_socket_port) =
            self.free_spots.write().await.pop_front().ok_or_else(|| {
                anyhow::anyhow!("No free spots available in NAT table for new connection")
            })?;

        let socket = RelaySocket {
            ip: relay_socket_addr,
            port: relay_socket_port,
            protocol: protocol.into(),
        };

        table.insert(
            key,
            Arc::new(NatValue {
                socket: socket.clone(),
                last_active: AtomicU64::new(now_ms),
            }),
        );

        self.rev_table.write().await.insert(socket.clone(), key);

        println!(
            "Creating entry for service request at {}:{} for ({:?}): {}:{}->{}:{}",
            socket.ip,
            socket.port,
            socket.protocol,
            key.src_ip,
            key.src_port,
            key.dst_ip,
            key.dst_port,
        );

        Ok((socket, true))
    }
}
