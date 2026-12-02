use std::collections::VecDeque;

use netfiles_client::{
    AttrChanges, Attrs, Client, ClientError, FileKind, FsError, Inode, LinkState, ListedEntry,
    ShareAccess, UnixMode,
};
use serde_json::{Value, json};

use super::base64;
use super::share_paths::{components, failure, resolve, resolve_parent};
use crate::byte_size::ByteSize;

const DEFAULT_READ_LEN: u64 = 256 * 1024;
const MAX_READ_LEN: u64 = 1024 * 1024;
const MAX_WRITE_LEN: usize = 16 * 1024 * 1024;
const DEFAULT_SEARCH_RESULTS: u64 = 100;
const MAX_SEARCH_RESULTS: u64 = 500;
const MAX_SEARCHED_DIRS: usize = 5000;
const FILE_MODE: UnixMode = UnixMode(0o644);
const DIR_MODE: UnixMode = UnixMode(0o755);

#[derive(Debug)]
pub struct ToolError(String);

impl ToolError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    pub fn message(&self) -> &str {
        &self.0
    }
}

pub struct MountedShare {
    pub label: String,
    pub client: Client,
}

pub struct MountedShares(pub Vec<MountedShare>);

impl MountedShares {
    fn pick(&self, args: &Value) -> Result<&Client, ToolError> {
        let wanted = args.get("share").and_then(Value::as_str);
        let found = match wanted {
            Some(name) => self.0.iter().find(|mounted| {
                mounted.label == name
                    || mounted
                        .label
                        .split_once('/')
                        .is_some_and(|(_, share)| share == name)
            }),
            None if self.0.len() == 1 => self.0.first(),
            None => None,
        };
        found.map(|mounted| &mounted.client).ok_or_else(|| {
            let labels: Vec<&str> = self.0.iter().map(|m| m.label.as_str()).collect();
            ToolError::new(format!(
                "choose a share with the share argument: {}",
                labels.join(", ")
            ))
        })
    }
}

pub fn definitions() -> Value {
    let share = json!({"type": "string", "description": "Share as peer/share or just the share name. Optional when only one share is available."});
    let path = |description: &str| json!({"type": "string", "description": description});
    json!([
        {
            "name": "list_shares",
            "description": "List the Net Files shares this server can reach, with access level and connection state.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "list_directory",
            "description": "List a directory of a share with each entry's kind, size and modification time.",
            "inputSchema": {"type": "object", "properties": {"share": share, "path": path("Directory inside the share, '/' for the root.")}}
        },
        {
            "name": "read_file",
            "description": "Read a file. Text is returned as is; binary data is returned as base64. Long files are read in pieces with offset and length.",
            "inputSchema": {"type": "object", "required": ["path"], "properties": {
                "share": share, "path": path("File inside the share."),
                "offset": {"type": "integer", "minimum": 0, "description": "Byte offset to start reading at."},
                "length": {"type": "integer", "minimum": 1, "maximum": MAX_READ_LEN, "description": "Bytes to read, 262144 by default."}
            }}
        },
        {
            "name": "write_file",
            "description": "Write a file on the share. The write is confirmed only once the host has stored it on disk.",
            "inputSchema": {"type": "object", "required": ["path", "content"], "properties": {
                "share": share, "path": path("File inside the share."),
                "content": {"type": "string", "description": "Text to write, or base64 when encoding is base64."},
                "encoding": {"type": "string", "enum": ["utf-8", "base64"]},
                "mode": {"type": "string", "enum": ["overwrite", "append", "create"], "description": "overwrite replaces the file, append adds to its end, create fails if it exists."}
            }}
        },
        {
            "name": "create_directory",
            "description": "Create a directory and any missing parents.",
            "inputSchema": {"type": "object", "required": ["path"], "properties": {"share": share, "path": path("Directory to create.")}}
        },
        {
            "name": "delete",
            "description": "Delete a file or an empty directory.",
            "inputSchema": {"type": "object", "required": ["path"], "properties": {"share": share, "path": path("File or empty directory to delete.")}}
        },
        {
            "name": "move",
            "description": "Move or rename a file or directory inside a share. An existing file at the destination is replaced.",
            "inputSchema": {"type": "object", "required": ["from", "to"], "properties": {"share": share, "from": path("Current path."), "to": path("New path.")}}
        },
        {
            "name": "stat",
            "description": "Show the kind, size, permissions and modification time of a path.",
            "inputSchema": {"type": "object", "required": ["path"], "properties": {"share": share, "path": path("Path inside the share.")}}
        },
        {
            "name": "search",
            "description": "Find files and directories whose name contains a text, case-insensitively, below a directory.",
            "inputSchema": {"type": "object", "required": ["pattern"], "properties": {
                "share": share, "path": path("Directory to search in, the root by default."),
                "pattern": {"type": "string"},
                "max_results": {"type": "integer", "minimum": 1, "maximum": MAX_SEARCH_RESULTS}
            }}
        },
        {
            "name": "disk_space",
            "description": "Show the total and free space of the disk that holds a share.",
            "inputSchema": {"type": "object", "properties": {"share": share}}
        }
    ])
}

pub async fn call(shares: &MountedShares, name: &str, args: &Value) -> Result<String, ToolError> {
    match name {
        "list_shares" => Ok(list_shares(shares)),
        "list_directory" => list_directory(shares.pick(args)?, args).await,
        "read_file" => read_file(shares.pick(args)?, args).await,
        "write_file" => write_file(shares.pick(args)?, args).await,
        "create_directory" => create_directory(shares.pick(args)?, args).await,
        "delete" => delete(shares.pick(args)?, args).await,
        "move" => move_path(shares.pick(args)?, args).await,
        "stat" => stat(shares.pick(args)?, args).await,
        "search" => search(shares.pick(args)?, args).await,
        "disk_space" => disk_space(shares.pick(args)?).await,
        other => Err(ToolError::new(format!("unknown tool {other}"))),
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, ToolError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolError::new(format!("missing text argument {key}")))
}

fn optional_text<'a>(args: &'a Value, key: &str, default: &'a str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or(default)
}

fn optional_number(args: &Value, key: &str, default: u64) -> u64 {
    args.get(key).and_then(Value::as_u64).unwrap_or(default)
}

fn kind_name(kind: FileKind) -> &'static str {
    match kind {
        FileKind::File => "file",
        FileKind::Directory => "directory",
    }
}

fn modified_unix(attrs: &Attrs) -> i64 {
    attrs.version.mtime_ns.div_euclid(1_000_000_000)
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default()
}

fn list_shares(shares: &MountedShares) -> String {
    let listed: Vec<Value> = shares
        .0
        .iter()
        .map(|mounted| {
            json!({
                "share": mounted.label,
                "access": match mounted.client.access() {
                    ShareAccess::ReadOnly => "read-only",
                    ShareAccess::ReadWrite => "read-write",
                },
                "connected": mounted.client.link_state() == LinkState::Connected,
            })
        })
        .collect();
    pretty(&Value::Array(listed))
}

async fn full_listing(client: &Client, dir: Inode) -> Result<Vec<ListedEntry>, ClientError> {
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = client.read_dir(dir, cursor).await?;
        entries.extend(page.entries);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return Ok(entries),
        }
    }
}

async fn directory(client: &Client, path: &str) -> Result<Inode, ToolError> {
    let (inode, attrs) = resolve(client, path).await?;
    if attrs.kind != FileKind::Directory {
        return Err(ToolError::new(format!("{path} is not a directory")));
    }
    Ok(inode)
}

async fn list_directory(client: &Client, args: &Value) -> Result<String, ToolError> {
    let path = optional_text(args, "path", "/");
    let dir = directory(client, path).await?;
    let entries = full_listing(client, dir)
        .await
        .map_err(|error| failure(error, path))?;
    let listed: Vec<Value> = entries
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "kind": kind_name(entry.attrs.kind),
                "size": entry.attrs.size(),
                "modified_unix": modified_unix(&entry.attrs),
            })
        })
        .collect();
    Ok(pretty(&Value::Array(listed)))
}

async fn read_file(client: &Client, args: &Value) -> Result<String, ToolError> {
    let path = text(args, "path")?;
    let offset = optional_number(args, "offset", 0);
    let length = optional_number(args, "length", DEFAULT_READ_LEN).clamp(1, MAX_READ_LEN);
    let (inode, attrs) = resolve(client, path).await?;
    if attrs.kind == FileKind::Directory {
        return Err(ToolError::new(format!("{path} is a directory")));
    }
    let bytes = client
        .read(inode, offset, length as u32)
        .await
        .map_err(|error| failure(error, path))?;
    let end = offset + bytes.len() as u64;
    let rest = attrs.size().saturating_sub(end);
    match utf8_prefix(&bytes) {
        Some(prefix) => {
            let mut answer = prefix.to_owned();
            let next = offset + prefix.len() as u64;
            if next < attrs.size() {
                answer.push_str(&format!(
                    "\n[read {} of {} bytes; continue with offset {next}]",
                    next,
                    attrs.size()
                ));
            }
            Ok(answer)
        }
        None => Ok(pretty(&json!({
            "encoding": "base64",
            "offset": offset,
            "bytes_read": bytes.len(),
            "bytes_left": rest,
            "content": base64::encode(&bytes),
        }))),
    }
}

fn utf8_prefix(bytes: &[u8]) -> Option<&str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(error) if error.error_len().is_none() && error.valid_up_to() > 0 => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).ok()
        }
        Err(_) => None,
    }
}

async fn write_file(client: &Client, args: &Value) -> Result<String, ToolError> {
    let path = text(args, "path")?;
    let content = text(args, "content")?;
    let bytes = match optional_text(args, "encoding", "utf-8") {
        "base64" => {
            base64::decode(content).ok_or_else(|| ToolError::new("content is not valid base64"))?
        }
        _ => content.as_bytes().to_vec(),
    };
    if bytes.len() > MAX_WRITE_LEN {
        return Err(ToolError::new("content is larger than 16 MiB"));
    }
    let mode = optional_text(args, "mode", "overwrite");
    let (parent, name) = resolve_parent(client, path).await?;
    let fail = |error| failure(error, path);
    let (inode, offset) = match client.lookup(parent, name).await {
        Ok((_, attrs)) if attrs.kind == FileKind::Directory => {
            return Err(ToolError::new(format!("{path} is a directory")));
        }
        Ok(_) if mode == "create" => {
            return Err(ToolError::new(format!("{path} already exists")));
        }
        Ok((inode, _)) => {
            let attrs = client.open_for_writing(inode).await.map_err(fail)?;
            if mode == "append" {
                (inode, attrs.size())
            } else {
                let changes = AttrChanges {
                    size: Some(0),
                    ..AttrChanges::default()
                };
                client.set_attr(inode, changes).await.map_err(fail)?;
                (inode, 0)
            }
        }
        Err(ClientError::Fs(FsError::NotFound)) => {
            let (inode, _) = client.create(parent, name, FILE_MODE).await.map_err(fail)?;
            (inode, 0)
        }
        Err(error) => return Err(fail(error)),
    };
    if !bytes.is_empty() {
        client.write(inode, offset, &bytes).await.map_err(fail)?;
    }
    client.fsync(inode).await.map_err(fail)?;
    Ok(format!("wrote {} bytes to {path}", bytes.len()))
}

async fn create_directory(client: &Client, args: &Value) -> Result<String, ToolError> {
    let path = text(args, "path")?;
    let mut parent = Inode::ROOT;
    for name in components(path)? {
        parent = match client.lookup(parent, name).await {
            Ok((inode, attrs)) if attrs.kind == FileKind::Directory => inode,
            Ok(_) => {
                return Err(ToolError::new(format!(
                    "{name} exists and is not a directory"
                )));
            }
            Err(ClientError::Fs(FsError::NotFound)) => {
                match client.mkdir(parent, name, DIR_MODE).await {
                    Ok((inode, _)) => inode,
                    Err(ClientError::Fs(FsError::AlreadyExists)) => {
                        client
                            .lookup(parent, name)
                            .await
                            .map_err(|e| failure(e, path))?
                            .0
                    }
                    Err(error) => return Err(failure(error, path)),
                }
            }
            Err(error) => return Err(failure(error, path)),
        };
    }
    Ok(format!("{path} is a directory"))
}

async fn delete(client: &Client, args: &Value) -> Result<String, ToolError> {
    let path = text(args, "path")?;
    let (parent, name) = resolve_parent(client, path).await?;
    let (_, attrs) = client
        .lookup(parent, name)
        .await
        .map_err(|error| failure(error, path))?;
    let removed = match attrs.kind {
        FileKind::File => client.unlink(parent, name).await,
        FileKind::Directory => client.rmdir(parent, name).await,
    };
    removed.map_err(|error| failure(error, path))?;
    Ok(format!("deleted {path}"))
}

async fn move_path(client: &Client, args: &Value) -> Result<String, ToolError> {
    let from = text(args, "from")?;
    let to = text(args, "to")?;
    let source = resolve_parent(client, from).await?;
    let target = resolve_parent(client, to).await?;
    client
        .rename(source, target)
        .await
        .map_err(|error| failure(error, from))?;
    Ok(format!("moved {from} to {to}"))
}

async fn stat(client: &Client, args: &Value) -> Result<String, ToolError> {
    let path = text(args, "path")?;
    let (_, attrs) = resolve(client, path).await?;
    Ok(pretty(&json!({
        "path": path,
        "kind": kind_name(attrs.kind),
        "size": attrs.size(),
        "mode": format!("{:o}", attrs.mode.0),
        "modified_unix": modified_unix(&attrs),
    })))
}

async fn search(client: &Client, args: &Value) -> Result<String, ToolError> {
    let start = optional_text(args, "path", "/");
    let pattern = text(args, "pattern")?.to_lowercase();
    let limit = optional_number(args, "max_results", DEFAULT_SEARCH_RESULTS)
        .clamp(1, MAX_SEARCH_RESULTS) as usize;
    let root = directory(client, start).await?;
    let prefix = components(start)?.join("/");
    let mut pending = VecDeque::from([(root, prefix)]);
    let mut found = Vec::new();
    let mut searched = 0;
    while let Some((dir, dir_path)) = pending.pop_front() {
        searched += 1;
        if searched > MAX_SEARCHED_DIRS || found.len() >= limit {
            break;
        }
        let Ok(entries) = full_listing(client, dir).await else {
            continue;
        };
        for entry in entries {
            let entry_path = if dir_path.is_empty() {
                entry.name.clone()
            } else {
                format!("{dir_path}/{}", entry.name)
            };
            if entry.name.to_lowercase().contains(&pattern) && found.len() < limit {
                found.push(json!({"path": entry_path, "kind": kind_name(entry.attrs.kind)}));
            }
            if entry.attrs.kind == FileKind::Directory {
                pending.push_back((entry.inode, entry_path));
            }
        }
    }
    Ok(pretty(&Value::Array(found)))
}

async fn disk_space(client: &Client) -> Result<String, ToolError> {
    let stats = client
        .stat_fs()
        .await
        .map_err(|error| failure(error, "/"))?;
    Ok(pretty(&json!({
        "total_bytes": stats.total_bytes,
        "free_bytes": stats.free_bytes,
        "total": ByteSize(stats.total_bytes).to_string(),
        "free": ByteSize(stats.free_bytes).to_string(),
    })))
}

#[cfg(test)]
mod tests {
    use super::utf8_prefix;

    #[test]
    fn keeps_text_cut_in_the_middle_of_a_character() {
        let text = "año".as_bytes();
        assert_eq!(utf8_prefix(&text[..2]), Some("a"));
        assert_eq!(utf8_prefix(text), Some("año"));
        assert_eq!(utf8_prefix(&[0xFF, 0x00]), None);
    }
}
