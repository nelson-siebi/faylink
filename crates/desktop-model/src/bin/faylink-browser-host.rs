//! One-shot Chromium native messaging host; no public listener, no cookies,
//! no download execution. The desktop must approve the proposed URL.
use serde::Deserialize;
use serde_json::json;
use std::{
    env, fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_MESSAGE: usize = 8192;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    url: String,
}

fn valid_url(url: &str) -> bool {
    if url.is_empty()
        || url.len() > 4096
        || url.bytes().any(|b| b <= 32 || b == 127)
        || url.contains(['?', '#', '\\'])
    {
        return false;
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    !authority.is_empty() && !authority.contains('@')
}

fn inbox() -> Option<PathBuf> {
    let home = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".faylink").join("browser-inbox"))
}

fn publish(root: &Path, url: &str) -> io::Result<()> {
    if !valid_url(url) || !root.is_dir() {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let temporary = root.join(format!(".proposal-{}-{stamp}", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    let result = (|| {
        file.write_all(url.as_bytes())?;
        file.sync_all()?;
        drop(file);
        // A second proposal must not overwrite an unreviewed first one.
        fs::hard_link(&temporary, root.join("pending"))
    })();
    let _ = fs::remove_file(temporary);
    result
}

fn receive(reader: &mut impl Read) -> io::Result<Proposal> {
    let mut size = [0; 4];
    reader.read_exact(&mut size)?;
    let size = u32::from_ne_bytes(size) as usize;
    if size == 0 || size > MAX_MESSAGE {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

fn main() -> io::Result<()> {
    let accepted = receive(&mut io::stdin().lock())
        .ok()
        .and_then(|proposal| inbox().map(|root| (root, proposal)))
        .is_some_and(|(root, proposal)| publish(&root, &proposal.url).is_ok());
    let reply = serde_json::to_vec(&json!({"ok": accepted})).map_err(io::Error::other)?;
    let mut output = io::stdout().lock();
    output.write_all(&(reply.len() as u32).to_ne_bytes())?;
    output.write_all(&reply)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_frames_are_bounded_and_strict() {
        let bytes = br#"{"url":"https://example.org/file"}"#;
        let frame = [(bytes.len() as u32).to_ne_bytes().as_slice(), bytes].concat();
        assert!(valid_url(&receive(&mut frame.as_slice()).unwrap().url));
        assert!(receive(&mut u32::MAX.to_ne_bytes().as_slice()).is_err());
        for bad in [
            "file:///etc/passwd",
            "https://user:pass@example.org/file",
            "https://example.org/file?token=x",
            "https://example.org/file#x",
            "https://example.org/\n",
        ] {
            assert!(!valid_url(bad));
        }
    }
}
