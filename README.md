## Description

A CLI for an encrypted tls proxy tunnel, to achieve similar functionality to OpenVPN + Stunnel but with a self contained binary. It does not have good security as its main function is a proxy.

## Project Goals

Should have a self contained binary and at minimum a CLI so it can be controlled from terminal, using a text file for configuration. (eg to configure ports and destination)

May require a client and a server version. 

It should be cross platform and work on different types of devices.

should behave like stunnel proxy and wrap traffic in https protocol

anyhow is used for error handling 

## Dependencies

It is written in rust and uses standard, existing crates for most functionality.
`Serde` and `tokio`
`tun-rs` is used for capturing and sending the packets from hardware.
`route_manager` for handling the routing

## Developing

For testing hardcode localhost port 5001 (for client) and 5002 (for server) 

Data should be stored inside an app data directory for the app. Using env or directories crate 
to find it.

tokio-rustls and rustls-native certs for protocol layer.
or also 'hyper' crate with rustls pemfile 

ring might be useful for encryption, or alternatively aws-lc-rs as it is unlikely to cause problems. 

## Use

- firewall must be unblocked on the server for any chosen subnet
- eg if `location = "192.168.0.39:5001"` then (sudo) `ufw allow 5001/tcp` is needed

## Uplading files 

#### Nvim

Recommended to use a `.nvim.lua` file to add commands to do this automatically. Server address must be specified though.
This assumes a Window user with rsync on wsl

Replace {username}@{address} to be eg pi@192.10.39.4 or similar

```
vim.api.nvim_create_user_command("Rsync", function()
	vim.cmd(
		"!wsl rsync -avz --exclude='.git' --exclude='.nvim' --exclude='.nvim.lua' --exclude='target/' . {username}@{address}:/home/tomas/workspace/vpn"
	)
end, { desc = "Sync project to Raspberry Pi" })
```
```
```

