use anyhow::{Result, anyhow};
use std::fmt;

#[derive(Copy, Clone)]
pub enum ProtocolLayer {
    TCP,
    UDP,
}

impl fmt::Display for ProtocolLayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtocolLayer::TCP => write!(f, "TCP"),
            ProtocolLayer::UDP => write!(f, "UDP"),
        }
    }
}

pub enum IpVersion {
    IPv4 {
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
                let protocol = match data[9] {
                    6 => ProtocolLayer::TCP,
                    17 => ProtocolLayer::UDP,
                    v => return Err(anyhow!("Unknown protocol {}", v)),
                };

                let cast_byte = data[16];
                let is_broadcast = cast_byte == 255 || (224 <= cast_byte && cast_byte <= 239);

                IpVersion::IPv4 {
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
            layer4_offset,
            protocol,
            is_broadcast,
        } = self.ip_version
        else {
            return format!("IPv6 (unsupported), Size: {}", self.length);
        };

        let first_bytes = format!("Raw bytes: {:02X?}", &self.data[..5]);

        format!(
            "Version: IPv4, Offset: {}, Protocol {}, is_broadcast: {}, Size: {}, {}",
            layer4_offset, protocol, is_broadcast, self.length, first_bytes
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
