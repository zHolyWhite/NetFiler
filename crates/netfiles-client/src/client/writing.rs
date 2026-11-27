use netfiles_proto::{
    AttrChanges, Attrs, FileVersion, FsError, MAX_WRITE_LEN, Reply, Request, UnixMode,
};

use super::Client;
use crate::versions::{HeldVersion, KnownVersion};
use crate::{ClientError, Inode};

impl Client {
    pub async fn create(
        &self,
        parent: Inode,
        name: &str,
        mode: UnixMode,
    ) -> Result<(Inode, Attrs), ClientError> {
        let request = Request::Create {
            parent: self.file_of(parent)?,
            name: name.to_owned(),
            mode,
        };
        let entry = self.entry_reply(request).await?;
        let inode = self.inodes.inode_of(entry.file);
        *self.versions.hold(inode).await = KnownVersion::Known(entry.attrs.version);
        Ok((inode, entry.attrs))
    }

    pub async fn mkdir(
        &self,
        parent: Inode,
        name: &str,
        mode: UnixMode,
    ) -> Result<(Inode, Attrs), ClientError> {
        let request = Request::Mkdir {
            parent: self.file_of(parent)?,
            name: name.to_owned(),
            mode,
        };
        let entry = self.entry_reply(request).await?;
        Ok((self.inodes.inode_of(entry.file), entry.attrs))
    }

    pub async fn unlink(&self, parent: Inode, name: &str) -> Result<(), ClientError> {
        let request = Request::Unlink {
            parent: self.file_of(parent)?,
            name: name.to_owned(),
        };
        self.done_reply(request).await
    }

    pub async fn rmdir(&self, parent: Inode, name: &str) -> Result<(), ClientError> {
        let request = Request::Rmdir {
            parent: self.file_of(parent)?,
            name: name.to_owned(),
        };
        self.done_reply(request).await
    }

    pub async fn rename(
        &self,
        (from_parent, from_name): (Inode, &str),
        (to_parent, to_name): (Inode, &str),
    ) -> Result<(), ClientError> {
        let request = Request::Rename {
            from_parent: self.file_of(from_parent)?,
            from_name: from_name.to_owned(),
            to_parent: self.file_of(to_parent)?,
            to_name: to_name.to_owned(),
        };
        self.done_reply(request).await
    }

    pub async fn open_for_writing(&self, inode: Inode) -> Result<Attrs, ClientError> {
        let mut held = self.versions.hold(inode).await;
        let attrs = self.get_attr(inode).await?;
        *held = KnownVersion::Known(attrs.version);
        Ok(attrs)
    }

    pub async fn write(
        &self,
        inode: Inode,
        offset: u64,
        bytes: &[u8],
    ) -> Result<FileVersion, ClientError> {
        let file = self.file_of(inode)?;
        let mut held = self.versions.hold(inode).await;
        let mut expected = self.expected_version(inode, &held).await?;
        let mut position = offset;
        for chunk in bytes.chunks(MAX_WRITE_LEN as usize) {
            let request = Request::Write {
                file,
                offset: position,
                bytes: chunk.to_vec(),
                expected,
            };
            expected = match self.call(request).await {
                Ok(Reply::Written(version)) => version,
                Ok(_) => return Err(ClientError::UnexpectedReply),
                Err(error) => return Err(mark_if_stale(&mut held, error)),
            };
            *held = KnownVersion::Known(expected);
            position += chunk.len() as u64;
        }
        Ok(expected)
    }

    pub async fn set_attr(&self, inode: Inode, changes: AttrChanges) -> Result<Attrs, ClientError> {
        let file = self.file_of(inode)?;
        let mut held = self.versions.hold(inode).await;
        let expected = match (*held, changes.size) {
            (KnownVersion::Known(version), _) => version,
            (KnownVersion::Stale, Some(_)) => return Err(FsError::Stale.into()),
            _ => self.get_attr(inode).await?.version,
        };
        let request = Request::SetAttr {
            file,
            changes,
            expected,
        };
        let attrs = match self.call(request).await {
            Ok(Reply::Attrs(attrs)) => attrs,
            Ok(_) => return Err(ClientError::UnexpectedReply),
            Err(error) => return Err(mark_if_stale(&mut held, error)),
        };
        if *held != KnownVersion::Stale {
            *held = KnownVersion::Known(attrs.version);
        }
        Ok(attrs)
    }

    pub async fn fsync(&self, inode: Inode) -> Result<(), ClientError> {
        let request = Request::Fsync {
            file: self.file_of(inode)?,
        };
        self.done_reply(request).await
    }

    async fn expected_version(
        &self,
        inode: Inode,
        held: &HeldVersion,
    ) -> Result<FileVersion, ClientError> {
        match **held {
            KnownVersion::Known(version) => Ok(version),
            KnownVersion::Stale => Err(FsError::Stale.into()),
            KnownVersion::Unknown => Ok(self.get_attr(inode).await?.version),
        }
    }
}

fn mark_if_stale(held: &mut HeldVersion, error: ClientError) -> ClientError {
    if matches!(error, ClientError::Fs(FsError::Stale)) {
        **held = KnownVersion::Stale;
    }
    error
}
