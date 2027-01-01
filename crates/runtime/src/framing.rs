//! Length-prefixed private stream protocol. The caller owns peer authorization.
use crate::control::{LocalControl, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES};
use std::{io, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

#[derive(Debug, Clone, Copy)]
pub struct FramePolicy {
    idle: Duration,
    operation: Duration,
}

impl FramePolicy {
    pub fn new(idle: Duration, operation: Duration) -> Option<Self> {
        if idle.is_zero()
            || operation.is_zero()
            || idle > Duration::from_secs(300)
            || operation > Duration::from_secs(300)
        {
            return None;
        }
        Some(Self { idle, operation })
    }
}

impl Default for FramePolicy {
    fn default() -> Self {
        Self::new(Duration::from_secs(60), Duration::from_secs(30)).unwrap()
    }
}

async fn read_frame(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0; 4];
    // EOF between frames is clean; a partial header/body is not.
    if stream.read(&mut header[..1]).await? == 0 {
        return Ok(None);
    }
    stream.read_exact(&mut header[1..]).await?;
    let size = u32::from_be_bytes(header) as usize;
    if size == 0 || size > MAX_REQUEST_BYTES {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    let mut frame = vec![0; size];
    stream.read_exact(&mut frame).await?;
    Ok(Some(frame))
}

async fn write_frame(stream: &mut (impl AsyncWrite + Unpin), response: &[u8]) -> io::Result<()> {
    if response.is_empty() || response.len() > MAX_RESPONSE_BYTES {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    stream
        .write_all(&(response.len() as u32).to_be_bytes())
        .await?;
    stream.write_all(response).await?;
    stream.flush().await
}

fn timed_out(_: tokio::time::error::Elapsed) -> io::Error {
    io::Error::from(io::ErrorKind::TimedOut)
}

/// Serve one authorized duplex stream until clean EOF or a protocol/I/O error.
/// A timed-out operation may already have reached the service: clients must
/// reconcile its status, not assume a failed response rolls back a mutation.
/// Never call this on a public TCP listener.
pub async fn serve_private_stream(
    control: &LocalControl,
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    policy: FramePolicy,
) -> io::Result<()> {
    loop {
        let frame = tokio::time::timeout(policy.idle, read_frame(stream))
            .await
            .map_err(timed_out)??;
        let Some(frame) = frame else {
            return Ok(());
        };
        let response = tokio::time::timeout(policy.operation, control.handle_frame(&frame))
            .await
            .map_err(timed_out)?;
        tokio::time::timeout(policy.operation, write_frame(stream, &response))
            .await
            .map_err(timed_out)??;
    }
}
