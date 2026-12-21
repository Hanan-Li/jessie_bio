//! Inventory requests: an agent looking at a folder on its machine for the
//! samplesheet builder (docs/design/samplesheets.md §3).
//!
//! ```text
//! POST /api/agent/inventory/lease            InventoryLeaseRequest → InventoryLease, or 204
//! POST /api/agent/inventory/{id}/heartbeat   InventoryHeartbeat    → 204, or 409
//! POST /api/agent/inventory/{id}/result      InventoryResult       → 200, or 409
//! ```
//!
//! A second kind of agent work next to jobs, with its own lease, so a
//! scientist browsing folders never waits behind an hours-long job. The
//! lease rules are the job lease's (docs/design/protocol.md §1): renewed by
//! heartbeats, fenced by `attempt`. New endpoints and new messages are
//! additive: an agent that doesn't know them never calls them.

use serde::{Deserialize, Serialize};

use crate::digest::{Digest, HashAlgorithm};
use crate::version::FormatVersion;

/// A browse lists at most this many entries (folders and files together);
/// the rest are left out and `truncated` says so.
pub const BROWSE_MAX_ENTRIES: usize = 1000;
/// A scan looks this many folder levels below the one asked for.
pub const SCAN_MAX_DEPTH: usize = 3;
/// A scan hashes at most this many files.
pub const SCAN_MAX_FILES: usize = 2000;

/// The agent asking for inventory work. Sent every couple of seconds, so it
/// also tells the control plane which folders this agent may read: the UI
/// offers them, and an agent that has never sent this can't be asked to
/// browse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryLeaseRequest {
    #[serde(default)]
    pub format_version: FormatVersion,
    pub agent_version: String,
    /// The agent's data roots, fully resolved (absolute paths).
    pub data_roots: Vec<String>,
}

/// One inventory request, leased to the agent that asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryLease {
    #[serde(default)]
    pub format_version: FormatVersion,
    pub inventory_id: String,
    /// The fencing token, echoed by every heartbeat and the result.
    pub attempt: u32,
    pub kind: InventoryKind,
    /// One of the agent's data roots, as it reported them.
    pub root: String,
    /// A folder inside `root`, relative to it, `/`-separated; empty for the
    /// root itself. The agent resolves it and checks it stays inside.
    pub path: String,
    pub hash_algorithm: HashAlgorithm,
    pub heartbeat_every_secs: u64,
}

/// What to do with the folder. No `Unknown` fallback: the agent must act
/// on it, so a new kind is a `format_version` bump (protocol.md §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InventoryKind {
    /// One level: subfolders and FASTQ files with sizes, no hashing.
    Browse,
    /// The folder and its subfolders, every FASTQ file hashed.
    Scan,
}

impl InventoryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            InventoryKind::Browse => "browse",
            InventoryKind::Scan => "scan",
        }
    }
}

impl std::str::FromStr for InventoryKind {
    type Err = String;

    fn from_str(text: &str) -> Result<InventoryKind, String> {
        match text {
            "browse" => Ok(InventoryKind::Browse),
            "scan" => Ok(InventoryKind::Scan),
            other => Err(format!("unknown inventory kind `{other}`")),
        }
    }
}

/// "Still working on it", with progress for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryHeartbeat {
    #[serde(default)]
    pub format_version: FormatVersion,
    pub attempt: u32,
    /// e.g. "hashing 14 of 48 files".
    #[serde(default)]
    pub progress: Option<String>,
}

/// The agent's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InventoryResult {
    #[serde(default)]
    pub format_version: FormatVersion,
    pub attempt: u32,
    pub outcome: InventoryOutcome,
}

/// `listed` answers a browse, `scanned` a scan; `failed` either. The
/// control plane acts on each, so a new variant is a `format_version` bump.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum InventoryOutcome {
    Listed(Listing),
    Scanned(Scan),
    /// The folder doesn't exist, is outside the data roots, can't be
    /// read… A sentence for the scientist.
    Failed {
        reason: String,
    },
}

/// One folder's contents, names only (relative to the folder), sorted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub folders: Vec<String>,
    pub files: Vec<ListedFile>,
    /// More than [`BROWSE_MAX_ENTRIES`] entries: the rest were left out.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedFile {
    pub name: String,
    pub size: u64,
}

/// Every FASTQ file found, hashed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scan {
    pub files: Vec<ScannedFile>,
    /// More than [`SCAN_MAX_FILES`] files, or folders deeper than
    /// [`SCAN_MAX_DEPTH`]: some were left out.
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedFile {
    /// Absolute, inside the request's root: the path a job will read.
    pub path: String,
    pub size: u64,
    pub digest: Digest,
    /// Modification time, seconds since 1970 (UTC). Informational: the
    /// digest is what identifies the bytes.
    pub modified_secs: i64,
}

/// Is `name` a FASTQ file, by its name? Shared, so the agent's scan and
/// anything the control plane checks agree.
pub fn is_fastq(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.strip_suffix(".gz").unwrap_or(&name);
    name.ends_with(".fastq") || name.ends_with(".fq")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::digest::digest_bytes;

    #[test]
    fn lease_json_shape() {
        let lease = InventoryLease {
            format_version: FormatVersion::current(),
            inventory_id: "4c1d".to_string(),
            attempt: 1,
            kind: InventoryKind::Scan,
            root: "/data/sequencing".to_string(),
            path: "run42/fastq".to_string(),
            hash_algorithm: HashAlgorithm::Sha256,
            heartbeat_every_secs: 20,
        };
        let json = serde_json::to_value(&lease).unwrap();
        assert_eq!(json["kind"], "scan");
        assert_eq!(json["hash_algorithm"], "sha256");
        assert_eq!(
            serde_json::from_value::<InventoryLease>(json).unwrap(),
            lease
        );
    }

    #[test]
    fn outcomes_are_tagged() {
        let scanned = InventoryResult {
            format_version: FormatVersion::current(),
            attempt: 2,
            outcome: InventoryOutcome::Scanned(Scan {
                files: vec![ScannedFile {
                    path: "/data/A_R1.fq.gz".to_string(),
                    size: 3,
                    digest: digest_bytes(HashAlgorithm::Sha256, b"@r\n"),
                    modified_secs: 1_766_275_200,
                }],
                truncated: false,
            }),
        };
        let json = serde_json::to_value(&scanned).unwrap();
        assert_eq!(json["outcome"]["outcome"], "scanned");
        assert_eq!(json["outcome"]["files"][0]["size"], 3);
        assert_eq!(
            serde_json::from_value::<InventoryResult>(json).unwrap(),
            scanned
        );

        let failed: InventoryResult = serde_json::from_value(json!({
            "attempt": 1,
            "outcome": { "outcome": "failed", "reason": "no such folder" }
        }))
        .unwrap();
        assert_eq!(
            failed.outcome,
            InventoryOutcome::Failed {
                reason: "no such folder".to_string()
            }
        );
    }

    #[test]
    fn unknown_kinds_and_outcomes_are_refused() {
        // Neither side may guess at work it doesn't understand.
        assert!(serde_json::from_value::<InventoryKind>(json!("delete")).is_err());
        assert!(serde_json::from_value::<InventoryOutcome>(json!({ "outcome": "moved" })).is_err());
    }

    #[test]
    fn fastq_names() {
        for name in ["a.fastq", "a.fq", "A_R1.FASTQ.GZ", "b.fq.gz"] {
            assert!(is_fastq(name), "{name}");
        }
        for name in ["a.bam", "a.fastq.bz2", "fastq", "a.gz", "notes.txt"] {
            assert!(!is_fastq(name), "{name}");
        }
    }
}
