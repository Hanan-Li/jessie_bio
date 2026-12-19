//! Hashing files (docs/design/agent.md §2, local mode step 5).
//!
//! Files are read in 1 MiB chunks, so a 50 GB BAM never sits in memory.
//! Hashing is CPU work, not waiting, so it runs on tokio's blocking thread
//! pool (`spawn_blocking`) rather than on the async threads, which must stay
//! free to service streams and timers.
//!
//! The hash itself is `protocol::digest::Hasher`, shared with the API, so
//! both sides compute digests the same way.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use std::collections::BTreeMap;

use anyhow::{Context, bail};
use protocol::blob::{BlobRef, Tree};
use protocol::digest::{Digest, HashAlgorithm, Hasher};

const CHUNK: usize = 1 << 20; // 1 MiB

/// Hash a file and measure its size, off the async threads.
pub async fn hash_file(path: PathBuf, algorithm: HashAlgorithm) -> anyhow::Result<(Digest, u64)> {
    // `move` hands `path` to the closure, which runs on another thread.
    // The `?` handles "the blocking task panicked"; the inner Result is
    // the hashing's own.
    tokio::task::spawn_blocking(move || hash_file_blocking(&path, algorithm))
        .await
        .context("hashing task panicked")?
}

fn hash_file_blocking(path: &Path, algorithm: HashAlgorithm) -> anyhow::Result<(Digest, u64)> {
    let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = Hasher::new(algorithm);
    let mut buffer = vec![0u8; CHUNK];
    let mut size = 0u64;
    loop {
        let read = file
            .read(&mut buffer)
            .with_context(|| format!("reading {}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok((hasher.finish(), size))
}

/// Hash a directory as a tree (docs/design/protocol.md §5): every file
/// inside, at any depth, listed by its `/`-separated relative path with its
/// digest and size, the same `Tree` a project is. The directory's digest is
/// the tree's digest, and its size the sum of its files. Timestamps and
/// permissions don't count, so two copies of a directory hash the same.
pub async fn hash_dir(path: PathBuf, algorithm: HashAlgorithm) -> anyhow::Result<(Digest, u64)> {
    tokio::task::spawn_blocking(move || hash_dir_blocking(&path, algorithm))
        .await
        .context("hashing task panicked")?
}

fn hash_dir_blocking(dir: &Path, algorithm: HashAlgorithm) -> anyhow::Result<(Digest, u64)> {
    let mut listing = BTreeMap::new();
    let mut total = 0u64;
    // An explicit stack instead of recursion: (directory, its path in the tree).
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((current, prefix)) = pending.pop() {
        let entries = std::fs::read_dir(&current)
            .with_context(|| format!("listing {}", current.display()))?;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                bail!("{} has a name that isn't UTF-8", entry.path().display());
            };
            let relative = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };
            // `file_type` doesn't follow symbolic links, so a link is seen
            // as a link. Published outputs are copies, so a link means
            // something unexpected: refuse it rather than guess.
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                bail!("{} is a symbolic link", entry.path().display());
            } else if kind.is_dir() {
                pending.push((entry.path(), relative));
            } else {
                let (digest, size) = hash_file_blocking(&entry.path(), algorithm)?;
                total += size;
                listing.insert(relative, BlobRef { digest, size });
            }
        }
    }
    let tree = Tree::from_listing(listing)?;
    Ok((tree.to_blob(algorithm).reference.digest, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn hash_bytes(bytes: &[u8]) -> (Digest, u64) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, bytes).unwrap();
        hash_file(path, HashAlgorithm::Sha256).await.unwrap()
    }

    #[tokio::test]
    async fn matches_the_published_sha256_test_vectors() {
        // FIPS 180-2 test vectors.
        let (digest, size) = hash_bytes(b"abc").await;
        assert_eq!(
            digest.to_string(),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(size, 3);

        let (digest, size) = hash_bytes(b"").await;
        assert_eq!(
            digest.hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(size, 0);
    }

    #[tokio::test]
    async fn chunking_gives_the_same_hash_as_hashing_in_one_go() {
        // 2.5 chunks, with varied bytes so a misplaced chunk would show.
        let bytes: Vec<u8> = (0..(CHUNK * 5 / 2)).map(|i| (i % 251) as u8).collect();
        let (digest, size) = hash_bytes(&bytes).await;

        let expected = <sha2::Sha256 as sha2::Digest>::digest(&bytes);
        assert_eq!(
            digest,
            Digest::from_bytes(HashAlgorithm::Sha256, &expected).unwrap()
        );
        assert_eq!(size, bytes.len() as u64);
    }

    #[tokio::test]
    async fn a_missing_file_is_an_error_naming_it() {
        let err = hash_file(PathBuf::from("/no/such/file"), HashAlgorithm::Sha256)
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("/no/such/file"));
    }

    /// Write `files` (relative path → content) under a new temporary directory.
    fn dir_with(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, bytes) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        dir
    }

    #[tokio::test]
    async fn a_directory_hashes_to_its_tree() {
        let files: [(&str, &[u8]); 3] = [
            ("a.txt", b"one"),
            ("sub/b.txt", b"two"),
            ("sub/deeper/c", b""),
        ];
        let dir = dir_with(&files);

        let (digest, size) = hash_dir(dir.path().to_path_buf(), HashAlgorithm::Sha256)
            .await
            .unwrap();

        // The same tree a project with these files would have.
        let in_memory = files
            .iter()
            .map(|(path, bytes)| (path.to_string(), bytes.to_vec()))
            .collect();
        let (tree, _) = Tree::from_files(HashAlgorithm::Sha256, in_memory).unwrap();
        assert_eq!(digest, tree.to_blob(HashAlgorithm::Sha256).reference.digest);
        assert_eq!(size, 6);
    }

    #[tokio::test]
    async fn the_same_files_hash_the_same_wherever_they_are() {
        let first = dir_with(&[("x/1", b"a"), ("y", b"b")]);
        let second = dir_with(&[("y", b"b"), ("x/1", b"a")]);
        let changed = dir_with(&[("y", b"b"), ("x/1", b"A")]);
        let hash =
            |dir: &tempfile::TempDir| hash_dir(dir.path().to_path_buf(), HashAlgorithm::Sha256);
        let (a, b, c) = (
            hash(&first).await.unwrap(),
            hash(&second).await.unwrap(),
            hash(&changed).await.unwrap(),
        );
        assert_eq!(a, b);
        assert_ne!(a.0, c.0);
    }

    #[tokio::test]
    async fn a_symbolic_link_inside_is_refused() {
        let dir = dir_with(&[("real", b"x")]);
        std::os::unix::fs::symlink(dir.path().join("real"), dir.path().join("link")).unwrap();
        let err = hash_dir(dir.path().to_path_buf(), HashAlgorithm::Sha256)
            .await
            .unwrap_err();
        assert!(format!("{err:#}").contains("is a symbolic link"), "{err:#}");
    }
}
