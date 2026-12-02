use netfiles_proto::{FileId, FileVersion, InvalidationScope, MAX_READ_LEN, Reply, Request};

use super::{Client, Shared};
use crate::blocks::{BLOCK_SIZE, BlockIndex, BlockKey, BlockStore};
use crate::{ClientError, Inode};

const READ_AHEAD_BLOCKS: u64 = 2;
const VERSION_RETRIES: usize = 3;

enum BlockRead {
    Complete(Vec<u8>),
    Changed(FileVersion),
}

impl Client {
    pub async fn read(&self, inode: Inode, offset: u64, len: u32) -> Result<Vec<u8>, ClientError> {
        let file = self.file_of(inode)?;
        let Some(blocks) = &self.shared.blocks else {
            return self.read_uncached(file, offset, len).await;
        };
        let mut version = self.get_attr(inode).await?.version;
        for _ in 0..VERSION_RETRIES {
            match self
                .shared
                .read_blocks(blocks, file, version, (offset, len))
                .await?
            {
                BlockRead::Complete(bytes) => {
                    self.read_ahead(inode, file, version, (offset, bytes.len() as u64));
                    return Ok(bytes);
                }
                BlockRead::Changed(newer) => version = newer,
            }
        }
        self.read_uncached(file, offset, len).await
    }

    async fn read_uncached(
        &self,
        file: FileId,
        offset: u64,
        len: u32,
    ) -> Result<Vec<u8>, ClientError> {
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

    fn read_ahead(
        &self,
        inode: Inode,
        file: FileId,
        version: FileVersion,
        (offset, read): (u64, u64),
    ) {
        if read == 0 || !self.shared.link.is_connected() {
            return;
        }
        let end = offset + read;
        let expected = self
            .sequential
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(inode, end);
        if offset != 0 && expected != Some(offset) {
            return;
        }
        let last = (end - 1) / BLOCK_SIZE;
        for index in last + 1..=last + READ_AHEAD_BLOCKS {
            if index * BLOCK_SIZE >= version.size {
                break;
            }
            let shared = self.shared.clone();
            tokio::spawn(async move {
                if let Some(blocks) = &shared.blocks {
                    let _ = shared.block(blocks, file, BlockIndex(index), version).await;
                }
            });
        }
    }
}

impl Shared {
    async fn read_blocks(
        &self,
        blocks: &BlockStore,
        file: FileId,
        version: FileVersion,
        (offset, len): (u64, u32),
    ) -> Result<BlockRead, ClientError> {
        let end = offset.saturating_add(u64::from(len)).min(version.size);
        if offset >= end {
            return Ok(BlockRead::Complete(Vec::new()));
        }
        let mut bytes = Vec::with_capacity((end - offset) as usize);
        for index in offset / BLOCK_SIZE..=(end - 1) / BLOCK_SIZE {
            let (block, found) = self.block(blocks, file, BlockIndex(index), version).await?;
            if found != version {
                self.metadata.invalidate(file, InvalidationScope::Data);
                return Ok(BlockRead::Changed(found));
            }
            let start = index * BLOCK_SIZE;
            let from = (offset.max(start) - start) as usize;
            let to = ((end.min(start + BLOCK_SIZE) - start) as usize).min(block.len());
            if from >= to {
                break;
            }
            bytes.extend_from_slice(&block[from..to]);
        }
        Ok(BlockRead::Complete(bytes))
    }

    async fn block(
        &self,
        blocks: &BlockStore,
        file: FileId,
        index: BlockIndex,
        version: FileVersion,
    ) -> Result<(Vec<u8>, FileVersion), ClientError> {
        let key = BlockKey { file, index };
        if let Some(bytes) = blocks.get(key, version).await {
            return Ok((bytes, version));
        }
        let _fetching = self.fetching.hold(key).await;
        if let Some(bytes) = blocks.get(key, version).await {
            return Ok((bytes, version));
        }
        let request = Request::Read {
            file,
            offset: index.0 * BLOCK_SIZE,
            len: BLOCK_SIZE as u32,
        };
        let Reply::Data(data) = self.link.call(request).await? else {
            return Err(ClientError::UnexpectedReply);
        };
        blocks.put(key, data.version, &data.bytes).await;
        Ok((data.bytes, data.version))
    }
}
