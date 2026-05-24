use anyhow::{Result, anyhow};

pub enum IpVersion {
    IPv4 { layer4_offset: usize },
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
                IpVersion::IPv4 { layer4_offset }
            }
            6 => IpVersion::IPv6,
            v => return Err(anyhow!("unknown IP version: {}", v)),
        };

        Ok(Self { data, length, ip_version })
    }

    pub fn display(&self) -> String {
        let IpVersion::IPv4 { layer4_offset } = self.ip_version else {
            return format!("IPv6 (unsupported), Size: {}", self.length);
        };

        let first_bytes = format!("Raw bytes: {:02X?}", &self.data[..5]);

        format!(
            "Version: IPv4, Offset: {}, Size: {}, {}",
            layer4_offset, self.length, first_bytes
        )
    }
}
