## vpn
A concise, toy userspace VPN tunnel written in Rust as a learning project to better understand networking/vpns. 

It was written with minimal dependancies and handles packet parsing, NAT and checksums from scratch.

It is not suitable for real use and does not (yet) implement encryption or security.

Due to few lines and minimal dependencies, highly suitable for learning the inner workings of a VPN.

## Usage

Easily usable with multiple windows clients and a single raspberry pi server. 

Used by modifying vpn_conf.toml (keep the file in sync between the client and server) and adjusting settings accordingly.
Build using the same script for both, but run using arguments "client start" on clients and "server start" on the server.
The scripts must be run with administrator privileges/root.

## Rough edges and limitations
- It currently does not have encryption, however is intended to have TLS encryption.
- Only supports IPv4 TCP/UDP and does not support IPv6.
- TUN IPs are hardcoded to 10.0.0.1 (client) and 10.0.0.2 (sever)
- **windows and linux only for clients** (MacOS and others are untested)
- **Only usable on linux for severs** (tested on a raspberry pi 4)

An android app for use as a client will hopefully also come soon. 

- firewall must be unblocked on the server for any chosen subnet
- eg if `location = "192.168.0.39:5001"` then (sudo) `ufw allow 5001/tcp` is needed

## Uplading to your linux server

#### Nvim

Recommended to use a `.nvim.lua` file to add commands to do this more easily. Server address and destination path must be specified though.
This assumes a Window user with rsync on wsl

Replace {username}@{address} to be eg pi@192.10.39.4 or similar
Replace /home/tomas/workspace/vpn to your destination path on the server

```
vim.api.nvim_create_user_command("Rsync", function()
	vim.cmd(
		"!wsl rsync -avz --exclude='.git' --exclude='.nvim' --exclude='.nvim.lua' --exclude='target/' . {username}@{address}:/home/tomas/workspace/vpn"
	)
end, { desc = "Sync project to linux server" })
```
```
```

## License
Licensed under the MIT License
