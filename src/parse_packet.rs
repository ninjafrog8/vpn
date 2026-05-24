use anyhow::{Result, anyhow};
use std::fmt;
use std::net::Ipv4Addr;

#[derive(Copy, Clone)]
pub enum ProtocolLayer {
    TCP {
        src_port: u16,
        dst_port: u16,
        is_syn: bool,
        is_fin: bool,
        is_rst: bool,
    },
    UDP,
}

impl fmt::Display for ProtocolLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtocolLayer::TCP {
                src_port,
                dst_port,
                is_syn,
                is_fin,
                is_rst,
            } => {
                write!(
                    f,
                    "TCP {}→{} [SYN:{} FIN:{} RST:{}]",
                    src_port, dst_port, is_syn, is_fin, is_rst
                )
            }
            ProtocolLayer::UDP => write!(f, "UDP"),
        }
    }
}

pub enum IpVersion {
    IPv4 {
        src_ip: Ipv4Addr,
        dst_ip: Ipv4Addr,
        layer4_offset: usize,
        protocol: ProtocolLayer,
        is_broadcast: bool,
    },
    IPv6,
}

pub struct Packet {
    pub data: [u8; 1500],
    pub length: usize,
    pub ip_version: IpVersion,
}

impl Packet {
    pub fn new(data: [u8; 1500], length: usize) -> Result<Self> {
        let ip_version = match data[0] >> 4 {
            4 => {
                let ihl = data[0] & 0x0F;
                let layer4_offset = (ihl * 4) as usize;
                let src_ip = Ipv4Addr::new(data[12], data[13], data[14], data[15]);
                let dst_ip = Ipv4Addr::new(data[16], data[17], data[18], data[19]);

                let protocol = match data[9] {
                    6 => {
                        let flags_byte = data[layer4_offset + 13];
                        let src_port =
                            u16::from_be_bytes([data[layer4_offset], data[layer4_offset + 1]]);
                        let dst_port =
                            u16::from_be_bytes([data[layer4_offset + 2], data[layer4_offset + 3]]);
                        ProtocolLayer::TCP {
                            src_port,
                            dst_port,
                            is_syn: (flags_byte & 0x02) != 0,
                            is_fin: (flags_byte & 0x01) != 0,
                            is_rst: (flags_byte & 0x04) != 0,
                        }
                    }
                    17 => ProtocolLayer::UDP,
                    v => return Err(anyhow!("Unknown protocol {}", v)),
                };

                let cast_byte = data[16];
                let is_broadcast = cast_byte == 255 || (224..=239).contains(&cast_byte);

                IpVersion::IPv4 {
                    src_ip,
                    dst_ip,
                    layer4_offset,
                    protocol,
                    is_broadcast,
                }
            }
            6 => IpVersion::IPv6,
            v => return Err(anyhow!("unknown IP version: {}", v)),
        };

        Ok(Self {
            data,
            length,
            ip_version,
        })
    }

    pub fn display(&self) -> String {
        let IpVersion::IPv4 {
            src_ip,
            dst_ip,
            layer4_offset,
            protocol,
            is_broadcast,
        } = self.ip_version
        else {
            return format!("IPv6 (unsupported), Size: {}", self.length);
        };

        format!(
            "IPv4 {}:{}, Offset: {}, Protocol {}, broadcast: {}, Size: {}",
            src_ip, dst_ip, layer4_offset, protocol, is_broadcast, self.length
        )
    }
}

pub fn is_packet_important(packet: &Packet) -> bool {
    match &packet.ip_version {
        IpVersion::IPv6 => false,
        IpVersion::IPv4 {
            is_broadcast,
            protocol,
            ..
        } => {
            if *is_broadcast {
                return false;
            }
            !matches!(protocol, ProtocolLayer::UDP)
        }
    }
}
