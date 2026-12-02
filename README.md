# NetFiles

Usa una carpeta de otra máquina como si fuera local.

Lo hice porque tengo un servidor Debian con poco disco y una laptop con Windows con 1 TB libre. Con NetFiles el servidor ve el disco de la laptop como `/mnt/net` y lo usa como cualquier otra carpeta.

## Qué hace

- Monta una carpeta remota en Linux (FUSE). `ls`, `cp`, editores, `git` y `df -h` funcionan normal.
- El equipo que comparte puede ser Windows o Linux.
- Todo va cifrado (QUIC + TLS) y solo se conectan los equipos que emparejaste.
- Guarda en caché lo que lees, así que abrir un archivo por segunda vez es rápido.
- Si cambias algo en la laptop, el servidor lo ve casi al instante.
- Si la laptop se apaga, lo que ya estaba en caché se sigue pudiendo leer y se reconecta sola cuando vuelve.
- Tiene un servidor MCP para que agentes de IA puedan trabajar con los archivos.

## Instalar

Linux:

```bash
curl -fsSL https://raw.githubusercontent.com/zHolyWhite/NetFiler/main/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://raw.githubusercontent.com/zHolyWhite/NetFiler/main/install.ps1 | iex
```

También se puede compilar con Rust:

```bash
cargo install --git https://github.com/zHolyWhite/NetFiler netfiles --locked
```

## Uso

En la máquina que comparte (por ejemplo la laptop):

```powershell
netfiles share storage D:\Storage
netfiles service install host
netfiles pair
```

`pair` muestra un código que dura 5 minutos.

En la máquina que monta (por ejemplo el servidor):

```bash
sudo mkdir -p /mnt/net && sudo chown "$USER" /mnt/net
netfiles join 'CODIGO' --mount /mnt/net
netfiles service install mount
```

Listo. Para ver cómo va todo: `netfiles status`.

Si no quieres instalarlo como servicio, puedes usar `netfiles host` y `netfiles mount` directamente en una terminal.

## Configuración

La configuración está en `~/.config/netfiles/config.toml` (Linux) o `%APPDATA%\netfiles\config.toml` (Windows). Los comandos la llenan solos, pero se puede editar a mano. Por ejemplo, para cambiar el tamaño de la caché (2 GiB por defecto):

```toml
[[mount]]
peer = "laptop"
share = "storage"
path = "/mnt/net"
cache_limit = "20GiB"
```

## Agentes de IA

`netfiles mcp` permite que un agente liste, lea, escriba y busque archivos en las carpetas compartidas. Se configura como cualquier servidor MCP:

```json
{
  "mcpServers": {
    "netfiles": { "command": "netfiles", "args": ["mcp"] }
  }
}
```

Desde otra máquina también funciona por SSH: `ssh servidor netfiles mcp`.

## Limitaciones

- Por ahora solo se puede montar en Linux.
- Las dos máquinas tienen que verse por red (misma red local, una VPN como Tailscale o WireGuard, o los puertos UDP 7443-7444 abiertos).
- Sin conexión no se puede escribir.
- No hay enlaces simbólicos ni permisos Unix cuando la carpeta está en Windows.

## Licencia

AGPL-3.0-or-later
