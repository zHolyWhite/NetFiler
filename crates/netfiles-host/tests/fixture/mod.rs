use std::collections::HashMap;
use std::path::Path;

use netfiles_host::{Host, PeerAccess, Share, ShareAccess};
use netfiles_identity::NodeKey;
use netfiles_proto::{
    DirPage, Entry, FileId, FsError, Hello, HelloReply, PROTOCOL_VERSION, Reply, Request,
    ShareName, Welcome,
};

pub struct Fixture {
    _state: tempfile::TempDir,
    pub share_dir: tempfile::TempDir,
    pub host: Host,
    pub reader: PeerAccess,
    pub writer: PeerAccess,
}

pub fn share_name() -> ShareName {
    ShareName::try_from("storage".to_string()).unwrap()
}

pub fn fixture() -> Fixture {
    let state = tempfile::tempdir().unwrap();
    let share_dir = tempfile::tempdir().unwrap();
    let reader = PeerAccess::new(HashMap::from([(share_name(), ShareAccess::ReadOnly)]));
    let writer = PeerAccess::new(HashMap::from([(share_name(), ShareAccess::ReadWrite)]));
    let share = Share::open(share_name(), share_dir.path().to_path_buf()).unwrap();
    let host = Host::new(
        vec![share],
        HashMap::from([
            (peer_id(state.path(), "reader"), reader.clone()),
            (peer_id(state.path(), "writer"), writer.clone()),
        ]),
        &state.path().join("files.redb"),
    )
    .unwrap();
    Fixture {
        _state: state,
        share_dir,
        host,
        reader,
        writer,
    }
}

fn peer_id(dir: &Path, name: &str) -> netfiles_identity::NodeId {
    NodeKey::load_or_create(&dir.join(format!("{name}.key")))
        .unwrap()
        .node_id()
}

#[allow(dead_code)]
impl Fixture {
    pub fn welcome(&self, access: &PeerAccess) -> Welcome {
        let hello = Hello {
            version: PROTOCOL_VERSION,
        };
        match self.host.greet(access, &hello) {
            HelloReply::Welcome(welcome) => welcome,
            other => panic!("{other:?}"),
        }
    }

    pub fn root(&self) -> FileId {
        self.welcome(&self.reader).shares[0].root
    }

    pub fn ask(&self, request: Request) -> Result<Reply, FsError> {
        self.host.respond(&self.reader, request)
    }

    pub fn ask_as_writer(&self, request: Request) -> Result<Reply, FsError> {
        self.host.respond(&self.writer, request)
    }

    pub fn lookup(&self, parent: FileId, name: &str) -> Result<Entry, FsError> {
        match self.ask(Request::Lookup {
            parent,
            name: name.into(),
        })? {
            Reply::Entry(entry) => Ok(entry),
            other => panic!("{other:?}"),
        }
    }

    pub fn page(&self, dir: FileId, cursor: Option<String>) -> DirPage {
        match self.ask(Request::ReadDir { dir, cursor }).unwrap() {
            Reply::DirPage(page) => page,
            other => panic!("{other:?}"),
        }
    }

    pub fn read(&self, file: FileId, offset: u64, len: u32) -> Result<Vec<u8>, FsError> {
        match self.ask(Request::Read { file, offset, len })? {
            Reply::Data(data) => Ok(data.bytes),
            other => panic!("{other:?}"),
        }
    }
}
