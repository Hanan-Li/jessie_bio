//! The agent's reference store (docs/design/quantification.md §2).
//!
//! A Reference step's files (a genome's transcriptome, its annotation)
//! arrive in a lease as `https://` URLs with a digest and a size. The agent
//! downloads each one once, checks it, and keeps it, so every later job
//! that uses the same genome reads it from disk:
//!
//! ```text
//! ~/.cache/jessie-agent/references/
//!   sha256/ab/cdef…/Homo_sapiens.GRCh38.cdna.all.fa.gz
//!   tmp/            downloads in progress
//! ```
//!
//! The same "fetch by digest, verify, then rename into place" pattern as
//! the blob cache (`blobs.rs`), with two differences: files are large
//! (a human transcriptome is about 70 MB, a GTF about 60 MB), so they are
//! streamed to disk while being hashed instead of held in memory; and the
//! file keeps its name, because tools look at extensions (`.fa.gz`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use anyhow::Context;
use protocol::digest::Hasher;
use protocol::lease::InputFile;
use tokio::fs;
use tokio::io::AsyncWriteExt;

/// Why a download failed. The difference matters to `agent serve`: a file
/// whose content doesn't match its digest will fail the same way next
/// time (the URL now serves something else), while a network error might
/// not.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("{0}")]
    WrongContent(String),
    #[error(transparent)]
    Io(#[from] anyhow::Error),
}

pub struct ReferenceStore {
    root: PathBuf,
    http: reqwest::Client,
    /// Plain `http://` URLs, for tests against a local server only.
    allow_http: bool,
}

/// Makes temporary file names unique within this process.
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

impl ReferenceStore {
    pub fn new(root: PathBuf) -> anyhow::Result<ReferenceStore> {
        // No overall timeout, unlike the control-plane client: a large
        // file on a slow link takes as long as it takes. A stalled
        // connection is caught by the read timeout instead.
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(30))
            .read_timeout(Duration::from_secs(120))
            .build()
            .context("building the download client")?;
        Ok(ReferenceStore {
            root,
            http,
            allow_http: false,
        })
    }

    /// The folder downloads are kept in.
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[cfg(test)]
    pub fn for_tests(root: PathBuf) -> ReferenceStore {
        ReferenceStore {
            allow_http: true,
            ..ReferenceStore::new(root).unwrap()
        }
    }

    /// `$XDG_CACHE_HOME/jessie-agent/references`, else
    /// `~/.cache/jessie-agent/references`, beside the blob cache.
    pub fn default_root() -> anyhow::Result<PathBuf> {
        let blobs = crate::blobs::BlobCache::default_root()?;
        Ok(blobs.with_file_name("references"))
    }

    /// Whether a lease's input file is a download rather than a path on
    /// this machine.
    pub fn is_download(uri: &str) -> bool {
        uri.starts_with("https://") || uri.starts_with("http://")
    }

    /// The file on this machine: from the store if it's there, otherwise
    /// downloaded, checked against its size and digest, and stored.
    pub async fn get(&self, file: &InputFile) -> Result<PathBuf, FetchError> {
        let path = self.path_of(file)?;
        // Only checked bytes are ever renamed into place, so a file that
        // exists with the right size is the right file. Re-hashing a large
        // file on every job would cost more than it protects.
        if let Ok(meta) = fs::metadata(&path).await
            && meta.is_file()
            && meta.len() == file.size
        {
            return Ok(path);
        }
        self.download(file, &path).await?;
        Ok(path)
    }

    /// `<root>/<algorithm>/<2 hex>/<rest>/<file name from the URL>`. The
    /// digest's hex was checked when it was parsed; the name is checked
    /// here, since it becomes part of a path.
    fn path_of(&self, file: &InputFile) -> Result<PathBuf, FetchError> {
        let name = file
            .uri
            .split(['?', '#'])
            .next()
            .and_then(|url| url.rsplit('/').next())
            .unwrap_or_default();
        let plain = !name.is_empty()
            && name != "."
            && name != ".."
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        if !plain {
            return Err(FetchError::WrongContent(format!(
                "{} doesn't end in a plain file name",
                file.uri
            )));
        }
        let hex = file.digest.hex();
        Ok(self
            .root
            .join(file.digest.algorithm().name())
            .join(&hex[..2])
            .join(&hex[2..])
            .join(name))
    }

    async fn download(&self, file: &InputFile, path: &Path) -> Result<(), FetchError> {
        let secure = file.uri.starts_with("https://");
        if !secure && !(self.allow_http && file.uri.starts_with("http://")) {
            return Err(FetchError::WrongContent(format!(
                "{} is not an https:// URL",
                file.uri
            )));
        }
        let tmp_dir = self.root.join("tmp");
        fs::create_dir_all(&tmp_dir)
            .await
            .with_context(|| format!("creating {}", tmp_dir.display()))?;
        let n = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let tmp = tmp_dir.join(format!("{}-{n}", std::process::id()));

        println!("downloading {} ({} bytes)", file.uri, file.size);
        let outcome = self.stream_to(file, &tmp).await;
        if outcome.is_err() {
            // Best effort: a leftover temporary file is harmless.
            let _ = fs::remove_file(&tmp).await;
            return outcome;
        }

        let parent = path.parent().expect("a store path has a parent");
        fs::create_dir_all(parent)
            .await
            .with_context(|| format!("creating {}", parent.display()))?;
        fs::rename(&tmp, path)
            .await
            .with_context(|| format!("moving the download to {}", path.display()))?;
        Ok(())
    }

    /// Download to `tmp`, hashing as the bytes arrive, and check the result.
    async fn stream_to(&self, file: &InputFile, tmp: &Path) -> Result<(), FetchError> {
        let mut response = self
            .http
            .get(&file.uri)
            .send()
            .await
            .with_context(|| format!("requesting {}", file.uri))?;
        if !response.status().is_success() {
            return Err(FetchError::Io(anyhow::anyhow!(
                "{} answered {}",
                file.uri,
                response.status()
            )));
        }
        let mut out = fs::File::create(tmp)
            .await
            .with_context(|| format!("creating {}", tmp.display()))?;
        let mut hasher = Hasher::new(file.digest.algorithm());
        let mut size = 0u64;
        // `chunk()` hands over the body piece by piece as it arrives, so a
        // large file never sits in memory.
        while let Some(chunk) = response
            .chunk()
            .await
            .with_context(|| format!("reading {}", file.uri))?
        {
            size += chunk.len() as u64;
            // Stop as soon as it's too big, rather than filling the disk.
            if size > file.size {
                return Err(FetchError::WrongContent(format!(
                    "{} is larger than the {} bytes expected",
                    file.uri, file.size
                )));
            }
            hasher.update(&chunk);
            out.write_all(&chunk)
                .await
                .with_context(|| format!("writing {}", tmp.display()))?;
        }
        out.flush().await.context("flushing the download")?;
        if size != file.size {
            return Err(FetchError::WrongContent(format!(
                "{} is {size} bytes, not the {} expected",
                file.uri, file.size
            )));
        }
        let digest = hasher.finish();
        if digest != file.digest {
            return Err(FetchError::WrongContent(format!(
                "{} has the wrong content: it hashes to {digest}, not {}",
                file.uri, file.digest
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
pub mod testing {
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::routing::get;

    pub const BODY: &[u8] = b">tx1\nACGT\n";

    /// A local server that serves `BODY` at `/files/test.fa` and counts
    /// requests. Returns the base URL and the counter.
    pub async fn server() -> (String, Arc<Mutex<u32>>) {
        let hits = Arc::new(Mutex::new(0));
        let counter = hits.clone();
        let app = Router::new().route(
            "/files/test.fa",
            get(move || {
                *counter.lock().unwrap() += 1;
                async { BODY }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), hits)
    }
}

#[cfg(test)]
mod tests {
    use protocol::digest::{HashAlgorithm, digest_bytes};

    use super::*;

    use super::testing::{BODY, server};

    fn file(uri: &str, bytes: &[u8]) -> InputFile {
        InputFile {
            sample: None,
            uri: uri.to_string(),
            digest: digest_bytes(HashAlgorithm::Sha256, bytes),
            size: bytes.len() as u64,
        }
    }

    #[tokio::test]
    async fn downloads_once_then_reads_from_the_store() {
        let (base, hits) = server().await;
        let root = tempfile::tempdir().unwrap();
        let store = ReferenceStore::for_tests(root.path().to_path_buf());
        let wanted = file(&format!("{base}/files/test.fa"), BODY);

        let path = store.get(&wanted).await.unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), BODY);
        assert!(
            path.ends_with("test.fa"),
            "keeps the name: {}",
            path.display()
        );
        let again = store.get(&wanted).await.unwrap();

        assert_eq!(again, path);
        assert_eq!(*hits.lock().unwrap(), 1, "the second get downloads nothing");
        // Nothing is left in tmp/.
        assert_eq!(
            std::fs::read_dir(root.path().join("tmp")).unwrap().count(),
            0
        );
    }

    #[tokio::test]
    async fn the_wrong_content_is_refused_and_not_stored() {
        let (base, _) = server().await;
        let root = tempfile::tempdir().unwrap();
        let store = ReferenceStore::for_tests(root.path().to_path_buf());
        let mut wanted = file(&format!("{base}/files/test.fa"), BODY);
        wanted.digest = digest_bytes(HashAlgorithm::Sha256, b">tx1\nTTTT\n");

        let err = store.get(&wanted).await.unwrap_err();

        assert!(
            matches!(&err, FetchError::WrongContent(m) if m.contains("wrong content")),
            "{err}"
        );
        assert!(!store.path_of(&wanted).unwrap().exists());
        assert_eq!(
            std::fs::read_dir(root.path().join("tmp")).unwrap().count(),
            0
        );
    }

    #[tokio::test]
    async fn a_file_larger_than_promised_is_cut_off() {
        let (base, _) = server().await;
        let root = tempfile::tempdir().unwrap();
        let store = ReferenceStore::for_tests(root.path().to_path_buf());
        let mut wanted = file(&format!("{base}/files/test.fa"), BODY);
        wanted.size = 4;

        let err = store.get(&wanted).await.unwrap_err();

        assert!(
            err.to_string().contains("larger than the 4 bytes expected"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn a_missing_file_is_a_retryable_error() {
        let (base, _) = server().await;
        let root = tempfile::tempdir().unwrap();
        let store = ReferenceStore::for_tests(root.path().to_path_buf());
        let wanted = file(&format!("{base}/files/other.fa"), BODY);

        let err = store.get(&wanted).await.unwrap_err();

        assert!(matches!(&err, FetchError::Io(_)), "{err}");
        assert!(err.to_string().contains("404"), "{err}");
    }

    #[tokio::test]
    async fn only_https_outside_tests_and_only_plain_names() {
        let root = tempfile::tempdir().unwrap();
        let store = ReferenceStore::new(root.path().to_path_buf()).unwrap();
        let err = store
            .get(&file("http://example.org/a.fa", BODY))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("not an https:// URL"), "{err}");

        for bad in [
            "https://example.org/",
            "https://example.org/..",
            "https://example.org/a b",
        ] {
            let err = store.get(&file(bad, BODY)).await.unwrap_err();
            assert!(err.to_string().contains("plain file name"), "{bad}: {err}");
        }
    }
}
