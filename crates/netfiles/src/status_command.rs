use crate::byte_size::ByteSize;
use crate::catalog::{Catalog, Message};
use crate::paths::StateDir;
use crate::status::{Report, StatusEntry, read_all};

pub fn run(catalog: &Catalog, json: bool) -> anyhow::Result<()> {
    let entries = read_all(&StateDir::for_current_user()?.status_dir());
    if json {
        println!("{}", serde_json::to_string_pretty(&entries)?);
        return Ok(());
    }
    if entries.is_empty() {
        println!("{}", catalog.text(Message::StatusNothing, &[]));
    }
    for entry in &entries {
        println!("{}", describe(catalog, entry));
    }
    Ok(())
}

fn describe(catalog: &Catalog, entry: &StatusEntry) -> String {
    match &entry.report {
        Report::Host { listen, shares } => {
            let state = if entry.running {
                catalog.text(Message::StatusRunning, &[])
            } else {
                catalog.text(Message::StatusNotRunning, &[])
            };
            catalog.text(
                Message::StatusHost,
                &[
                    ("shares", &shares.join(", ")),
                    ("address", listen),
                    ("state", &state),
                ],
            )
        }
        Report::Mount {
            peer,
            share,
            path,
            address,
            connected,
            cache_used,
            cache_limit,
        } => {
            let state = match (entry.running, connected) {
                (false, _) => catalog.text(Message::StatusNotRunning, &[]),
                (true, true) => catalog.text(Message::StatusConnected, &[("address", address)]),
                (true, false) => catalog.text(Message::StatusReconnecting, &[("address", address)]),
            };
            let cache = match (cache_used, cache_limit) {
                (Some(used), Some(limit)) => catalog.text(
                    Message::StatusCache,
                    &[("used", &ByteSize(*used)), ("limit", &ByteSize(*limit))],
                ),
                _ => String::new(),
            };
            catalog.text(
                Message::StatusMount,
                &[
                    ("peer", peer),
                    ("share", share),
                    ("path", path),
                    ("state", &state),
                    ("cache", &cache),
                ],
            )
        }
    }
}
