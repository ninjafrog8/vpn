#[cfg(feature = "verbose")]
#[macro_export]
macro_rules! verbose_println {
    ($($arg:tt)*) => {
        println!($($arg)*)
    };
}

#[cfg(not(feature = "verbose"))]
#[macro_export]
macro_rules! verbose_println {
    ($($arg:tt)*) => {
        ()
    };
}

pub mod conf;

pub mod client;
pub mod parse_packet;
pub mod routes;
pub mod server;
pub mod server_nat;
pub mod server_tun;
pub mod socket;
pub mod spoof_packet;
