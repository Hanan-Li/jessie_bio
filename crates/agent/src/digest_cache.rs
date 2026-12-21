//! Remembered digests (docs/design/samplesheets.md §3): a file whose path,
//! size, modification time and inode are all unchanged since it was hashed
//! is taken to have the same bytes, so scanning a folder twice reads each
//! file once. The same trick as git's index and Bazel's file digest cache.
//!
//! It is a shortcut, not a proof: a program that rewrites a file and then
//! puts its modification time back would fool it. Nothing in a lab does
//! that by accident, and the worst outcome is a digest describing bytes
//! the file no longer has, which is what a plain re-hash protects against
//! when it matters.
//!
//! Kept as one JSON file in the agent's cache directory (`digests.json` in
//! `--cache-dir`), loaded at
//! startup and written back (atomically: a temporary file, then a rename)
//! after each scan. Thousands of files make a few hundred kilobytes.

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::Context;
use protocol::digest::{Digest, HashAlgorithm};
use serde::{Deserialize, Serialize};

use crate::hashing;

/// What identifies a file's state without reading it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub size: u64,
    /// Nanoseconds since 1970, so two writes in the same second differ.
    pub modified_ns: i128,
    /// A file replaced by another with the same size and time (a `mv` over
    /// it) has a new inode.
    pub inode: u64,
}

impl Stamp {
    pub fn of(metadata: &std::fs::Metadata) -> Stamp {
        Stamp {
            size: metadata.len(),
            modified_ns: i128::from(metadata.mtime()) * 1_000_000_000
                + i128::from(metadata.mtime_nsec()),
            inode: metadata.ino(),
        }
    }

    pub fn modified_secs(&self) -> i64 {
        (self.modified_ns.div_euclid(1_000_000_000)) as i64
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    stamp: Stamp,
    digest: Digest,
}

/// Shared by the scans and the job loop; the `Mutex` lets several tasks
/// read and update it, one at a time. Held only for map lookups, never
/// while hashing.
pub struct DigestCache {
    file: PathBuf,
    entries: Mutex<BTreeMap<String, Entry>>,
}

impl DigestCache {
    /// Load the cache, or start empty. A missing or unreadable file is
    /// not an error: the cache only saves time, so losing it costs a
    /// re-hash, never a wrong answer.
    pub fn load(file: PathBuf) -> DigestCache {
        let entries = std::fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        DigestCache {
            file,
            entries: Mutex::new(entries),
        }
    }

    /// The digest of the file at `path`, from the cache if its stamp is
    /// unchanged and the digest uses `algorithm`, otherwise by hashing it
    /// (and remembering the answer). Also returns the stamp it relied on.
    pub async fn digest(
        &self,
        path: &Path,
        algorithm: HashAlgorithm,
    ) -> anyhow::Result<(Digest, Stamp)> {
        let key = path.display().to_string();
        let metadata = tokio::fs::metadata(path)
            .await
            .with_context(|| format!("reading {}", path.display()))?;
        let stamp = Stamp::of(&metadata);
        if let Some(entry) = self.lock().get(&key)
            && entry.stamp == stamp
            && entry.digest.algorithm() == algorithm
        {
            return Ok((entry.digest.clone(), stamp));
        }

        let (digest, size) = hashing::hash_file(path.to_path_buf(), algorithm).await?;
        // The file changed while it was being read: the digest may match
        // neither version, so don't remember it, and say so.
        let after = Stamp::of(
            &tokio::fs::metadata(path)
                .await
                .with_context(|| format!("reading {}", path.display()))?,
        );
        if after != stamp || size != stamp.size {
            anyhow::bail!("{} changed while it was being hashed", path.display());
        }
        self.lock().insert(
            key,
            Entry {
                stamp,
                digest: digest.clone(),
            },
        );
        Ok((digest, stamp))
    }

    /// Write the cache to disk.
    pub async fn save(&self) -> anyhow::Result<()> {
        // Serialize under the lock, write without it.
        let bytes = serde_json::to_vec(&*self.lock())?;
        if let Some(dir) = self.file.parent() {
            tokio::fs::create_dir_all(dir)
                .await
                .with_context(|| format!("creating {}", dir.display()))?;
        }
        let tmp = self.file.with_extension("json.tmp");
        tokio::fs::write(&tmp, bytes)
            .await
            .with_context(|| format!("writing {}", tmp.display()))?;
        tokio::fs::rename(&tmp, &self.file)
            .await
            .with_context(|| format!("replacing {}", self.file.display()))?;
        Ok(())
    }

    /// A poisoned lock (a task panicked while holding it) still holds a
    /// usable map: entries are inserted whole, so take it anyway.
    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Entry>> {
        self.entries
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.lock().len()
    }
}

#[cfg(test)]
mod tests {
    use protocol::digest::digest_bytes;

    use super::*;

    const SHA: HashAlgorithm = HashAlgorithm::Sha256;

    #[tokio::test]
    async fn hashes_once_then_remembers_across_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("A_R1.fq");
        std::fs::write(&file, "@r1\n").unwrap();
        let cache_file = dir.path().join("cache/digests.json");

        let cache = DigestCache::load(cache_file.clone());
        let (digest, stamp) = cache.digest(&file, SHA).await.unwrap();
        assert_eq!(digest, digest_bytes(SHA, b"@r1\n"));
        assert_eq!(stamp.size, 4);
        cache.save().await.unwrap();

        let reloaded = DigestCache::load(cache_file);
        assert_eq!(reloaded.len(), 1);
        // Proof that it came from the cache: an entry we planted with a
        // made-up digest for the file's current stamp is believed.
        let planted = digest_bytes(SHA, b"not the content");
        reloaded
            .lock()
            .get_mut(&file.display().to_string())
            .unwrap()
            .digest = planted.clone();
        assert_eq!(reloaded.digest(&file, SHA).await.unwrap().0, planted);
    }

    #[tokio::test]
    async fn a_changed_file_is_hashed_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("A_R1.fq");
        std::fs::write(&file, "@r1\n").unwrap();
        let cache = DigestCache::load(dir.path().join("digests.json"));
        cache.digest(&file, SHA).await.unwrap();

        // Same size, new content; replacing the file gives it a new inode
        // even if the clock is too coarse to change the time.
        let replacement = dir.path().join("new.fq");
        std::fs::write(&replacement, "@r2\n").unwrap();
        std::fs::rename(&replacement, &file).unwrap();

        let (digest, _) = cache.digest(&file, SHA).await.unwrap();
        assert_eq!(digest, digest_bytes(SHA, b"@r2\n"));
    }

    #[test]
    fn a_corrupt_cache_file_starts_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("digests.json");
        std::fs::write(&file, "{ not json").unwrap();
        assert_eq!(DigestCache::load(file).len(), 0);
    }
}
