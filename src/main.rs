use tokio::io::AsyncReadExt;
use tun_rs::DeviceBuilder;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let ip = "10.0.0.1";

    let dev = DeviceBuilder::new()
        .name("UnnamedVPN")
        .ipv4(ip, 24, None)
        .mtu(1400)
        .build_async()?;

    println!("TUN device created! IP: {}", ip);

    let mut v = 0;

    let mut buf = [0u8; 1500];
    loop {
        if v > 1000 {
            return Err(anyhow::anyhow!("too many packets"));
        }

        let n = dev.recv(&mut buf).await?;
        let packet = &buf[..n];

        println!("Captured packet! Size: {} bytes", n);

        if n > 20 {
            println!("Protocol: {}", packet[9]);
        }
        v += 1;
    }
}
