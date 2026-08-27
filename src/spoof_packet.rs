use std::net::Ipv4Addr;

use crate::parse_packet::{IpHeader, PacketData, ParsedPacket, ProtocolLayer};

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

    match packet.ip_header {
        IpHeader::IPv4 { .. } => {
            let src_port_bytes = src_port.to_be_bytes();
            let dst_port_bytes = dst_port.to_be_bytes();

            data[layer4_offset..layer4_offset + 2].copy_from_slice(&src_port_bytes);
            data[layer4_offset + 2..layer4_offset + 4].copy_from_slice(&dst_port_bytes)
        }
        IpHeader::IPv6 => {
            anyhow::bail!("IPv6 is not supported");
        }
    }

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
