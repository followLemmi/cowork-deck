//! Frames: cutting a stream of bytes into bodies, and stepping over a bad one.

use std::io;
use tokio::io::{AsyncRead, AsyncReadExt};

/// The longest body, control or output.
///
/// The largest real answer is a pull request's diff. Eight megabytes is far past
/// one anybody reads, and small enough to hold a few of in memory.
pub const MAX: usize = 8 * 1024 * 1024;

const CONTROL: u8 = 1;
const OUTPUT: u8 = 2;
const OUTPUT_END: u8 = 3;

#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    /// JSON, not yet parsed.
    Control(Vec<u8>),
    Output { session: String, offset: u64, bytes: Vec<u8> },
    OutputEnd { session: String, offset: u64 },
}

/// What reading one frame came to.
#[derive(Debug, PartialEq)]
pub enum Read {
    Frame(Frame),
    /// A frame that was stepped over, and why. The stream is at the next one.
    Refused(String),
    /// The far end closed the stream between two frames.
    End,
}

impl Frame {
    /// The frame as it goes on the wire.
    ///
    /// Nothing here checks the length. Whoever sends control compares the result
    /// with [`MAX`], because only there is somebody to tell; output is read in chunks.
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Frame::Control(json) => framed(CONTROL, &[json]),
            Frame::Output { session, offset, bytes } => {
                framed(OUTPUT, &[&[session.len() as u8], session.as_bytes(), &offset.to_be_bytes(), bytes])
            }
            Frame::OutputEnd { session, offset } => {
                framed(OUTPUT_END, &[&[session.len() as u8], session.as_bytes(), &offset.to_be_bytes()])
            }
        }
    }

    fn decode(kind: u8, body: Vec<u8>) -> Result<Frame, String> {
        match kind {
            CONTROL => Ok(Frame::Control(body)),
            OUTPUT => {
                let (session, offset, rest) = session_and_offset(&body)?;
                Ok(Frame::Output { session, offset, bytes: rest.to_vec() })
            }
            OUTPUT_END => {
                let (session, offset, _) = session_and_offset(&body)?;
                Ok(Frame::OutputEnd { session, offset })
            }
            other => Err(format!("a frame of unknown kind {other}")),
        }
    }
}

fn framed(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let len = 1 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = Vec::with_capacity(4 + len);
    out.extend_from_slice(&(len as u32).to_be_bytes());
    out.push(kind);
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}

/// A one-byte length, that much session id, then eight bytes of offset.
fn session_and_offset(body: &[u8]) -> Result<(String, u64, &[u8]), String> {
    let short = || "an output frame that ends inside its own header".to_string();
    let (len, rest) = body.split_first().ok_or_else(short)?;
    let (session, rest) = rest.split_at_checked(*len as usize).ok_or_else(short)?;
    let (offset, rest) = rest.split_first_chunk::<8>().ok_or_else(short)?;
    let session = std::str::from_utf8(session).map_err(|_| "a session id that is not text".to_string())?;
    Ok((session.to_string(), u64::from_be_bytes(*offset), rest))
}

/// Read the next frame.
///
/// An `Err` means the stream itself is gone, or ended half-way through a frame.
/// Not cancel-safe: dropped mid-read, it takes part of a frame with it.
pub async fn read<R: AsyncRead + Unpin>(from: &mut R) -> io::Result<Read> {
    let mut len = [0u8; 4];
    // The first byte on its own, because ending before it is how a connection
    // closes, and ending after it is how one breaks.
    if from.read(&mut len[..1]).await? == 0 {
        return Ok(Read::End);
    }
    from.read_exact(&mut len[1..]).await?;
    let len = u32::from_be_bytes(len) as usize;
    if len == 0 {
        return Ok(Read::Refused("an empty frame".into()));
    }
    let kind = from.read_u8().await?;
    let len = len - 1;
    if len > MAX {
        let skipped = tokio::io::copy(&mut from.take(len as u64), &mut tokio::io::sink()).await?;
        if skipped < len as u64 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        return Ok(Read::Refused(format!("a frame of {len} bytes, and the most is {MAX}")));
    }
    // Grown as it arrives, not allocated up front: the length is only a claim.
    let mut body = Vec::new();
    from.take(len as u64).read_to_end(&mut body).await?;
    if body.len() < len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(match Frame::decode(kind, body) {
        Ok(f) => Read::Frame(f),
        Err(why) => Read::Refused(why),
    })
}
