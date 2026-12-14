//! Where uploaded report and log files are kept (docs/design/reports.md §3).
//!
//! Files are stored by digest, so storing the same bytes twice is a no-op
//! and a retried upload is harmless. Project files are a few KB of text and
//! live in Postgres (`blobs`); reports are megabytes, so they live outside
//! the database, behind [`FileStore`].
//!
//! `FileStore` is an enum with one variant per backend. Today there is one,
//! a local directory; S3 becomes a second variant, and every `match` below
//! then asks the compiler to handle it. An enum suits a short, closed list
//! of backends, and it avoids async methods on a `dyn` trait, which Rust
//! can't yet put behind a pointer without help from a crate.

use std::path::{Path, PathBuf};

use anyhow::Context;
use protocol::digest::Digest;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub enum FileStore {
    /// A directory on the API's machine: development and single-machine
    /// installs.
    Local(LocalDir),
}

impl FileStore {
    /// A store in `root`, created if missing. Called once at startup, so
    /// plain blocking `std::fs` is fine here.
    pub fn local(root: impl Into<PathBuf>) -> anyhow::Result<FileStore> {
        let root = root.into();
        std::fs::create_dir_all(root.join("tmp"))
            .with_context(|| format!("creating the file store in {}", root.display()))?;
        Ok(FileStore::Local(LocalDir { root }))
    }

    /// Store `bytes` under `digest`. The caller has checked that the bytes
    /// hash to the digest.
    pub async fn put(&self, digest: &Digest, bytes: &[u8]) -> anyhow::Result<()> {
        match self {
            FileStore::Local(dir) => dir.put(digest, bytes).await,
        }
    }

    /// The bytes stored under `digest`, or `None` if there are none.
    pub async fn get(&self, digest: &Digest) -> anyhow::Result<Option<Vec<u8>>> {
        match self {
            FileStore::Local(dir) => dir.get(digest).await,
        }
    }
}

/// Laid out like the agent's blob cache: `sha256/<2 hex>/<rest>`, so no
/// directory ends up with millions of entries.
#[derive(Debug, Clone)]
pub struct LocalDir {
    root: PathBuf,
}

impl LocalDir {
    fn path(&self, digest: &Digest) -> PathBuf {
        let hex = digest.hex();
        self.root
            .join(digest.algorithm().name())
            .join(&hex[..2])
            .join(&hex[2..])
    }

    async fn put(&self, digest: &Digest, bytes: &[u8]) -> anyhow::Result<()> {
        let path = self.path(digest);
        if tokio::fs::try_exists(&path).await? {
            return Ok(());
        }
        // Write to a temporary file, then rename it into place: a rename
        // within one filesystem is atomic, so a half-written file is never
        // visible under its digest, even if the API dies mid-write. The
        // temporary file lives in the store's own `tmp/` so the rename never
        // crosses filesystems.
        let tmp = self.root.join("tmp").join(Uuid::new_v4().to_string());
        let written = async {
            tokio::fs::write(&tmp, bytes).await?;
            tokio::fs::create_dir_all(parent(&path)).await?;
            tokio::fs::rename(&tmp, &path).await
        }
        .await;
        if written.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        written.with_context(|| format!("storing {digest} in {}", self.root.display()))
    }

    async fn get(&self, digest: &Digest) -> anyhow::Result<Option<Vec<u8>>> {
        match tokio::fs::read(self.path(digest)).await {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("reading {digest}")),
        }
    }
}

fn parent(path: &Path) -> &Path {
    path.parent().expect("a stored file's path has a parent")
}

#[cfg(test)]
mod tests {
    use protocol::digest::{HashAlgorithm, digest_bytes};

    use super::*;

    #[tokio::test]
    async fn stores_and_reads_back_by_digest() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileStore::local(dir.path()).unwrap();
        let digest = digest_bytes(HashAlgorithm::Sha256, b"<html>report</html>");

        assert_eq!(store.get(&digest).await.unwrap(), None);
        store.put(&digest, b"<html>report</html>").await.unwrap();
        // Storing again is a no-op.
        store.put(&digest, b"<html>report</html>").await.unwrap();

        assert_eq!(
            store.get(&digest).await.unwrap().as_deref(),
            Some(&b"<html>report</html>"[..])
        );
        let hex = digest.hex();
        assert!(
            dir.path()
                .join("sha256")
                .join(&hex[..2])
                .join(&hex[2..])
                .exists()
        );
        // Nothing is left behind in tmp/.
        assert_eq!(
            std::fs::read_dir(dir.path().join("tmp")).unwrap().count(),
            0
        );
    }
}
