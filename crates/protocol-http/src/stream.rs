use bytes::Bytes;
use faylink_contracts::{ByteStream, Cancellation, PortFuture};
use faylink_domain::DownloadError;
use reqwest::Response;

pub(crate) struct HttpStream {
    response: Response,
    pending: Bytes,
    remaining: Option<u64>,
    failed: bool,
    eof: bool,
}

impl HttpStream {
    pub(crate) fn new(response: Response, expected: Option<u64>) -> Self {
        Self {
            response,
            pending: Bytes::new(),
            remaining: expected,
            failed: false,
            eof: false,
        }
    }

    async fn read_inner(
        &mut self,
        buffer: &mut [u8],
        cancel: &Cancellation,
    ) -> Result<usize, DownloadError> {
        cancel.check()?;
        if self.failed {
            return Err(DownloadError::InvalidResponse);
        }
        if self.eof || buffer.is_empty() {
            return Ok(0);
        }
        while self.pending.is_empty() {
            match self
                .response
                .chunk()
                .await
                .map_err(|_| DownloadError::TransientNetwork)?
            {
                None => {
                    if self.remaining.is_some_and(|n| n != 0) {
                        return Err(DownloadError::InvalidResponse);
                    }
                    self.eof = true;
                    return Ok(0);
                }
                Some(chunk) => {
                    cancel.check()?;
                    if self.remaining.is_some_and(|n| chunk.len() as u64 > n) {
                        return Err(DownloadError::InvalidResponse);
                    }
                    self.pending = chunk;
                }
            }
        }
        let n = buffer.len().min(self.pending.len());
        buffer[..n].copy_from_slice(&self.pending.split_to(n));
        if let Some(remaining) = &mut self.remaining {
            *remaining -= n as u64;
        }
        Ok(n)
    }
}

impl ByteStream for HttpStream {
    fn read<'a>(
        &'a mut self,
        buffer: &'a mut [u8],
        cancel: &'a Cancellation,
    ) -> PortFuture<'a, usize> {
        Box::pin(async move {
            let result = self.read_inner(buffer, cancel).await;
            if result.is_err() {
                self.failed = true;
            }
            result
        })
    }
}
