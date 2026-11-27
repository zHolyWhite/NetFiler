use std::io;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::MAX_FRAME_LEN;

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("frame transport failed")]
    Io(#[from] io::Error),
    #[error("frame of {len} bytes exceeds the limit of {MAX_FRAME_LEN} bytes")]
    TooLarge { len: usize },
    #[error("cannot encode frame")]
    Encode(#[source] postcard::Error),
    #[error("cannot decode frame")]
    Decode(#[source] postcard::Error),
}

pub async fn write_frame<T: Serialize>(
    writer: &mut (impl AsyncWrite + Unpin),
    message: &T,
) -> Result<(), FrameError> {
    let body = postcard::to_stdvec(message).map_err(FrameError::Encode)?;
    let len = u32::try_from(body.len())
        .ok()
        .filter(|len| *len <= MAX_FRAME_LEN)
        .ok_or(FrameError::TooLarge { len: body.len() })?;
    writer.write_all(&len.to_le_bytes()).await?;
    writer.write_all(&body).await?;
    Ok(())
}

pub async fn read_frame<T: DeserializeOwned>(
    reader: &mut (impl AsyncRead + Unpin),
) -> Result<T, FrameError> {
    let mut header = [0; 4];
    reader.read_exact(&mut header).await?;
    let len = u32::from_le_bytes(header);
    if len > MAX_FRAME_LEN {
        return Err(FrameError::TooLarge { len: len as usize });
    }
    let mut body = vec![0; len as usize];
    reader.read_exact(&mut body).await?;
    postcard::from_bytes(&body).map_err(FrameError::Decode)
}

#[cfg(test)]
mod tests {
    use super::{FrameError, read_frame, write_frame};
    use crate::{
        Attrs, Data, Entry, FileId, FileKind, FileVersion, FsError, MAX_FRAME_LEN, MAX_READ_LEN,
        MAX_WRITE_LEN, Reply, Request, Response, UnixMode,
    };

    fn sample_attrs() -> Attrs {
        Attrs {
            kind: FileKind::File,
            mode: UnixMode(0o644),
            version: FileVersion {
                mtime_ns: -5,
                size: 42,
                generation: 3,
            },
        }
    }

    #[tokio::test]
    async fn round_trips_requests_and_responses() {
        let (mut client, mut host) = tokio::io::duplex(64 * 1024);
        let request = Request::Lookup {
            parent: FileId(7),
            name: "notas.txt".into(),
        };
        let responses: [Response; 2] = [
            Ok(Reply::Entry(Entry {
                file: FileId(8),
                attrs: sample_attrs(),
            })),
            Err(FsError::NotFound),
        ];
        write_frame(&mut client, &request).await.unwrap();
        assert_eq!(read_frame::<Request>(&mut host).await.unwrap(), request);
        for response in responses {
            write_frame(&mut host, &response).await.unwrap();
            assert_eq!(read_frame::<Response>(&mut client).await.unwrap(), response);
        }
    }

    #[tokio::test]
    async fn largest_read_fits_in_a_frame() {
        let (mut writer, mut reader) = tokio::io::duplex(8 * 1024 * 1024);
        let response: Response = Ok(Reply::Data(Data {
            bytes: vec![0xAB; MAX_READ_LEN as usize],
            version: sample_attrs().version,
        }));
        write_frame(&mut writer, &response).await.unwrap();
        assert_eq!(read_frame::<Response>(&mut reader).await.unwrap(), response);
    }

    #[tokio::test]
    async fn largest_write_fits_in_a_frame() {
        let (mut writer, mut reader) = tokio::io::duplex(8 * 1024 * 1024);
        let request = Request::Write {
            file: FileId(1),
            offset: u64::MAX,
            bytes: vec![0xCD; MAX_WRITE_LEN as usize],
            expected: sample_attrs().version,
        };
        write_frame(&mut writer, &request).await.unwrap();
        assert_eq!(read_frame::<Request>(&mut reader).await.unwrap(), request);
    }

    #[tokio::test]
    async fn rejects_oversized_header_without_allocating() {
        let (mut writer, mut reader) = tokio::io::duplex(64);
        let header = (MAX_FRAME_LEN + 1).to_le_bytes();
        tokio::io::AsyncWriteExt::write_all(&mut writer, &header)
            .await
            .unwrap();
        let result = read_frame::<Request>(&mut reader).await;
        assert!(matches!(result, Err(FrameError::TooLarge { .. })));
    }

    #[tokio::test]
    async fn refuses_to_write_oversized_frames() {
        let (mut writer, _reader) = tokio::io::duplex(64);
        let response: Response = Ok(Reply::Data(Data {
            bytes: vec![0; MAX_FRAME_LEN as usize],
            version: sample_attrs().version,
        }));
        let result = write_frame(&mut writer, &response).await;
        assert!(matches!(result, Err(FrameError::TooLarge { .. })));
    }

    #[tokio::test]
    async fn rejects_garbage_body() {
        let (mut writer, mut reader) = tokio::io::duplex(64);
        tokio::io::AsyncWriteExt::write_all(&mut writer, &[3, 0, 0, 0, 0xFF, 0xFF, 0xFF])
            .await
            .unwrap();
        let result = read_frame::<Request>(&mut reader).await;
        assert!(matches!(result, Err(FrameError::Decode(_))));
    }
}
