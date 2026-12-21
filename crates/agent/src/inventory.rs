//! Inventory requests on the agent's side (docs/design/samplesheets.md §3):
//! browse a folder, or scan and hash the FASTQ files in it, for the
//! samplesheet builder.
//!
//! A loop of its own, beside the job loop in `serve`: a job can run for
//! hours, and a scientist clicking through folders shouldn't wait for it.
//! It polls every 2 seconds, because a person is waiting on the other end.
//!
//! Every path the control plane names is checked against the data roots
//! after resolving it fully (`DataRoots::resolve`), and so is every folder
//! and file found inside it, so a symbolic link can't lead a scan out.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use protocol::digest::HashAlgorithm;
use protocol::inventory::{
    BROWSE_MAX_ENTRIES, InventoryHeartbeat, InventoryKind, InventoryLease, InventoryOutcome,
    InventoryResult, ListedFile, Listing, SCAN_MAX_DEPTH, SCAN_MAX_FILES, Scan, ScannedFile,
    is_fastq,
};
use protocol::version::FormatVersion;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::client::Client;
use crate::data_roots::DataRoots;
use crate::digest_cache::DigestCache;
use crate::serve::Signals;

/// How often to ask for inventory work when there is none.
const POLL: Duration = Duration::from_secs(2);
/// After a failed poll (the control plane is down), wait longer.
const POLL_AFTER_ERROR: Duration = Duration::from_secs(10);
/// Files hashed at once. Hashing is CPU-bound and reads the disk; four
/// keeps a scan quick without starving a job running beside it.
const HASH_AT_ONCE: usize = 4;

/// Serve inventory requests until the first signal.
pub async fn inventory_loop(
    client: Client,
    roots: DataRoots,
    digests: Arc<DigestCache>,
    mut signals: Signals,
) {
    let reported: Vec<String> = roots
        .roots()
        .iter()
        .map(|root| root.display().to_string())
        .collect();
    loop {
        let polled = tokio::select! {
            _ = signals.wait_for(|count| *count >= 1) => return,
            polled = client.inventory_lease(reported.clone()) => polled,
        };
        let wait = match polled {
            Ok(Some(lease)) => {
                handle(&client, &roots, &digests, lease).await;
                continue;
            }
            Ok(None) => POLL,
            Err(error) => {
                eprintln!("warning: asking for inventory work failed: {error:#}");
                POLL_AFTER_ERROR
            }
        };
        tokio::select! {
            _ = signals.wait_for(|count| *count >= 1) => return,
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

/// Do one request, heartbeating meanwhile, and report the outcome.
async fn handle(
    client: &Client,
    roots: &DataRoots,
    digests: &Arc<DigestCache>,
    lease: InventoryLease,
) {
    let id = lease.inventory_id.clone();
    println!(
        "inventory {id}: {} {}/{}",
        lease.kind.as_str(),
        lease.root,
        lease.path
    );
    let progress = Arc::new(Progress::default());
    let heartbeats = tokio::spawn(heartbeat_loop(
        client.clone(),
        id.clone(),
        lease.attempt,
        Duration::from_secs(lease.heartbeat_every_secs.max(1)),
        progress.clone(),
    ));

    let outcome = match locate(roots, &lease.root, &lease.path).await {
        Err(reason) => InventoryOutcome::Failed { reason },
        Ok(folder) => match lease.kind {
            InventoryKind::Browse => browse(roots, &folder).await,
            InventoryKind::Scan => {
                let outcome = scan(
                    roots,
                    &folder,
                    digests.clone(),
                    lease.hash_algorithm,
                    progress.clone(),
                )
                .await;
                if let Err(error) = digests.save().await {
                    eprintln!("warning: saving the digest cache: {error:#}");
                }
                outcome
            }
        },
    };

    let result = InventoryResult {
        format_version: FormatVersion::current(),
        attempt: lease.attempt,
        outcome,
    };
    // A few tries: the answer may have cost minutes of hashing.
    for attempt in 1..=3 {
        match client.inventory_result(&id, &result).await {
            Ok(None) => break,
            Ok(Some(refusal)) => {
                eprintln!("inventory {id}: the control plane refused the result: {refusal}");
                break;
            }
            Err(error) if attempt < 3 => {
                eprintln!("warning: reporting inventory {id} failed, retrying: {error:#}");
                tokio::time::sleep(Duration::from_secs(2 * attempt)).await;
            }
            Err(error) => eprintln!("inventory {id}: giving up reporting: {error:#}"),
        }
    }
    heartbeats.abort();
}

/// What heartbeats report: "hashing 14 of 48 files" once a scan knows how
/// many files it has. Atomics, because the hashing tasks update it while
/// the heartbeat task reads it, with no lock.
#[derive(Default)]
struct Progress {
    hashed: AtomicUsize,
    total: AtomicUsize,
}

impl Progress {
    fn describe(&self) -> Option<String> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| {
            format!(
                "hashing {} of {total} files",
                self.hashed.load(Ordering::Relaxed)
            )
        })
    }
}

async fn heartbeat_loop(
    client: Client,
    id: String,
    attempt: u32,
    every: Duration,
    progress: Arc<Progress>,
) {
    loop {
        tokio::time::sleep(every).await;
        let beat = InventoryHeartbeat {
            format_version: FormatVersion::current(),
            attempt,
            progress: progress.describe(),
        };
        match client.inventory_heartbeat(&id, &beat).await {
            Ok(true) => {}
            // The control plane gave the request away; the work carries on
            // to its end, and its result is refused as stale. Browses and
            // scans change nothing on disk, so finishing is harmless.
            Ok(false) => return,
            Err(error) => eprintln!("warning: inventory heartbeat failed: {error:#}"),
        }
    }
}

/// The folder a request names: `root` must be one of this agent's data
/// roots exactly as it reported them, and `path` must stay inside once
/// resolved. Returns the folder as named (`root/path`), not resolved, so
/// the paths found in it start with the root the control plane asked
/// about.
async fn locate(roots: &DataRoots, root: &str, path: &str) -> Result<PathBuf, String> {
    let root = roots
        .roots()
        .iter()
        .find(|known| known.display().to_string() == root)
        .ok_or_else(|| format!("{root} is not one of this agent's data roots"))?;
    if path.starts_with('/') {
        return Err(format!("{path} is not relative to the data root"));
    }
    let folder = root.join(path);
    let resolved = roots.resolve(&folder).await?;
    if !resolved.is_dir() {
        return Err(format!("{} is not a folder", folder.display()));
    }
    Ok(folder)
}

/// One folder, one level: subfolders, and FASTQ files with their sizes.
/// Hidden entries are skipped; so is any symbolic link that leads outside
/// the data roots.
async fn browse(roots: &DataRoots, folder: &Path) -> InventoryOutcome {
    let entries = match entries(roots, folder).await {
        Ok(entries) => entries,
        Err(reason) => return InventoryOutcome::Failed { reason },
    };
    let mut listing = Listing {
        folders: Vec::new(),
        files: Vec::new(),
        truncated: false,
    };
    for entry in entries {
        if listing.folders.len() + listing.files.len() == BROWSE_MAX_ENTRIES {
            listing.truncated = true;
            break;
        }
        match entry.kind {
            Kind::Folder => listing.folders.push(entry.name),
            Kind::Fastq(size) => listing.files.push(ListedFile {
                name: entry.name,
                size,
            }),
        }
    }
    InventoryOutcome::Listed(listing)
}

/// The folder and up to [`SCAN_MAX_DEPTH`] levels below it: every FASTQ
/// file, hashed through the digest cache, a few at a time. Paths are
/// reported as found (under the folder asked about), not resolved, so they
/// read the way the scientist navigated to them.
async fn scan(
    roots: &DataRoots,
    folder: &Path,
    digests: Arc<DigestCache>,
    algorithm: HashAlgorithm,
    progress: Arc<Progress>,
) -> InventoryOutcome {
    // Find the files first (cheap), then hash them (slow), so progress
    // can say "of N".
    let mut found: Vec<PathBuf> = Vec::new();
    let mut truncated = false;
    // Breadth-first: (folder, depth). Sorted entries make the order of the
    // files the same on every scan.
    let mut queue = std::collections::VecDeque::from([(folder.to_path_buf(), 0usize)]);
    while let Some((dir, depth)) = queue.pop_front() {
        let entries = match entries(roots, &dir).await {
            Ok(entries) => entries,
            // A subfolder we can't read is skipped; the one asked for
            // must be readable.
            Err(reason) if depth == 0 => return InventoryOutcome::Failed { reason },
            Err(_) => continue,
        };
        for entry in entries {
            match entry.kind {
                Kind::Folder if depth < SCAN_MAX_DEPTH => {
                    queue.push_back((dir.join(&entry.name), depth + 1));
                }
                Kind::Folder => truncated = true,
                Kind::Fastq(_) if found.len() == SCAN_MAX_FILES => truncated = true,
                Kind::Fastq(_) => found.push(dir.join(&entry.name)),
            }
        }
    }

    progress.total.store(found.len(), Ordering::Relaxed);
    let limit = Arc::new(Semaphore::new(HASH_AT_ONCE));
    // `tokio::spawn` (which `JoinSet` uses) needs tasks that own what
    // they use, since a task may outlive the function that started it.
    // So each gets clones of `Arc`s: the cache, the slots and the
    // progress, shared rather than copied.
    let mut tasks = JoinSet::new();
    for (index, path) in found.iter().cloned().enumerate() {
        let limit = limit.clone();
        let progress = progress.clone();
        let digests = digests.clone();
        tasks.spawn(async move {
            // `acquire_owned` waits for one of the slots; the permit frees
            // it when dropped at the end of the task.
            let _permit = limit.acquire_owned().await;
            let hashed = digests.digest(&path, algorithm).await;
            progress.hashed.fetch_add(1, Ordering::Relaxed);
            (index, hashed)
        });
    }
    let mut files: Vec<Option<ScannedFile>> = vec![None; found.len()];
    while let Some(joined) = tasks.join_next().await {
        let (index, hashed) = match joined {
            Ok(done) => done,
            Err(error) => {
                return InventoryOutcome::Failed {
                    reason: format!("hashing failed: {error}"),
                };
            }
        };
        match hashed {
            Ok((digest, stamp)) => {
                files[index] = Some(ScannedFile {
                    path: found[index].display().to_string(),
                    size: stamp.size,
                    digest,
                    modified_secs: stamp.modified_secs(),
                });
            }
            // A file that vanished or changed mid-scan is left out; the
            // scientist can scan again.
            Err(error) => eprintln!("warning: {error:#}"),
        }
    }
    InventoryOutcome::Scanned(Scan {
        files: files.into_iter().flatten().collect(),
        truncated,
    })
}

/// What a folder holds that a scientist cares about.
#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Folder,
    /// A FASTQ file, with its size.
    Fastq(u64),
}

#[derive(Debug, PartialEq, Eq)]
struct Entry {
    name: String,
    kind: Kind,
}

/// A folder's subfolders and FASTQ files, sorted by name. Skipped: hidden
/// entries, names that aren't UTF-8 (they couldn't be shown or sent as
/// JSON), anything else, and anything that resolves outside the data roots
/// (a symbolic link out). A link inside the roots is followed.
async fn entries(roots: &DataRoots, dir: &Path) -> Result<Vec<Entry>, String> {
    let mut read = tokio::fs::read_dir(dir)
        .await
        .map_err(|error| format!("{}: {error}", dir.display()))?;
    let mut found = Vec::new();
    loop {
        let entry = match read.next_entry().await {
            Ok(Some(entry)) => entry,
            Ok(None) => break,
            Err(error) => return Err(format!("{}: {error}", dir.display())),
        };
        // `into_string` gives back the `OsString` if it isn't UTF-8.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(resolved) = roots.resolve(&entry.path()).await else {
            continue;
        };
        // `metadata` (not `symlink_metadata`) describes the link's target.
        let Ok(metadata) = tokio::fs::metadata(&resolved).await else {
            continue;
        };
        if metadata.is_dir() {
            found.push(Entry {
                name,
                kind: Kind::Folder,
            });
        } else if metadata.is_file() && is_fastq(&name) {
            found.push(Entry {
                name,
                kind: Kind::Fastq(metadata.len()),
            });
        }
    }
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use protocol::digest::digest_bytes;

    use super::*;

    const SHA: HashAlgorithm = HashAlgorithm::Sha256;

    /// A data root shaped like a sequencing delivery, and a folder outside.
    struct Setup {
        root: tempfile::TempDir,
        outside: tempfile::TempDir,
        roots: DataRoots,
    }

    fn setup() -> Setup {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("run1/B_R1.fastq.gz", "@b1");
        write("run1/A_R1.fq", "@a1");
        write("run1/A_R2.fq", "@a2");
        write("run1/notes.txt", "hello");
        write("run1/.hidden.fq", "@h");
        write("run1/lane2/A_L2_R1.fq", "@l1");
        write("run1/a/b/c/deep.fq", "@d3");
        write("run1/a/b/c/d/deeper.fq", "@d4");
        std::fs::write(outside.path().join("secret.fq"), "@s").unwrap();
        symlink(
            outside.path().join("secret.fq"),
            root.path().join("run1/link_out.fq"),
        )
        .unwrap();
        symlink(outside.path(), root.path().join("run1/folder_out")).unwrap();
        symlink(
            root.path().join("run1/A_R1.fq"),
            root.path().join("run1/alias.fq"),
        )
        .unwrap();
        let roots = DataRoots::new(&[root.path().to_path_buf()]).unwrap();
        Setup {
            root,
            outside,
            roots,
        }
    }

    impl Setup {
        fn root_text(&self) -> String {
            self.roots.roots()[0].display().to_string()
        }
    }

    #[tokio::test]
    async fn browse_lists_one_level_of_folders_and_fastq_files() {
        let setup = setup();
        let folder = locate(&setup.roots, &setup.root_text(), "run1")
            .await
            .unwrap();
        let InventoryOutcome::Listed(listing) = browse(&setup.roots, &folder).await else {
            panic!("expected a listing");
        };
        assert_eq!(listing.folders, ["a", "lane2"]);
        let names: Vec<&str> = listing.files.iter().map(|f| f.name.as_str()).collect();
        // No notes.txt, no hidden file, no links out; the link within is in.
        assert_eq!(names, ["A_R1.fq", "A_R2.fq", "B_R1.fastq.gz", "alias.fq"]);
        assert_eq!(listing.files[0].size, 3);
        assert!(!listing.truncated);
    }

    #[tokio::test]
    async fn locate_refuses_unknown_roots_and_escapes() {
        let setup = setup();
        let root = setup.root_text();
        let outside = setup.outside.path().display().to_string();
        assert!(locate(&setup.roots, &outside, "").await.is_err());
        assert!(locate(&setup.roots, &root, "/etc").await.is_err());
        let escape = locate(&setup.roots, &root, "run1/../..").await.unwrap_err();
        assert!(escape.contains("outside"), "{escape}");
        let link = locate(&setup.roots, &root, "run1/folder_out")
            .await
            .unwrap_err();
        assert!(link.contains("outside"), "{link}");
        let missing = locate(&setup.roots, &root, "nope").await.unwrap_err();
        assert!(missing.contains("nope"), "{missing}");
        let file = locate(&setup.roots, &root, "run1/A_R1.fq")
            .await
            .unwrap_err();
        assert!(file.contains("not a folder"), "{file}");
    }

    #[tokio::test]
    async fn scan_hashes_every_fastq_file_down_to_the_depth_limit() {
        let setup = setup();
        let digests = Arc::new(DigestCache::load(setup.outside.path().join("d.json")));
        let folder = locate(&setup.roots, &setup.root_text(), "run1")
            .await
            .unwrap();
        let progress = Arc::new(Progress::default());

        let outcome = scan(&setup.roots, &folder, digests, SHA, progress.clone()).await;

        let InventoryOutcome::Scanned(scan) = outcome else {
            panic!("expected a scan, got {outcome:?}");
        };
        let root = setup.root_text();
        let paths: Vec<String> = scan
            .files
            .iter()
            .map(|f| f.path.strip_prefix(&root).unwrap().to_string())
            .collect();
        assert_eq!(
            paths,
            [
                "/run1/A_R1.fq",
                "/run1/A_R2.fq",
                "/run1/B_R1.fastq.gz",
                "/run1/alias.fq",
                "/run1/lane2/A_L2_R1.fq",
                "/run1/a/b/c/deep.fq",
            ]
        );
        // `deeper.fq` is four levels down, past the limit, and says so.
        assert!(scan.truncated);
        assert_eq!(scan.files[0].digest, digest_bytes(SHA, b"@a1"));
        assert_eq!(scan.files[0].size, 3);
        assert!(scan.files[0].modified_secs > 1_700_000_000);
        assert_eq!(progress.describe().unwrap(), "hashing 6 of 6 files");
    }

    #[tokio::test]
    async fn scanning_a_folder_that_vanished_fails_with_a_reason() {
        let setup = setup();
        let digests = Arc::new(DigestCache::load(setup.outside.path().join("d.json")));
        let gone = setup.root.path().join("gone");
        let outcome = scan(&setup.roots, &gone, digests, SHA, Arc::default()).await;
        let InventoryOutcome::Failed { reason } = outcome else {
            panic!("expected a failure");
        };
        assert!(reason.contains("gone"), "{reason}");
    }
}
