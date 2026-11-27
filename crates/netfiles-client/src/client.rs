mod writing;

use std::net::SocketAddr;

use netfiles_identity::NodeId;
use netfiles_net::{Connection, Endpoint, RecvStream, SendStream, TlsCredentials, connect};
use netfiles_proto::{
    Attrs, Entry, FileId, FsStats, Hello, HelloReply, MAX_READ_LEN, NameCase, PROTOCOL_VERSION,
    Reply, Request, Response, ShareAccess, ShareName, ShareRoot, Welcome, read_frame, write_frame,
};

use crate::ClientError;
use crate::inodes::{Inode, InodeTable};
use crate::versions::WriteVersions;

pub struct Client {
    connection: Connection,
    _control: (SendStream, RecvStream),
    name_case: NameCase,
    access: ShareAccess,
    inodes: InodeTable,
    versions: WriteVersions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedEntry {
    pub name: String,
    pub inode: Inode,
    pub attrs: Attrs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirListing {
    pub entries: Vec<ListedEntry>,
    pub next_cursor: Option<String>,
}

impl Client {
    pub async fn connect(
        endpoint: &Endpoint,
        credentials: &TlsCredentials,
        host: NodeId,
        address: SocketAddr,
        share: &ShareName,
    ) -> Result<Self, ClientError> {
        let connection = connect(endpoint, credentials, host, address).await?;
        let (mut send, mut recv) = connection.open_bi().await?;
        write_frame(
            &mut send,
            &Hello {
                version: PROTOCOL_VERSION,
            },
        )
        .await?;
        let welcome = match read_frame::<HelloReply>(&mut recv).await? {
            HelloReply::Welcome(welcome) => welcome,
            HelloReply::Unsupported { version } => {
                return Err(ClientError::VersionMismatch {
                    ours: PROTOCOL_VERSION,
                    host: version,
                });
            }
        };
        let offered = offered_share(&welcome, share)?;
        Ok(Self {
            connection,
            _control: (send, recv),
            name_case: welcome.name_case,
            access: offered.access,
            inodes: InodeTable::with_root(offered.root),
            versions: WriteVersions::default(),
        })
    }

    pub fn name_case(&self) -> NameCase {
        self.name_case
    }

    pub fn access(&self) -> ShareAccess {
        self.access
    }

    pub async fn lookup(&self, parent: Inode, name: &str) -> Result<(Inode, Attrs), ClientError> {
        let request = Request::Lookup {
            parent: self.file_of(parent)?,
            name: name.to_owned(),
        };
        let entry = self.entry_reply(request).await?;
        Ok((self.inodes.inode_of(entry.file), entry.attrs))
    }

    pub async fn get_attr(&self, inode: Inode) -> Result<Attrs, ClientError> {
        let request = Request::GetAttr {
            file: self.file_of(inode)?,
        };
        match self.call(request).await? {
            Reply::Attrs(attrs) => Ok(attrs),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub async fn read_dir(
        &self,
        dir: Inode,
        cursor: Option<String>,
    ) -> Result<DirListing, ClientError> {
        let request = Request::ReadDir {
            dir: self.file_of(dir)?,
            cursor,
        };
        let Reply::DirPage(page) = self.call(request).await? else {
            return Err(ClientError::UnexpectedReply);
        };
        let entries = page
            .entries
            .into_iter()
            .map(|listed| ListedEntry {
                name: listed.name,
                inode: self.inodes.inode_of(listed.entry.file),
                attrs: listed.entry.attrs,
            })
            .collect();
        Ok(DirListing {
            entries,
            next_cursor: page.next_cursor,
        })
    }

    pub async fn read(&self, inode: Inode, offset: u64, len: u32) -> Result<Vec<u8>, ClientError> {
        let file = self.file_of(inode)?;
        let mut bytes = Vec::with_capacity(len as usize);
        while bytes.len() < len as usize {
            let done = bytes.len() as u64;
            let chunk = (len - done as u32).min(MAX_READ_LEN);
            let request = Request::Read {
                file,
                offset: offset + done,
                len: chunk,
            };
            let Reply::Data(data) = self.call(request).await? else {
                return Err(ClientError::UnexpectedReply);
            };
            let reached_end = data.bytes.len() < chunk as usize;
            bytes.extend_from_slice(&data.bytes);
            if reached_end {
                break;
            }
        }
        Ok(bytes)
    }

    pub async fn stat_fs(&self) -> Result<FsStats, ClientError> {
        let request = Request::StatFs {
            file: self.file_of(Inode::ROOT)?,
        };
        match self.call(request).await? {
            Reply::FsStats(stats) => Ok(stats),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    pub fn close(&self) {
        self.connection.close(0u32.into(), b"unmounted");
    }

    fn file_of(&self, inode: Inode) -> Result<FileId, ClientError> {
        self.inodes
            .file_of(inode)
            .ok_or(ClientError::UnknownInode(inode.0))
    }

    async fn entry_reply(&self, request: Request) -> Result<Entry, ClientError> {
        match self.call(request).await? {
            Reply::Entry(entry) => Ok(entry),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    async fn done_reply(&self, request: Request) -> Result<(), ClientError> {
        match self.call(request).await? {
            Reply::Done => Ok(()),
            _ => Err(ClientError::UnexpectedReply),
        }
    }

    async fn call(&self, request: Request) -> Result<Reply, ClientError> {
        let (mut send, mut recv) = self.connection.open_bi().await?;
        write_frame(&mut send, &request).await?;
        let _ = send.finish();
        let response: Response = read_frame(&mut recv).await?;
        Ok(response?)
    }
}

fn offered_share<'a>(
    welcome: &'a Welcome,
    share: &ShareName,
) -> Result<&'a ShareRoot, ClientError> {
    welcome
        .shares
        .iter()
        .find(|offered| &offered.name == share)
        .ok_or_else(|| ClientError::ShareNotOffered(share.clone()))
}
