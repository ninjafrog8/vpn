use anyhow::{Result, anyhow};
use std::fmt;
use std::net::Ipv4Addr;

#[derive(Copy, Clone)]
pub enum ProtocolLayer {
    TCP {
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
                is_syn,
                is_fin,
                is_rst,
            } => {
                write!(
                    f,
                    "TCP [SYN:{} FIN:{} RST:{}]",
                    *is_syn as i32, *is_fin as i32, *is_rst as i32
                )
            }
            ProtocolLayer::UDP => write!(f, "UDP"),
        }
    }
}

// IPv6 is not yet supported
#[derive(Clone)]
pub enum IpHeader {
    IPv4 {
        src_ip: Ipv4Addr,
        dst_ip: Ipv4Addr,
        layer4_offset: usize,
        protocol: ProtocolLayer,
        is_broadcast: bool,

        src_port: u16,
        dst_port: u16,
    },
    IPv6,
}

#[derive(Clone)]
pub struct ParsedPacket {
    pub data: [u8; 1500],
    pub length: usize,
    pub ip_header: IpHeader,
}

impl ParsedPacket {
    pub fn new(data: [u8; 1500], length: usize) -> Result<Self> {
        if length < 20 {
            return Err(anyhow!("Packet too short: {} bytes", length));
        }

        let ip_version = match data[0] >> 4 {
            4 => parse_ipv4(&data, length)?,
            6 => IpHeader::IPv6,
            v => return Err(anyhow!("unknown IP version: {}", v)),
        };

        Ok(Self {
            data,
            length,
            ip_header: ip_version,
        })
    }

    pub fn display(&self) -> String {
        match &self.ip_header {
            IpHeader::IPv4 {
                src_ip,
                dst_ip,
                layer4_offset,
                protocol,
                is_broadcast,
                src_port,
                dst_port,
            } => {
                let layer7_offset = match protocol {
                    ProtocolLayer::TCP { .. } => {
                        let tcp_header_words = self.data[layer4_offset + 12] >> 4;
                        layer4_offset + (tcp_header_words as usize) * 4
                    }
                    ProtocolLayer::UDP => layer4_offset + 8,
                };
                let payload_size = self.length.saturating_sub(layer7_offset);

                format!(
                    "IPv4 {}:{}→{}:{}, offset: {}, {}, broadcast: {}, payload size: {} bytes, size: {}",
                    src_ip,
                    src_port,
                    dst_ip,
                    dst_port,
                    layer4_offset,
                    protocol,
                    is_broadcast,
                    payload_size,
                    self.length
                )
            }
            IpHeader::IPv6 => format!("IPv6 (unsupported), size: {}", self.length),
        }
    }
}

fn parse_tcp(
    data: &[u8; 1500],
    layer4_offset: usize,
    length: usize,
) -> Result<(ProtocolLayer, u16, u16)> {
    if length < layer4_offset + 20 {
        return Err(anyhow!("Truncated TCP header"));
    }

    let flags = data[layer4_offset + 13];

    Ok((
        ProtocolLayer::TCP {
            is_syn: (flags & 0x02) != 0,
            is_fin: (flags & 0x01) != 0,
            is_rst: (flags & 0x04) != 0,
        },
        u16::from_be_bytes([data[layer4_offset], data[layer4_offset + 1]]),
        u16::from_be_bytes([data[layer4_offset + 2], data[layer4_offset + 3]]),
    ))
}

fn parse_udp(data: &[u8; 1500], layer4_offset: usize) -> Result<(ProtocolLayer, u16, u16)> {
    let src_port = u16::from_be_bytes([data[layer4_offset], data[layer4_offset + 1]]);
    let dst_port = u16::from_be_bytes([data[layer4_offset + 2], data[layer4_offset + 3]]);

    Ok((ProtocolLayer::UDP, src_port, dst_port))
}

fn parse_ipv4(data: &[u8; 1500], length: usize) -> Result<IpHeader> {
    let ihl = data[0] & 0x0F;
    if ihl < 5 {
        return Err(anyhow!("Invalid IPv4 IHL: {}", ihl));
    }

    let layer4_offset = (ihl * 4) as usize;
    let src_ip = Ipv4Addr::new(data[12], data[13], data[14], data[15]);
    let dst_ip = Ipv4Addr::new(data[16], data[17], data[18], data[19]);

    let (protocol, src_port, dst_port) = match data[9] {
        6 => parse_tcp(data, layer4_offset, length)?,
        17 => parse_udp(data, layer4_offset)?,
        v => return Err(anyhow!("unknown protocol: {}", v)),
    };

    let cast_byte = data[16];
    let is_broadcast = cast_byte == 255 || (224..=239).contains(&cast_byte);

    Ok(IpHeader::IPv4 {
        src_ip,
        dst_ip,
        layer4_offset,
        protocol,
        is_broadcast,
        src_port,
        dst_port,
    })
}

pub fn should_display(packet: &ParsedPacket) -> bool {
    match &packet.ip_header {
        IpHeader::IPv6 => false,
        IpHeader::IPv4 {
            is_broadcast,
            protocol,
            ..
        } => !is_broadcast,
    }
}
