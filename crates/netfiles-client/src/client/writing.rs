use netfiles_proto::{
    AttrChanges, Attrs, FileVersion, FsError, InvalidationScope, MAX_WRITE_LEN, Reply, Request,
    UnixMode,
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
        let parent = self.file_of(parent)?;
        let request = Request::Create {
            parent,
            name: name.to_owned(),
            mode,
        };
        let entry = self.entry_reply(request).await?;
        self.forget(parent, InvalidationScope::Children);
        let inode = self.shared.inodes.inode_of(entry.file);
        *self.versions.hold(inode).await = KnownVersion::Known(entry.attrs.version);
        Ok((inode, entry.attrs))
    }

    pub async fn mkdir(
        &self,
        parent: Inode,
        name: &str,
        mode: UnixMode,
    ) -> Result<(Inode, Attrs), ClientError> {
        let parent = self.file_of(parent)?;
        let request = Request::Mkdir {
            parent,
            name: name.to_owned(),
            mode,
        };
        let entry = self.entry_reply(request).await?;
        self.forget(parent, InvalidationScope::Children);
        Ok((self.shared.inodes.inode_of(entry.file), entry.attrs))
    }

    pub async fn unlink(&self, parent: Inode, name: &str) -> Result<(), ClientError> {
        let parent = self.file_of(parent)?;
        let request = Request::Unlink {
            parent,
            name: name.to_owned(),
        };
        let removed = self.done_reply(request).await;
        self.forget(parent, InvalidationScope::Children);
        removed
    }

    pub async fn rmdir(&self, parent: Inode, name: &str) -> Result<(), ClientError> {
        let parent = self.file_of(parent)?;
        let request = Request::Rmdir {
            parent,
            name: name.to_owned(),
        };
        let removed = self.done_reply(request).await;
        self.forget(parent, InvalidationScope::Children);
        removed
    }

    pub async fn rename(
        &self,
        (from_parent, from_name): (Inode, &str),
        (to_parent, to_name): (Inode, &str),
    ) -> Result<(), ClientError> {
        let (from_parent, to_parent) = (self.file_of(from_parent)?, self.file_of(to_parent)?);
        let request = Request::Rename {
            from_parent,
            from_name: from_name.to_owned(),
            to_parent,
            to_name: to_name.to_owned(),
        };
        let renamed = self.done_reply(request).await;
        self.forget(from_parent, InvalidationScope::Children);
        self.forget(to_parent, InvalidationScope::Children);
        renamed
    }

    pub async fn open_for_writing(&self, inode: Inode) -> Result<Attrs, ClientError> {
        let file = self.file_of(inode)?;
        let mut held = self.versions.hold(inode).await;
        let attrs = self.fetch_attr(file).await?;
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
        let mut expected = self.expected_version(file, &held).await?;
        self.forget(file, InvalidationScope::Data);
        let mut position = offset;
        for chunk in bytes.chunks(MAX_WRITE_LEN as usize) {
            let request = Request::Write {
                file,
                offset: position,
                bytes: chunk.to_vec(),
                expected,
            };
            let written = self.call(request).await;
            self.forget(file, InvalidationScope::Data);
            expected = match written {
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
            _ => self.fetch_attr(file).await?.version,
        };
        let request = Request::SetAttr {
            file,
            changes,
            expected,
        };
        let answered = self.call(request).await;
        self.forget(
            file,
            match changes.size {
                Some(_) => InvalidationScope::Data,
                None => InvalidationScope::Attrs,
            },
        );
        let attrs = match answered {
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
        file: netfiles_proto::FileId,
        held: &HeldVersion,
    ) -> Result<FileVersion, ClientError> {
        match **held {
            KnownVersion::Known(version) => Ok(version),
            KnownVersion::Stale => Err(FsError::Stale.into()),
            KnownVersion::Unknown => Ok(self.fetch_attr(file).await?.version),
        }
    }
}

fn mark_if_stale(held: &mut HeldVersion, error: ClientError) -> ClientError {
    if matches!(error, ClientError::Fs(FsError::Stale)) {
        **held = KnownVersion::Stale;
    }
    error
}
