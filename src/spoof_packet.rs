use std::net::Ipv4Addr;

use crate::{
    parse_packet::{IpHeader, PacketData, ParsedPacket, ProtocolLayer},
    server_nat::Protocol,
};

/// assumes that existing checksum field is zeroed out
fn checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    let mut i = 0;

    while i + 1 < data.len() {
        let word = u16::from_be_bytes([data[i], data[i + 1]]);
        sum += word as u32;
        i += 2;
    }

    // add final byte if the length is odd
    if i < data.len() {
        sum += (data[i] as u32) << 8;
    }

    while (sum >> 16) != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }

    !(sum as u16)
}

pub fn spoof_packet(
    packet: ParsedPacket,
    src_ip: Ipv4Addr,
    src_port: u16,
    dst_ip: Ipv4Addr,
    dst_port: u16,
) -> anyhow::Result<Vec<u8>> {
    let mut data: Vec<u8> = packet.data[..packet.length].to_vec();

    let ihl = data[0] & 0x0F;
    let layer4_offset = (ihl * 4) as usize;

    data[12..16].copy_from_slice(&src_ip.octets());
    data[16..20].copy_from_slice(&dst_ip.octets());

    let protocol = match packet.ip_header {
        IpHeader::IPv4 { protocol, .. } => {
            let src_port_bytes = src_port.to_be_bytes();
            let dst_port_bytes = dst_port.to_be_bytes();

            data[layer4_offset..layer4_offset + 2].copy_from_slice(&src_port_bytes);
            data[layer4_offset + 2..layer4_offset + 4].copy_from_slice(&dst_port_bytes);

            match protocol {
                ProtocolLayer::TCP { .. } => Protocol::TCP,
                ProtocolLayer::UDP => Protocol::UDP,
            }
        }
        IpHeader::IPv6 => {
            anyhow::bail!("IPv6 is not supported");
        }
    };

    // ipv4 header checksum
    data[10] = 0;
    data[11] = 0;

    let calculated_checksum = checksum(&data[..layer4_offset]);
    let bytes = calculated_checksum.to_be_bytes();

    data[10] = bytes[0];
    data[11] = bytes[1];

    // transport checksum
    let checksum_offset = match protocol {
        Protocol::TCP => layer4_offset + 16,
        Protocol::UDP => layer4_offset + 6,
    };

    data[checksum_offset] = 0;
    data[checksum_offset + 1] = 0;

    let payload_len = data.len() - layer4_offset;
    let mut pseudo_header = Vec::new();
    pseudo_header.extend_from_slice(&src_ip.octets());
    pseudo_header.extend_from_slice(&dst_ip.octets());
    pseudo_header.push(0);
    pseudo_header.push(match protocol {
        Protocol::TCP => 6,
        Protocol::UDP => 17,
    });
    pseudo_header.extend_from_slice(&(payload_len as u16).to_be_bytes());
    pseudo_header.extend_from_slice(&data[layer4_offset..]);

    let checksum = checksum(&pseudo_header);
    let bytes = checksum.to_be_bytes();

    data[checksum_offset] = bytes[0];
    data[checksum_offset + 1] = bytes[1];

    Ok(data)
}

pub fn spoof_packet_source(
    packet: ParsedPacket,
    src_ip: Ipv4Addr,
    src_port: u16,
) -> anyhow::Result<Vec<u8>> {
    match packet.ip_header {
        IpHeader::IPv4 {
            dst_ip, dst_port, ..
        } => return spoof_packet(packet, src_ip, src_port, dst_ip, dst_port),
        IpHeader::IPv6 => {
            anyhow::bail!("IPv6 is not supported");
        }
    }
}

pub fn spoof_packet_destination(
    packet: ParsedPacket,
    dst_ip: Ipv4Addr,
    dst_port: u16,
) -> anyhow::Result<Vec<u8>> {
    match packet.ip_header {
        IpHeader::IPv4 {
            src_port, src_ip, ..
        } => return spoof_packet(packet, src_ip, src_port, dst_ip, dst_port),
        IpHeader::IPv6 => {
            anyhow::bail!("IPv6 is not supported");
        }
    }
}
