mod fixture;

use std::fs;

use fixture::fixture;
use netfiles_host::PeerAccess;
use netfiles_proto::{
    FileId, FileKind, FsError, Hello, HelloReply, MAX_DIR_PAGE_ENTRIES, MAX_READ_LEN,
    PROTOCOL_VERSION, ProtocolVersion, Reply, Request, ShareAccess,
};

#[test]
fn lists_files_and_directories_sorted_with_attrs() {
    let fx = fixture();
    fs::write(fx.share_dir.path().join("b.txt"), "hello").unwrap();
    fs::create_dir(fx.share_dir.path().join("a-dir")).unwrap();
    let page = fx.page(fx.root(), None);
    let listed: Vec<(&str, FileKind, u64)> = page
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.entry.attrs.kind, e.entry.attrs.size()))
        .collect();
    assert_eq!(listed[0].0, "a-dir");
    assert_eq!(listed[0].1, FileKind::Directory);
    assert_eq!(listed[1], ("b.txt", FileKind::File, 5));
    assert_eq!(page.next_cursor, None);
}

#[test]
fn lookup_returns_the_same_id_as_the_listing() {
    let fx = fixture();
    fs::create_dir(fx.share_dir.path().join("docs")).unwrap();
    let listed = fx.page(fx.root(), None).entries[0].entry.file;
    assert_eq!(fx.lookup(fx.root(), "docs").unwrap().file, listed);
}

#[test]
fn pages_large_directories_by_name() {
    let fx = fixture();
    let total = MAX_DIR_PAGE_ENTRIES + 10;
    for index in 0..total {
        fs::write(fx.share_dir.path().join(format!("f{index:04}")), "").unwrap();
    }
    let first = fx.page(fx.root(), None);
    assert_eq!(first.entries.len(), MAX_DIR_PAGE_ENTRIES);
    let second = fx.page(fx.root(), first.next_cursor.clone());
    assert_eq!(second.entries.len(), 10);
    assert_eq!(second.next_cursor, None);
    assert!(first.entries.last().unwrap().name < second.entries[0].name);
}

#[test]
fn reads_ranges_of_a_file() {
    let fx = fixture();
    fs::create_dir(fx.share_dir.path().join("docs")).unwrap();
    fs::write(
        fx.share_dir.path().join("docs").join("plan.md"),
        "0123456789",
    )
    .unwrap();
    let docs = fx.lookup(fx.root(), "docs").unwrap().file;
    let plan = fx.lookup(docs, "plan.md").unwrap().file;
    assert_eq!(fx.read(plan, 0, 4).unwrap(), b"0123");
    assert_eq!(fx.read(plan, 8, 100).unwrap(), b"89");
    assert_eq!(fx.read(plan, 50, 10).unwrap(), b"");
}

#[test]
fn rejects_reads_above_the_limit_and_on_directories() {
    let fx = fixture();
    fs::write(fx.share_dir.path().join("f"), "x").unwrap();
    let file = fx.lookup(fx.root(), "f").unwrap().file;
    assert_eq!(
        fx.read(file, 0, MAX_READ_LEN + 1),
        Err(FsError::InvalidArgument)
    );
    assert_eq!(fx.read(fx.root(), 0, 1), Err(FsError::IsADirectory));
}

#[test]
fn rejects_names_that_would_leave_the_directory() {
    let fx = fixture();
    for name in ["..", ".", "", "a/b", "nul\0"] {
        assert_eq!(
            fx.lookup(fx.root(), name),
            Err(FsError::InvalidName),
            "{name:?}"
        );
    }
}

#[test]
fn lookup_below_a_file_is_not_a_directory() {
    let fx = fixture();
    fs::write(fx.share_dir.path().join("f"), "x").unwrap();
    let file = fx.lookup(fx.root(), "f").unwrap().file;
    assert_eq!(fx.lookup(file, "x"), Err(FsError::NotADirectory));
    assert_eq!(fx.lookup(fx.root(), "missing"), Err(FsError::NotFound));
}

#[cfg(unix)]
#[test]
fn symlinks_are_neither_listed_nor_resolved() {
    let fx = fixture();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret"), "s").unwrap();
    std::os::unix::fs::symlink(outside.path(), fx.share_dir.path().join("escape")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", fx.share_dir.path().join("passwd")).unwrap();
    assert!(fx.page(fx.root(), None).entries.is_empty());
    assert_eq!(fx.lookup(fx.root(), "escape"), Err(FsError::NotFound));
    assert_eq!(fx.lookup(fx.root(), "passwd"), Err(FsError::NotFound));
}

#[test]
fn peers_without_access_see_no_shares_and_cannot_use_ids() {
    let fx = fixture();
    let stranger = PeerAccess::default();
    assert!(fx.welcome(&stranger).shares.is_empty());
    let root = fx.root();
    let denied = fx.host.respond(&stranger, Request::GetAttr { file: root });
    assert_eq!(denied, Err(FsError::PermissionDenied));
}

#[test]
fn unknown_ids_are_not_found() {
    let fx = fixture();
    let missing = fx.ask(Request::GetAttr {
        file: FileId(u64::MAX),
    });
    assert_eq!(missing, Err(FsError::NotFound));
}

#[test]
fn reports_disk_space_of_the_share() {
    let fx = fixture();
    match fx.ask(Request::StatFs { file: fx.root() }).unwrap() {
        Reply::FsStats(stats) => {
            assert!(stats.total_bytes > 0);
            assert!(stats.free_bytes <= stats.total_bytes);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn refuses_other_protocol_versions() {
    let fx = fixture();
    let hello = Hello {
        version: ProtocolVersion(PROTOCOL_VERSION.0 + 1),
    };
    assert_eq!(
        fx.host.greet(&fx.reader, &hello),
        HelloReply::Unsupported {
            version: PROTOCOL_VERSION
        }
    );
}

#[test]
fn welcome_tells_each_peer_its_access() {
    let fx = fixture();
    assert_eq!(
        fx.welcome(&fx.reader).shares[0].access,
        ShareAccess::ReadOnly
    );
    assert_eq!(
        fx.welcome(&fx.writer).shares[0].access,
        ShareAccess::ReadWrite
    );
}
