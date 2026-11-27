mod fixture;

use std::fs;

use fixture::{Fixture, fixture};
use netfiles_proto::{
    AttrChanges, Attrs, Entry, FileId, FileKind, FileVersion, FsError, MAX_WRITE_LEN, Reply,
    Request, TimeChange, UnixMode,
};

impl Fixture {
    fn create(&self, parent: FileId, name: &str) -> Result<Entry, FsError> {
        match self.ask_as_writer(Request::Create {
            parent,
            name: name.into(),
            mode: UnixMode(0o640),
        })? {
            Reply::Entry(entry) => Ok(entry),
            other => panic!("{other:?}"),
        }
    }

    fn mkdir(&self, parent: FileId, name: &str) -> Result<Entry, FsError> {
        match self.ask_as_writer(Request::Mkdir {
            parent,
            name: name.into(),
            mode: UnixMode(0o750),
        })? {
            Reply::Entry(entry) => Ok(entry),
            other => panic!("{other:?}"),
        }
    }

    fn write(
        &self,
        file: FileId,
        offset: u64,
        bytes: &[u8],
        expected: FileVersion,
    ) -> Result<FileVersion, FsError> {
        match self.ask_as_writer(Request::Write {
            file,
            offset,
            bytes: bytes.to_vec(),
            expected,
        })? {
            Reply::Written(version) => Ok(version),
            other => panic!("{other:?}"),
        }
    }

    fn set_attr(
        &self,
        file: FileId,
        changes: AttrChanges,
        expected: FileVersion,
    ) -> Result<Attrs, FsError> {
        match self.ask_as_writer(Request::SetAttr {
            file,
            changes,
            expected,
        })? {
            Reply::Attrs(attrs) => Ok(attrs),
            other => panic!("{other:?}"),
        }
    }

    fn attrs(&self, file: FileId) -> Attrs {
        match self.ask(Request::GetAttr { file }).unwrap() {
            Reply::Attrs(attrs) => attrs,
            other => panic!("{other:?}"),
        }
    }

    fn remove(&self, request: Request) -> Result<(), FsError> {
        match self.ask_as_writer(request)? {
            Reply::Done => Ok(()),
            other => panic!("{other:?}"),
        }
    }

    fn rename(&self, from: (FileId, &str), to: (FileId, &str)) -> Result<(), FsError> {
        self.remove(Request::Rename {
            from_parent: from.0,
            from_name: from.1.into(),
            to_parent: to.0,
            to_name: to.1.into(),
        })
    }
}

#[test]
fn creates_writes_and_reads_back() {
    let fx = fixture();
    let created = fx.create(fx.root(), "notes.txt").unwrap();
    assert_eq!(created.attrs.kind, FileKind::File);
    assert_eq!(created.attrs.size(), 0);
    let first = fx
        .write(created.file, 0, b"hello", created.attrs.version)
        .unwrap();
    let second = fx.write(created.file, 5, b" world", first).unwrap();
    assert_eq!(second.size, 11);
    assert!(second.generation > first.generation);
    assert_eq!(fx.read(created.file, 0, 64).unwrap(), b"hello world");
    assert_eq!(
        fs::read(fx.share_dir.path().join("notes.txt")).unwrap(),
        b"hello world"
    );
}

#[test]
fn writes_with_an_old_version_are_stale() {
    let fx = fixture();
    let created = fx.create(fx.root(), "f").unwrap();
    let initial = created.attrs.version;
    fx.write(created.file, 0, b"mine", initial).unwrap();
    assert_eq!(
        fx.write(created.file, 0, b"lost", initial),
        Err(FsError::Stale)
    );
    assert_eq!(fx.read(created.file, 0, 64).unwrap(), b"mine");
}

#[test]
fn changes_made_on_the_host_make_writes_stale() {
    let fx = fixture();
    let created = fx.create(fx.root(), "f").unwrap();
    fs::write(fx.share_dir.path().join("f"), "changed locally").unwrap();
    assert_eq!(
        fx.write(created.file, 0, b"x", created.attrs.version),
        Err(FsError::Stale)
    );
}

#[test]
fn generations_survive_in_the_attrs() {
    let fx = fixture();
    let created = fx.create(fx.root(), "f").unwrap();
    let written = fx
        .write(created.file, 0, b"abc", created.attrs.version)
        .unwrap();
    assert_eq!(fx.attrs(created.file).version, written);
    assert_eq!(fx.lookup(fx.root(), "f").unwrap().attrs.version, written);
}

#[test]
fn read_only_peers_cannot_modify() {
    let fx = fixture();
    fs::write(fx.share_dir.path().join("f"), "x").unwrap();
    let entry = fx.lookup(fx.root(), "f").unwrap();
    let requests = [
        Request::Write {
            file: entry.file,
            offset: 0,
            bytes: b"y".to_vec(),
            expected: entry.attrs.version,
        },
        Request::Create {
            parent: fx.root(),
            name: "new".into(),
            mode: UnixMode(0o644),
        },
        Request::Unlink {
            parent: fx.root(),
            name: "f".into(),
        },
        Request::Fsync { file: entry.file },
    ];
    for request in requests {
        assert_eq!(
            fx.ask(request.clone()),
            Err(FsError::ReadOnly),
            "{request:?}"
        );
    }
    assert_eq!(fs::read(fx.share_dir.path().join("f")).unwrap(), b"x");
}

#[test]
fn writes_above_the_limit_are_rejected() {
    let fx = fixture();
    let created = fx.create(fx.root(), "f").unwrap();
    let too_big = vec![0; MAX_WRITE_LEN as usize + 1];
    assert_eq!(
        fx.write(created.file, 0, &too_big, created.attrs.version),
        Err(FsError::InvalidArgument)
    );
}

#[test]
fn create_is_exclusive_and_validates_names() {
    let fx = fixture();
    fx.create(fx.root(), "f").unwrap();
    assert_eq!(fx.create(fx.root(), "f"), Err(FsError::AlreadyExists));
    assert_eq!(fx.create(fx.root(), ".."), Err(FsError::InvalidName));
    let file = fx.lookup(fx.root(), "f").unwrap().file;
    assert_eq!(fx.create(file, "x"), Err(FsError::NotADirectory));
}

#[test]
fn makes_and_removes_directories() {
    let fx = fixture();
    let dir = fx.mkdir(fx.root(), "dir").unwrap();
    assert_eq!(dir.attrs.kind, FileKind::Directory);
    fx.create(dir.file, "inside").unwrap();
    let rmdir = |name: &str| Request::Rmdir {
        parent: fx.root(),
        name: name.into(),
    };
    assert_eq!(fx.remove(rmdir("dir")), Err(FsError::NotEmpty));
    fx.remove(Request::Unlink {
        parent: dir.file,
        name: "inside".into(),
    })
    .unwrap();
    fx.remove(rmdir("dir")).unwrap();
    assert!(!fx.share_dir.path().join("dir").exists());
    assert_eq!(
        fx.ask(Request::GetAttr { file: dir.file }),
        Err(FsError::NotFound)
    );
}

#[test]
fn unlink_and_rmdir_check_the_kind() {
    let fx = fixture();
    fx.mkdir(fx.root(), "dir").unwrap();
    fx.create(fx.root(), "file").unwrap();
    let unlink = Request::Unlink {
        parent: fx.root(),
        name: "dir".into(),
    };
    let rmdir = Request::Rmdir {
        parent: fx.root(),
        name: "file".into(),
    };
    assert_eq!(fx.remove(unlink), Err(FsError::IsADirectory));
    assert_eq!(fx.remove(rmdir), Err(FsError::NotADirectory));
}

#[test]
fn rename_keeps_ids_and_replaces_the_target() {
    let fx = fixture();
    let dir = fx.mkdir(fx.root(), "src").unwrap();
    let inner = fx.create(dir.file, "lib.rs").unwrap();
    let dest = fx.mkdir(fx.root(), "dest").unwrap();
    fx.rename((fx.root(), "src"), (dest.file, "moved")).unwrap();
    assert_eq!(fx.lookup(dest.file, "moved").unwrap().file, dir.file);
    assert_eq!(fx.lookup(dir.file, "lib.rs").unwrap().file, inner.file);
    assert!(fx.share_dir.path().join("dest/moved/lib.rs").exists());

    let temp = fx.create(fx.root(), "config.tmp").unwrap();
    fx.write(temp.file, 0, b"new", temp.attrs.version).unwrap();
    let old = fx.create(fx.root(), "config").unwrap();
    fx.rename((fx.root(), "config.tmp"), (fx.root(), "config"))
        .unwrap();
    assert_eq!(fx.lookup(fx.root(), "config").unwrap().file, temp.file);
    assert_eq!(fx.read(temp.file, 0, 16).unwrap(), b"new");
    assert_eq!(
        fx.ask(Request::GetAttr { file: old.file }),
        Err(FsError::NotFound)
    );
}

#[test]
fn rename_of_a_missing_source_is_not_found() {
    let fx = fixture();
    assert_eq!(
        fx.rename((fx.root(), "missing"), (fx.root(), "other")),
        Err(FsError::NotFound)
    );
}

#[test]
fn truncation_checks_the_version_and_bumps_the_generation() {
    let fx = fixture();
    let created = fx.create(fx.root(), "f").unwrap();
    let written = fx
        .write(created.file, 0, b"0123456789", created.attrs.version)
        .unwrap();
    let truncate = AttrChanges {
        size: Some(4),
        ..AttrChanges::default()
    };
    assert_eq!(
        fx.set_attr(created.file, truncate, created.attrs.version),
        Err(FsError::Stale)
    );
    let attrs = fx.set_attr(created.file, truncate, written).unwrap();
    assert_eq!(attrs.size(), 4);
    assert!(attrs.version.generation > written.generation);
    assert_eq!(fx.read(created.file, 0, 64).unwrap(), b"0123");
}

#[test]
fn sets_modification_times_on_files_and_directories() {
    let fx = fixture();
    let file = fx.create(fx.root(), "f").unwrap();
    let dir = fx.mkdir(fx.root(), "d").unwrap();
    let past = AttrChanges {
        mtime: Some(TimeChange::At {
            mtime_ns: 1_000_000_000_000_000_000,
        }),
        ..AttrChanges::default()
    };
    for entry in [file, dir] {
        let attrs = fx.set_attr(entry.file, past, entry.attrs.version).unwrap();
        assert_eq!(attrs.version.mtime_ns, 1_000_000_000_000_000_000);
    }
    let now = AttrChanges {
        mtime: Some(TimeChange::Now),
        ..AttrChanges::default()
    };
    let attrs = fx.set_attr(dir.file, now, dir.attrs.version).unwrap();
    assert!(attrs.version.mtime_ns > 1_000_000_000_000_000_000);
}

#[test]
fn fsync_flushes_regular_files_only() {
    let fx = fixture();
    let created = fx.create(fx.root(), "f").unwrap();
    fx.remove(Request::Fsync { file: created.file }).unwrap();
    assert_eq!(
        fx.remove(Request::Fsync { file: fx.root() }),
        Err(FsError::IsADirectory)
    );
}

#[cfg(unix)]
#[test]
fn applies_requested_modes() {
    use std::os::unix::fs::PermissionsExt;
    let fx = fixture();
    let created = fx.create(fx.root(), "f").unwrap();
    assert_eq!(created.attrs.mode, UnixMode(0o640));
    let changes = AttrChanges {
        mode: Some(UnixMode(0o600)),
        ..AttrChanges::default()
    };
    let attrs = fx
        .set_attr(created.file, changes, created.attrs.version)
        .unwrap();
    assert_eq!(attrs.mode, UnixMode(0o600));
    let on_disk = fs::metadata(fx.share_dir.path().join("f")).unwrap();
    assert_eq!(on_disk.permissions().mode() & 0o7777, 0o600);
}

#[cfg(unix)]
#[test]
fn hidden_symlinks_cannot_be_replaced_by_rename() {
    let fx = fixture();
    std::os::unix::fs::symlink("/etc/passwd", fx.share_dir.path().join("link")).unwrap();
    fx.create(fx.root(), "f").unwrap();
    assert_eq!(
        fx.rename((fx.root(), "f"), (fx.root(), "link")),
        Err(FsError::PermissionDenied)
    );
}

#[cfg(windows)]
#[test]
fn names_differing_only_in_case_are_the_same_file() {
    let fx = fixture();
    let docs = fx.mkdir(fx.root(), "docs").unwrap();
    assert_eq!(fx.lookup(fx.root(), "DOCS").unwrap().file, docs.file);
    assert_eq!(fx.mkdir(fx.root(), "Docs"), Err(FsError::AlreadyExists));
    assert_eq!(fx.create(fx.root(), "DoCs"), Err(FsError::AlreadyExists));
    fx.rename((fx.root(), "docs"), (fx.root(), "Docs")).unwrap();
    assert_eq!(fx.lookup(fx.root(), "docs").unwrap().file, docs.file);
    let listed = fx.page(fx.root(), None);
    assert_eq!(listed.entries[0].name, "Docs");
}
