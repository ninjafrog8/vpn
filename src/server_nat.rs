use std::collections::hash_map::Entry;
use std::sync::Arc;
use std::{collections::HashMap, time::Instant};

use crate::parse_packet::{IpVersion, Packet, ProtocolLayer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Protocol {
    TCP,
    UDP,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct NatKey {
    pub return_ip: std::net::Ipv4Addr,
    pub src_port: u16,
    pub dst_ip: std::net::Ipv4Addr,
    pub dst_port: u16,
    pub protocol: Protocol,
}

#[derive(Clone)]
enum SocketType {
    Tcp(Arc<tokio::net::TcpStream>),
    Udp(Arc<tokio::net::UdpSocket>),
}

struct NatValue {
    pub last_active: Instant,
    pub socket: SocketType,
}

struct Nat {
    table: HashMap<NatKey, NatValue>,
}

impl Nat {
    pub fn new() {

        // start the cleanup and other processes
    }

    pub fn send(&self, socket: SocketType, packet: Packet) {

        // inject socket ip address/ip port into packet src
        // send the packet
    }

    pub async fn put(
        &mut self,
        packet_data: [u8; 1500],
        packet_length: usize,
    ) -> anyhow::Result<()> {
        let packet = Packet::new(packet_data, packet_length)?;

        let IpVersion::IPv4 {
            src_ip,
            dst_ip,
            src_port,
            dst_port,
            protocol,
            ..
        } = packet.ip_version
        else {
            return Ok(());
        };

        let key = NatKey {
            return_ip: src_ip,
            src_port,
            dst_ip,
            dst_port,
            protocol: match protocol {
                ProtocolLayer::TCP { .. } => Protocol::TCP,
                ProtocolLayer::UDP => Protocol::UDP,
            },
        };

        let current_socket = match self.table.entry(key) {
            Entry::Occupied(mut occupied_entry) => {
                occupied_entry.get_mut().last_active = Instant::now();
                occupied_entry.get().socket.clone()
            }
            Entry::Vacant(vacant_entry) => {
                let socket: SocketType = match protocol {
                    ProtocolLayer::TCP { .. } => {
                        let stream =
                            tokio::net::TcpStream::connect(format!("{}:{}", dst_ip, dst_port))
                                .await?;
                        SocketType::Tcp(Arc::new(stream))
                    }
                    ProtocolLayer::UDP => {
                        let udp = tokio::net::UdpSocket::bind("0.0.0.0:0").await?;
                        udp.connect(format!("{}:{}", dst_ip, dst_port)).await?;
                        SocketType::Udp(Arc::new(udp))
                    }
                };

                let entry = vacant_entry.insert(NatValue {
                    socket,
                    last_active: Instant::now(),
                });
                entry.socket.clone()
            }
        };

        self.send(current_socket, packet);

        Ok(())
    }

    pub async fn receive(&self) {

        // reverse search to find packet from port
        // create new packet with same contents
        // reinject original src ip/port to packet dst ip/port (so it gets returned correctly)
        // ensure packet src ip/port is from the actual service
    }
}
