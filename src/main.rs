use std::env;
use std::net::TcpStream;

use anyhow::{Ok, anyhow};
use route_manager::{AsyncRouteManager, Route};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};
use tokio::stream;
use tun_rs::DeviceBuilder;
use vpn::{client::run_client, conf::read_conf};

use std::io::{Read, Write};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let conf = read_conf()?;

    let args: Vec<String> = env::args().collect();

    if args.len() != 3 {
        return Err(anyhow::anyhow!("invalid number of arguments"));
    }

    if args[2] != "start" {
        return Err(anyhow::anyhow!("command not recognised"));
    }

    match args[1].as_str() {
        // "client" => run_client(conf).await,
        // "server" => run_client(conf).await,
        "client" => {
            // The Client "Connects" to the address the server is listening on
            println!("Client connecting to server...");
            let mut stream = TcpStream::connect("127.0.0.1:8080").expect("Is the server running?");

            // Send some data
            let msg = "Hello from the client!";
            stream.write_all(msg.as_bytes()).unwrap();

            // Read the echo back
            let mut buffer = [0; 1024];
            let bytes_read = stream.read(&mut buffer).unwrap();
            println!(
                "Server echoed: {}",
                String::from_utf8_lossy(&buffer[..bytes_read])
            );
            Ok(())
        }
        "server" => {
            let socket = TcpSocket::new_v4()?;
            socket.bind("127.0.0.1:8080".parse()?)?;

            let listener: TcpListener = socket.listen(10)?;

            println!("Server is up! Waiting for a client...");

            loop {
                let (mut stream, addr) = listener.accept().await?;
                println!("Client connected to us!");

                let mut buffer = [0; 1024];
                let bytes_read = stream.read(&mut buffer).await?;

                println!(
                    "Received from client: {}",
                    String::from_utf8_lossy(&buffer[..bytes_read])
                );

                // Echo back
                stream.write_all(&buffer[..bytes_read]).await?;
            }
            Ok(())
        }
        _ => return Err(anyhow!("Command not recognised")),
    }
}
