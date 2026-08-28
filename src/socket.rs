use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub async fn read_framed_packet<R: AsyncRead + Unpin>(
    reader: &mut R,
    buf: &mut [u8],
) -> std::io::Result<usize> {
    let n = reader.read_u16().await? as usize;

    if n > buf.len() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("packet size {} exceeds buffer size {}", n, buf.len()),
        ));
    }

    reader.read_exact(&mut buf[..n]).await?;

    Ok(n)
}

pub async fn write_framed_packet<W: AsyncWrite + Unpin>(
    writer: &mut W,
    data: &[u8],
) -> std::io::Result<()> {
    writer.write_u16(data.len() as u16).await?;
    writer.write_all(data).await?;
    Ok(())
}
