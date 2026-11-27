mod network;

use std::fs;
use std::sync::Arc;

use netfiles_client::{ClientError, FileKind, FsError, Inode, ShareAccess};
use netfiles_proto::ShareName;
use network::{start_host, storage};

#[tokio::test]
async fn browses_and_reads_a_share() {
    let network = start_host(ShareAccess::ReadOnly).await;
    let root = network.share_dir.path();
    fs::create_dir(root.join("docs")).unwrap();
    fs::write(
        root.join("docs").join("plan.md"),
        "first line\nsecond line\n",
    )
    .unwrap();
    fs::write(root.join("readme.txt"), "hi").unwrap();
    let client = network.mount(&storage()).await.unwrap();

    let listing = client.read_dir(Inode::ROOT, None).await.unwrap();
    let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["docs", "readme.txt"]);
    assert_eq!(listing.entries[0].attrs.kind, FileKind::Directory);

    let (docs, _) = client.lookup(Inode::ROOT, "docs").await.unwrap();
    assert_eq!(docs, listing.entries[0].inode);
    let (plan, attrs) = client.lookup(docs, "plan.md").await.unwrap();
    assert_eq!(attrs.size(), 23);
    assert_eq!(
        client.read(plan, 0, 4096).await.unwrap(),
        b"first line\nsecond line\n"
    );
    assert_eq!(client.read(plan, 11, 6).await.unwrap(), b"second");
    assert_eq!(client.get_attr(plan).await.unwrap().size(), 23);
    assert!(client.stat_fs().await.unwrap().total_bytes > 0);
}

#[tokio::test]
async fn reads_larger_than_one_request() {
    let network = start_host(ShareAccess::ReadOnly).await;
    let content: Vec<u8> = (0..3 * 1024 * 1024 + 17).map(|i| (i % 251) as u8).collect();
    fs::write(network.share_dir.path().join("big.bin"), &content).unwrap();
    let client = network.mount(&storage()).await.unwrap();
    let (big, _) = client.lookup(Inode::ROOT, "big.bin").await.unwrap();
    let len = u32::try_from(content.len()).unwrap();
    assert_eq!(client.read(big, 0, len + 100).await.unwrap(), content);
}

#[tokio::test]
async fn serves_many_requests_in_parallel() {
    let network = start_host(ShareAccess::ReadOnly).await;
    for index in 0..64 {
        fs::write(
            network.share_dir.path().join(format!("{index}.txt")),
            index.to_string(),
        )
        .unwrap();
    }
    let client = Arc::new(network.mount(&storage()).await.unwrap());
    let lookups = (0..64).map(|index| {
        let client = client.clone();
        tokio::spawn(async move {
            let (file, _) = client.lookup(Inode::ROOT, &format!("{index}.txt")).await?;
            let bytes = client.read(file, 0, 16).await?;
            Ok::<_, ClientError>((index, bytes))
        })
    });
    for lookup in lookups {
        let (index, bytes) = lookup.await.unwrap().unwrap();
        assert_eq!(bytes, index.to_string().as_bytes());
    }
}

#[tokio::test]
async fn host_errors_reach_the_client() {
    let network = start_host(ShareAccess::ReadOnly).await;
    let client = network.mount(&storage()).await.unwrap();
    let missing = client.lookup(Inode::ROOT, "missing").await;
    assert!(matches!(missing, Err(ClientError::Fs(FsError::NotFound))));
    let escape = client.lookup(Inode::ROOT, "..").await;
    assert!(matches!(escape, Err(ClientError::Fs(FsError::InvalidName))));
}

#[tokio::test]
async fn shares_without_access_are_not_offered() {
    let network = start_host(ShareAccess::ReadOnly).await;
    let other = ShareName::try_from("other".to_string()).unwrap();
    let result = network.mount(&other).await;
    assert!(matches!(result, Err(ClientError::ShareNotOffered(_))));
}
