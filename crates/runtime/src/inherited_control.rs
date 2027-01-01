//! Private inherited-pipe transport for a parent-owned child process.
//! Uses blocking Read/Write only outside async worker threads.
use crate::{
    control::{JobResolver, LocalControl, MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES},
    ServiceHandle,
};
use std::{
    io::{self, Read, Write},
    sync::Arc,
};
use tokio::runtime::Handle;

pub(crate) fn read_bounded(
    input: &mut impl Read,
    maximum: usize,
) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0; 4];
    loop {
        match input.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    input.read_exact(&mut header[1..])?;
    let size = u32::from_be_bytes(header) as usize;
    if size == 0 || size > maximum {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data)?;
    Ok(Some(data))
}

pub(crate) fn write_bounded(
    output: &mut impl Write,
    data: &[u8],
    maximum: usize,
) -> io::Result<()> {
    if data.is_empty() || data.len() > maximum {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    output.write_all(&(data.len() as u32).to_be_bytes())?;
    output.write_all(data)?;
    output.flush()
}

/// Parent transmits a fresh nonzero 32-byte capability via the inherited input
/// pipe, not argv, environment or a file. Then ordinary framed JSON follows.
/// EOF between frames ends the session. Caller owns the private pipe lifetime.
/// No idle timeout for blocking OS stdio; parent can terminate the child.
pub fn serve_inherited(
    runtime: &Handle,
    service: ServiceHandle,
    resolver: Option<Arc<dyn JobResolver>>,
    input: &mut impl Read,
    output: &mut impl Write,
) -> io::Result<()> {
    let mut token = [0; 32];
    input.read_exact(&mut token)?;
    let control = LocalControl::new(service, resolver, token, 1)
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
    while let Some(frame) = read_bounded(input, MAX_REQUEST_BYTES)? {
        let response = runtime.block_on(control.handle_frame(&frame));
        write_bounded(output, &response, MAX_RESPONSE_BYTES)?;
    }
    Ok(())
}
