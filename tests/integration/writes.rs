mod network;

use std::fs;

use netfiles_client::{AttrChanges, ClientError, FsError, Inode, ShareAccess, UnixMode};
use network::{start_host, storage};

const MODE: UnixMode = UnixMode(0o644);

#[tokio::test]
async fn writes_large_files_in_chunks() {
    let network = start_host(ShareAccess::ReadWrite).await;
    let client = network.mount(&storage()).await.unwrap();
    assert_eq!(client.access(), ShareAccess::ReadWrite);
    let (file, _) = client.create(Inode::ROOT, "big.bin", MODE).await.unwrap();
    let content: Vec<u8> = (0..3 * 1024 * 1024 + 17).map(|i| (i % 251) as u8).collect();
    let version = client.write(file, 0, &content).await.unwrap();
    assert_eq!(version.size, content.len() as u64);
    client.fsync(file).await.unwrap();
    assert_eq!(
        fs::read(network.share_dir.path().join("big.bin")).unwrap(),
        content
    );
    let read_back = client.read(file, 0, content.len() as u32).await.unwrap();
    assert_eq!(read_back, content);
}

#[tokio::test]
async fn writes_to_many_files_in_parallel() {
    let network = start_host(ShareAccess::ReadWrite).await;
    let client = std::sync::Arc::new(network.mount(&storage()).await.unwrap());
    let (dir, _) = client
        .mkdir(Inode::ROOT, "objects", UnixMode(0o755))
        .await
        .unwrap();
    let mut tasks = tokio::task::JoinSet::new();
    for index in 0..32u32 {
        let client = client.clone();
        tasks.spawn(async move {
            let name = format!("obj{index:02}");
            let (file, _) = client.create(dir, &name, MODE).await?;
            for piece in 0..4u32 {
                let text = format!("{index}:{piece};");
                let offset = u64::from(piece) * text.len() as u64;
                client.write(file, offset, text.as_bytes()).await?;
            }
            Ok::<_, ClientError>(index)
        });
    }
    let mut finished = 0;
    while let Some(result) = tasks.join_next().await {
        result.unwrap().unwrap();
        finished += 1;
    }
    assert_eq!(finished, 32);
    let expected: String = (0..4).map(|piece| format!("7:{piece};")).collect();
    let written = fs::read_to_string(network.share_dir.path().join("objects/obj07")).unwrap();
    assert_eq!(written, expected);
}

#[tokio::test]
async fn concurrent_writers_get_stale_instead_of_overwriting() {
    let network = start_host(ShareAccess::ReadWrite).await;
    let first = network.mount(&storage()).await.unwrap();
    let second = network.mount(&storage()).await.unwrap();
    let (file_a, _) = first.create(Inode::ROOT, "shared.txt", MODE).await.unwrap();
    let (file_b, _) = second.lookup(Inode::ROOT, "shared.txt").await.unwrap();
    first.open_for_writing(file_a).await.unwrap();
    second.open_for_writing(file_b).await.unwrap();

    second.write(file_b, 0, b"second").await.unwrap();
    let lost = first.write(file_a, 0, b"first").await;
    assert!(matches!(lost, Err(ClientError::Fs(FsError::Stale))));
    let still_lost = first.write(file_a, 0, b"again").await;
    assert!(matches!(still_lost, Err(ClientError::Fs(FsError::Stale))));
    assert_eq!(
        fs::read(network.share_dir.path().join("shared.txt")).unwrap(),
        b"second"
    );

    first.open_for_writing(file_a).await.unwrap();
    first.write(file_a, 6, b"+first").await.unwrap();
    assert_eq!(
        fs::read(network.share_dir.path().join("shared.txt")).unwrap(),
        b"second+first"
    );
}

#[tokio::test]
async fn truncates_and_renames_like_an_editor_saving() {
    let network = start_host(ShareAccess::ReadWrite).await;
    let client = network.mount(&storage()).await.unwrap();
    let (original, _) = client.create(Inode::ROOT, "notes.md", MODE).await.unwrap();
    client.write(original, 0, b"old content").await.unwrap();

    let (temp, _) = client
        .create(Inode::ROOT, ".notes.md.swp", MODE)
        .await
        .unwrap();
    client.write(temp, 0, b"new").await.unwrap();
    client.fsync(temp).await.unwrap();
    client
        .rename((Inode::ROOT, ".notes.md.swp"), (Inode::ROOT, "notes.md"))
        .await
        .unwrap();
    let (current, attrs) = client.lookup(Inode::ROOT, "notes.md").await.unwrap();
    assert_eq!(current, temp);
    assert_eq!(attrs.size(), 3);

    let truncate = AttrChanges {
        size: Some(1),
        ..AttrChanges::default()
    };
    assert_eq!(client.set_attr(current, truncate).await.unwrap().size(), 1);
    assert_eq!(client.read(current, 0, 16).await.unwrap(), b"n");
}

#[tokio::test]
async fn read_only_peers_are_refused() {
    let network = start_host(ShareAccess::ReadOnly).await;
    let client = network.mount(&storage()).await.unwrap();
    assert_eq!(client.access(), ShareAccess::ReadOnly);
    let refused = client.create(Inode::ROOT, "x", MODE).await;
    assert!(matches!(refused, Err(ClientError::Fs(FsError::ReadOnly))));
    assert!(!network.share_dir.path().join("x").exists());
}
