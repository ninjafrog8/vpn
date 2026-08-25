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

#[derive(Clone)]
enum RelaySocket {
    Tcp(Arc<tokio::net::TcpStream>),
    Udp(Arc<tokio::net::UdpSocket>),
}

struct NatValue {
    pub last_active: Instant,
    pub socket: RelaySocket,
}

pub struct Nat {
    table: Arc<RwLock<HashMap<NatKey, NatValue>>>,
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
    pub fn new() -> Self {
        Self {
            table: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    // start an asynchronous process to automatically evict stale connections from the NAT table
    pub fn start(&self) -> JoinHandle<()> {
        let table_clone = Arc::clone(&self.table);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tokio::time::Duration::from_secs(30)).await;

                let mut table = table_clone.write().await;
                let now = Instant::now();

                table.retain(|key, value| {
                    let alive = now.duration_since(value.last_active).as_secs() < 300;
                    if !alive {
                        println!("NAT evicting stale connection: {:?}", key);
                    }
                    alive
                });
            }
        })
    }

    // send a packet to the destination service through a relay socket
    // will quit if packet is empty. ipv6 is not supported
    pub async fn send(&self, socket: RelaySocket, ip_header: IpHeader) -> anyhow::Result<()> {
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

    // inserts a packet into the NAT table, creating a new entry and opening a relay socket if necessary, and then sends the packet to the final service
    // currently does not support IPv6
    pub async fn put(&self, packet_data: [u8; 1500], packet_length: usize) -> anyhow::Result<()> {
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
            IpHeader::IPv6 => return Ok(()),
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
                let socket: RelaySocket = match protocol {
                    ProtocolLayer::TCP { .. } => {
                        let stream =
                            tokio::net::TcpStream::connect(format!("{}:{}", dst_ip, dst_port))
                                .await?;
                        RelaySocket::Tcp(Arc::new(stream))
                    }
                    ProtocolLayer::UDP => {
                        let udp = tokio::net::UdpSocket::bind("0.0.0.0:0").await?;
                        udp.connect(format!("{}:{}", dst_ip, dst_port)).await?;
                        RelaySocket::Udp(Arc::new(udp))
                    }
                };

                let mut table = self.table.write().await;
                match table.entry(key) {
                    Entry::Occupied(mut e) => {
                        e.get_mut().last_active = Instant::now();
                        e.get().socket.clone()
                    }
                    Entry::Vacant(e) => {
                        let entry = e.insert(NatValue {
                            socket,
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

        self.send(current_socket, packet.ip_version).await?;

        Ok(())
    }
}
