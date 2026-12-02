# Net Files

Use a folder on another machine as if it were a local folder.

Net Files (`netfiles`) is a small network file system written in Rust. One machine shares a folder (the **host**), another machine mounts it (the **client**). Traffic goes over QUIC with mutual TLS, reads are served from a disk cache, and a write is only confirmed once it is on the host's disk.

It started with a simple problem: a Debian server with a small disk, and a Windows 11 laptop with 1 TB free. Net Files lets the server use the laptop's disk as `/mnt/net`.

## Features

- **Mount a remote folder** on Linux through FUSE. `ls`, `cp`, `git clone`, editors and `df -h` work as usual.
- **Hosts on Windows and Linux.** Windows hosts handle case-insensitive names, reserved names and missing Unix permissions.
- **Safe writes.** Every write carries the version the client expects. If the file changed on the host in the meantime, the write fails with `ESTALE` instead of silently overwriting someone else's change.
- **Disk cache with a size limit.** Files are cached in 1 MiB blocks with LRU eviction (`cache_limit`). Sequential reads prefetch the next blocks.
- **Changes show up right away.** The host watches its folders and tells clients what changed, so edits made on the laptop appear on the server in well under a second.
- **Reconnects on its own.** If the host goes away, the mount keeps serving what is cached, fails fast on everything else, and reconnects when the host is back. The server never hangs on a dead mount.
- **Pairing with a one-time code.** No certificates or keys to copy by hand: `netfiles pair` on one side, `netfiles join CODE` on the other.
- **AI agents can use it.** `netfiles mcp` is a Model Context Protocol server that gives agents (Claude Code, Claude Desktop, any MCP client) tools to browse, read, write and search shares, on any machine and also over SSH.
- **Runs as a service.** `netfiles service install` sets up systemd on Linux or a startup task on Windows.
- **English and Spanish** messages, picked from the system language or with `--lang`.

## Install

Linux (x86_64 and arm64):

```bash
curl -fsSL https://raw.githubusercontent.com/zHolyWhite/NetFiler/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/zHolyWhite/NetFiler/main/install.ps1 | iex
```

Both scripts download the latest release binary, put it on your `PATH` and run `netfiles init`. On Linux the script also installs `fuse3` when it is missing and `apt` is available. Set `NETFILES_VERSION=v0.1.0` to pin a version or `NETFILES_BIN_DIR` to choose where the binary goes.

From source (Rust 1.100 or newer):

```bash
cargo install --git https://github.com/zHolyWhite/NetFiler netfiles --locked
```

## Quick start

The example shares `D:\Storage` from a Windows laptop and mounts it on a Debian server at `/mnt/net`. Both machines must reach each other over UDP (same LAN, a VPN, or a forwarded port).

On the **laptop** (host), in a terminal opened as administrator for the service step:

```powershell
netfiles share storage D:\Storage
netfiles service install host      # starts at boot and opens UDP 7443-7444 on private networks
netfiles pair                      # prints a one-time code, valid for 5 minutes
```

On the **server** (client):

```bash
sudo mkdir -p /mnt/net && sudo chown "$USER" /mnt/net
netfiles join 'CODE-FROM-THE-LAPTOP' --mount /mnt/net
netfiles service install mount     # mounts at boot, even before anyone logs in
netfiles status
```

That is all. `df -h /mnt/net` now shows the laptop's disk.

Without services, run `netfiles host` and `netfiles mount` in a terminal instead; `Ctrl+C` stops them and unmounts.

## Commands

| Command | What it does |
|---|---|
| `netfiles init [--name NAME]` | Creates the configuration and the node key, and prints the node ID |
| `netfiles id` | Prints this machine's node name and ID |
| `netfiles share NAME FOLDER` | Shares a folder under a name |
| `netfiles host [--listen ADDR]` | Serves the shares (UDP `0.0.0.0:7443` by default) |
| `netfiles pair [--share NAME] [--read-only] [--address HOST:PORT]` | Prints a one-time pairing code and waits for the other machine |
| `netfiles join CODE [--mount PATH] [--share NAME]` | Pairs with a host and optionally adds a mount |
| `netfiles mount [PEER/SHARE PATH]` | Mounts the given share, or every `[[mount]]` in the configuration |
| `netfiles status [--json]` | Shows what is running: shares, mounts, connection state, cache use |
| `netfiles service install\|uninstall host\|mount` | Installs or removes the background service |
| `netfiles mcp [PEER/SHARE ...]` | Runs an MCP server on stdio for AI agents |

Every command accepts `--lang en` or `--lang es`. Logs go to stderr; set `NETFILES_LOG=debug` for more detail.

## Configuration

Commands such as `share`, `pair` and `join` edit the configuration for you, but it is plain TOML and can be edited by hand:

- Linux: `~/.config/netfiles/config.toml`
- Windows: `%APPDATA%\netfiles\config.toml`

Host:

```toml
[node]
name = "laptop"

[[share]]
name = "storage"
path = 'D:\Storage'

[[peer]]
name = "debian"
id = "7QK4-M2XD-..."                       # node ID of the client
access = { storage = "read-write" }        # or "read-only"; no entry, no access
```

Client:

```toml
[node]
name = "debian"

[[peer]]
name = "laptop"
id = "PLJP-ESY6-..."
address = "192.168.1.20:7443"

[[mount]]
peer = "laptop"
share = "storage"
path = "/mnt/net"
cache_limit = "20GiB"                      # optional, 2 GiB by default
```

A running host reloads its `[[peer]]` sections when the file changes, so pairing a new machine does not need a restart. Changes to `[[share]]` need one.

Other locations: the node key lives next to the configuration (`node.key`), the host keeps its file ID table in `~/.local/share/netfiles` (`%LOCALAPPDATA%\netfiles` on Windows) and the client cache lives in `~/.cache/netfiles`.

## Using it with AI agents

There are two ways for an agent to work with files on another machine.

**Through the mount.** On a Linux machine with a mount, `/mnt/net` is a normal folder. Any agent that can read and write files can use it without extra setup.

**Through MCP.** `netfiles mcp` connects to shares directly, without FUSE, and speaks the Model Context Protocol over stdio. It works on Linux and Windows, and also on a machine that only has SSH access to the one that is paired.

With Claude Code:

```bash
claude mcp add netfiles -- netfiles mcp                  # every [[mount]] in the configuration
claude mcp add laptop-storage -- netfiles mcp laptop/storage
claude mcp add debian-files -- ssh debian netfiles mcp   # an agent on a third machine, over SSH
```

Any other MCP client:

```json
{
  "mcpServers": {
    "netfiles": { "command": "netfiles", "args": ["mcp", "laptop/storage"] }
  }
}
```

Tools: `list_shares`, `list_directory`, `read_file`, `write_file`, `create_directory`, `delete`, `move`, `stat`, `search` and `disk_space`. Paths are relative to the share root, `..` is refused, and the host still enforces each peer's read-only or read-write access. Writes go through the same versioned, write-through path as the mount.

## How it works

```
 HOST (Windows/Linux)                         CLIENT (Linux)
 +----------------------+                    +--------------------------+
 | netfiles host        |   QUIC + mTLS      | netfiles mount           |
 |  share: D:\Storage   |<------------------>|  FUSE on /mnt/net        |
 |  sandbox (cap-std)   |  requests          |  block cache on disk     |
 |  watcher (notify)    |------------------->|  local inodes            |
 |  file ID table       |  invalidations     |  reconnect and offline   |
 +----------------------+                    +--------------------------+
```

- **Identity.** Each node has an Ed25519 key. Its node ID is the SHA-256 of the public key, shown in base32 groups. TLS uses self-signed certificates and each side pins the other's node ID, so there is no certificate authority.
- **Pairing.** The code holds the host's node ID, its address and an 80-bit one-time secret. The client pins the host ID from the code, so the secret only ever travels to the right host, and the host only accepts the secret once, for 5 minutes, with at most 5 wrong attempts.
- **Protocol.** One request per QUIC stream, so many small reads run in parallel. Frames are a little-endian `u32` length plus a `postcard` message, at most 4 MiB. Directory listings carry attributes (like NFS `READDIRPLUS`), which keeps large folders fast. A control stream carries invalidations from the host.
- **Sandbox.** The host opens every path relative to the share root with `cap-std`, so `..`, absolute paths and symlinks pointing outside are refused. Windows hosts also refuse reserved names (`CON`, `NUL`, ...), invalid characters and alternate data streams.
- **Consistency.** The host is the single source of truth. Writes are write-through; `fsync` and closing a written file force the data to the host's disk. Each file has a version (`mtime`, size and a generation counter), and writes against an old version are refused with `Stale`.
- **Cache.** Attributes and listings are cached until the host invalidates them (and for at most 30 seconds as a safety net). Data blocks are stored on disk keyed by file, block and version, so a stale block can never be served for a newer version. When the host is unreachable, anything already cached can still be read; writes fail instead of being queued.

## Status and limits

- Linux clients only for now. A Windows client (WinFsp) and macOS come later.
- There is no NAT traversal yet. The two machines need a direct UDP path: same LAN, a VPN such as WireGuard or Tailscale, or UDP ports 7443-7444 forwarded to the host. Hole punching and a relay are planned.
- Symlinks on the host are not listed and cannot be created.
- No file locking between clients.
- Windows hosts have no Unix permissions: files show as `0644` and folders as `0755`, and `chmod` does nothing.

Next on the list: NAT traversal with hole punching and a self-hosted relay, rate limits per peer, protocol fuzzing, `.deb` packages, a native Windows service, and the WinFsp client.

## Development

```bash
cargo check --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p netfiles-integration-tests --test fuse -- --ignored   # Linux with /dev/fuse
cargo deny check
```

The workspace is split by responsibility: `netfiles-proto` (messages and framing), `netfiles-identity` (keys, node IDs, pairing secrets), `netfiles-net` (QUIC endpoints and peer pinning), `netfiles-host` (serving shares, sandbox, watcher), `netfiles-client` (RPC, caches, reconnection), `netfiles-vfs-fuse` (the FUSE adapter) and `netfiles` (the CLI). `netfiles-client` knows nothing about FUSE, so new platforms only need a new adapter.

## License

AGPL-3.0-or-later. See [LICENSE](LICENSE).
