use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Conf {
    pub client: Location,
    pub server: ServerConf,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Location {
    pub location: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ServerConf {
    pub location: String,
    pub location_target: String,
    pub subnet: String,
}

pub fn read_conf() -> Result<Conf> {
    let file_content = fs::read_to_string("vpn_conf.toml")?;
    let conf: Conf = toml::from_str(&file_content)?;
    Ok(conf)
}
