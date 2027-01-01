//! User-private Unix domain socket adapter. No TCP listener.
use crate::{
    control::LocalControl,
    framing::{serve_private_stream, FramePolicy},
};
use std::{
    fs,
    io,
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::net::UnixListener;

pub struct PrivateUnixControl {
    listener: UnixListener,
    path: PathBuf,
    owner: u32,
    device: u64,
    inode: u64,
}

impl PrivateUnixControl {
    /// Bind in an existing trusted user-owned 0700 directory. Never unlink
    /// a pre-existing endpoint, even if it looks stale.
    pub fn bind(root: &Path) -> io::Result<Self> {
        let directory = fs::symlink_metadata(root)?;
        if !directory.is_dir() || directory.mode() & 0o077 != 0 {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let path = root.canonicalize()?.join("control.sock");
        match fs::symlink_metadata(&path) {
            Ok(_) => return Err(io::Error::from(io::ErrorKind::AlreadyExists)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(&path)?;
        let metadata = fs::symlink_metadata(&path)?;
        let endpoint = Self {
            listener,
            path,
            owner: directory.uid(),
            device: metadata.dev(),
            inode: metadata.ino(),
        };
        if !metadata.file_type().is_socket() || metadata.uid() != endpoint.owner {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        fs::set_permissions(&endpoint.path, fs::Permissions::from_mode(0o600))?;
        Ok(endpoint)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Accept one local peer, verify its OS user identity, and serve frames.
    /// The caller controls the number of simultaneous sessions and shutdown.
    pub async fn serve_one(&self, control: &LocalControl, policy: FramePolicy) -> io::Result<()> {
        let (mut stream, _) = self.listener.accept().await?;
        if stream.peer_cred()?.uid() != self.owner {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        serve_private_stream(control, &mut stream, policy).await
    }
}

impl Drop for PrivateUnixControl {
    fn drop(&mut self) {
        // Only remove the exact endpoint created by this object.
        if fs::symlink_metadata(&self.path).is_ok_and(|metadata| {
            metadata.file_type().is_socket()
                && metadata.dev() == self.device
                && metadata.ino() == self.inode
        }) {
            let _ = fs::remove_file(&self.path);
        }
    }
}
