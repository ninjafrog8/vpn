use std::net::Ipv4Addr;

use crate::parse_packet::{PacketData, ParsedPacket};

pub fn spoof_packet_destination(
    packet: ParsedPacket,
    src_addr: Ipv4Addr,
    src_port: u16,
) -> anyhow::Result<PacketData> {
    anyhow::bail!("spoof_packet is not implemented yet");
}

pub fn spoof_packet_source(
    packet: ParsedPacket,
    src_addr: Ipv4Addr,
    src_port: u16,
) -> anyhow::Result<PacketData> {
    anyhow::bail!("spoof_packet is not implemented yet");
}
