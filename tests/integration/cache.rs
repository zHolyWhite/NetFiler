mod network;

use std::fs;
use std::time::Duration;

use netfiles_client::{ClientError, Inode, LinkState, ShareAccess};
use network::{start_host, storage};

const PATIENCE: Duration = Duration::from_secs(5);

async fn eventually<F, Fut>(mut check: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while tokio::time::Instant::now() < deadline {
        if check().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_made_on_the_host_reach_the_client() {
    let network = start_host(ShareAccess::ReadOnly).await;
    let root = network.share_dir.path().to_path_buf();
    fs::write(root.join("notes.txt"), "first").unwrap();
    let client = network.mount(&storage()).await.unwrap();
    let listing = client.read_dir(Inode::ROOT, None).await.unwrap();
    assert_eq!(listing.entries.len(), 1);
    let (notes, _) = client.lookup(Inode::ROOT, "notes.txt").await.unwrap();
    assert_eq!(client.read(notes, 0, 64).await.unwrap(), b"first");

    fs::write(root.join("added.txt"), "new").unwrap();
    fs::write(root.join("notes.txt"), "second version").unwrap();

    assert!(
        eventually(|| async {
            let listing = client.read_dir(Inode::ROOT, None).await.unwrap();
            listing
                .entries
                .iter()
                .any(|entry| entry.name == "added.txt")
        })
        .await
    );
    assert!(
        eventually(|| async { client.read(notes, 0, 64).await.unwrap() == b"second version" })
            .await
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn writes_from_one_client_invalidate_another() {
    let network = start_host(ShareAccess::ReadWrite).await;
    fs::write(network.share_dir.path().join("shared.txt"), "old").unwrap();
    let reader = network.mount(&storage()).await.unwrap();
    let writer = network.mount_uncached(&storage()).await.unwrap();
    let (seen, _) = reader.lookup(Inode::ROOT, "shared.txt").await.unwrap();
    assert_eq!(reader.read(seen, 0, 16).await.unwrap(), b"old");

    let (file, _) = writer.lookup(Inode::ROOT, "shared.txt").await.unwrap();
    writer.open_for_writing(file).await.unwrap();
    writer.write(file, 0, b"new").await.unwrap();

    assert!(eventually(|| async { reader.read(seen, 0, 16).await.unwrap() == b"new" }).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn cached_files_stay_readable_while_the_host_is_away() {
    let mut network = start_host(ShareAccess::ReadOnly).await;
    let root = network.share_dir.path().to_path_buf();
    let content: Vec<u8> = (0..2 * 1024 * 1024 + 5).map(|i| (i % 253) as u8).collect();
    fs::write(root.join("cached.bin"), &content).unwrap();
    fs::write(root.join("unread.txt"), "never read").unwrap();
    let client = network.mount(&storage()).await.unwrap();
    let (cached, _) = client.lookup(Inode::ROOT, "cached.bin").await.unwrap();
    let (unread, _) = client.lookup(Inode::ROOT, "unread.txt").await.unwrap();
    let len = content.len() as u32;
    assert_eq!(client.read(cached, 0, len).await.unwrap(), content);
    assert!(client.cache_usage().unwrap().used >= content.len() as u64);

    network.stop_host().await;
    let mut link = client.watch_link();
    link.wait_for(|state| *state == LinkState::Reconnecting)
        .await
        .unwrap();

    assert_eq!(client.read(cached, 0, len).await.unwrap(), content);
    assert!(matches!(
        client.read(unread, 0, 64).await,
        Err(ClientError::Offline)
    ));

    network.restart_host().await;
    tokio::time::timeout(
        Duration::from_secs(30),
        link.wait_for(|state| *state == LinkState::Connected),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(client.read(unread, 0, 64).await.unwrap(), b"never read");
}

#[tokio::test(flavor = "multi_thread")]
async fn late_invalidations_keep_the_last_version_readable_offline() {
    let mut network = start_host(ShareAccess::ReadOnly).await;
    let root = network.share_dir.path().to_path_buf();
    fs::write(root.join("edited.txt"), "first").unwrap();
    let client = network.mount(&storage()).await.unwrap();
    let (edited, _) = client.lookup(Inode::ROOT, "edited.txt").await.unwrap();
    assert_eq!(client.read(edited, 0, 64).await.unwrap(), b"first");

    fs::write(root.join("edited.txt"), "second").unwrap();
    assert!(eventually(|| async { client.read(edited, 0, 64).await.unwrap() == b"second" }).await);
    fs::write(root.join("edited.txt"), "second").unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;

    network.stop_host().await;
    client
        .watch_link()
        .wait_for(|state| *state == LinkState::Reconnecting)
        .await
        .unwrap();
    assert_eq!(client.read(edited, 0, 64).await.unwrap(), b"second");
    assert_eq!(
        client.lookup(Inode::ROOT, "edited.txt").await.unwrap().0,
        edited
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_block_cache_survives_a_remount() {
    let network = start_host(ShareAccess::ReadOnly).await;
    fs::write(network.share_dir.path().join("kept.txt"), "kept").unwrap();
    {
        let client = network.mount(&storage()).await.unwrap();
        let (kept, _) = client.lookup(Inode::ROOT, "kept.txt").await.unwrap();
        client.read(kept, 0, 16).await.unwrap();
        client.close();
    }
    let client = network.mount(&storage()).await.unwrap();
    assert_eq!(client.cache_usage().unwrap().used, 4);
}
