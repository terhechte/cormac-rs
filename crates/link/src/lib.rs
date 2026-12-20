//! Framing shared by the native iroh endpoint and the browser transport.
//! Each bidirectional stream carries one workspace or browser session.
use futures_util::StreamExt;
use iroh::endpoint::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use std::io::{Error, ErrorKind, Result};
use tokio_util::codec::{FramedRead, LengthDelimitedCodec};

#[cfg(target_arch = "wasm32")]
mod browser;

pub const ALPN: &[u8] = b"cormac/workspace/1";
pub const MAX_REQUEST: usize = 1024 * 1024;
pub const MAX_REPLY: usize = 128 * 1024 * 1024;
pub const TEXT: u8 = 0;
pub const BINARY: u8 = 1;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub pane: Option<u64>,
    pub invite: Option<String>,
    pub name: String,
}

pub struct Reader(FramedRead<RecvStream, LengthDelimitedCodec>);
impl Reader {
    pub fn new(stream: RecvStream, limit: usize) -> Self {
        Self(
            LengthDelimitedCodec::builder()
                .max_frame_length(limit + 1)
                .new_read(stream),
        )
    }
    pub fn set_limit(&mut self, limit: usize) {
        self.0.decoder_mut().set_max_frame_length(limit + 1);
    }
    // A select! cancellation leaves the partial packet in FramedRead.
    pub async fn read(&mut self) -> Result<(u8, Vec<u8>)> {
        let data = self.0.next().await.ok_or(ErrorKind::UnexpectedEof)??;
        match data.split_first() {
            Some((&kind @ (TEXT | BINARY), body)) => Ok((kind, body.to_vec())),
            _ => Err(ErrorKind::InvalidData.into()),
        }
    }
}

pub async fn send(stream: &mut SendStream, kind: u8, data: &[u8]) -> Result<()> {
    if data.len() > MAX_REPLY {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut header = [kind; 5];
    header[..4].copy_from_slice(&((data.len() + 1) as u32).to_be_bytes());
    stream.write_all(&header).await.map_err(Error::other)?;
    stream.write_all(data).await.map_err(Error::other)
}
