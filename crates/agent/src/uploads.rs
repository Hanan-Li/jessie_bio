//! Uploading a job's reports and failure logs before its result
//! (docs/design/reports.md §1-2).
//!
//! Reports are the files of report-typed outputs (`SemanticType::is_report`),
//! which exist only when the job succeeded. Logs are uploaded when it failed
//! or timed out: Nextflow's console output, which has its "Error executing
//! process" summary, and `.nextflow.log`, its full debug log.
//!
//! Nothing here can fail the job: a report that can't be uploaded is a
//! warning in the result, and the science still counts.

use std::collections::BTreeSet;
use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use protocol::digest::{Digest, HashAlgorithm, digest_bytes};
use protocol::result::{JobResult, JobStatus, LOG_UPLOAD_LIMIT, LogFile, REPORT_UPLOAD_LIMIT};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::client::{Client, UploadOutcome};

/// Tries per file. Uploads happen while the heartbeats keep the lease, so
/// a short retry is affordable; then the result is posted regardless.
const TRIES: u32 = 3;
const FIRST_BACKOFF: Duration = Duration::from_secs(1);

/// Upload the job's reports and, if it failed, its logs; record the logs
/// in `result.logs` and anything that didn't upload in `result.warnings`.
/// `run_dir` is the job's run directory (`.nextflow.log` is there, the
/// console output in its `logs/`).
pub async fn upload(
    client: &Client,
    job_id: &str,
    attempt: u32,
    algorithm: HashAlgorithm,
    run_dir: &Path,
    result: &mut JobResult,
) {
    let uploader = Uploader {
        client,
        job_id,
        attempt,
    };
    // Identical files (two samples with the same report) are sent once.
    let mut sent: BTreeSet<Digest> = BTreeSet::new();

    // Reports. Collect first, then upload: `result` can't be borrowed for
    // reading (the loop) and for writing (a warning) at the same time.
    let mut reports = Vec::new();
    for output in result.outputs.iter().filter(|output| output.ty.is_report()) {
        for file in &output.files {
            reports.push((file.path.clone(), file.size, file.digest.clone()));
        }
    }
    for (path, size, digest) in reports {
        if size > REPORT_UPLOAD_LIMIT {
            result.warnings.push(format!(
                "report {path} is {size} bytes, over the {REPORT_UPLOAD_LIMIT}-byte upload \
                 limit: it stays on this machine only"
            ));
            continue;
        }
        if sent.contains(&digest) {
            continue;
        }
        // Reports are files; a directory output is never uploaded
        // (docs/design/quantification.md §3).
        if tokio::fs::metadata(&path)
            .await
            .is_ok_and(|meta| meta.is_dir())
        {
            result.warnings.push(format!(
                "report {path} is a directory, and only files are uploaded: it stays on this \
                 machine only"
            ));
            continue;
        }
        let uploaded = match tokio::fs::read(&path).await {
            Ok(bytes) => uploader.send(&digest, bytes).await,
            Err(error) => Err(format!("reading it failed: {error}")),
        };
        match uploaded {
            Ok(()) => {
                sent.insert(digest);
            }
            Err(why) => result
                .warnings
                .push(format!("report {path} was not uploaded: {why}")),
        }
    }

    // Logs, for a job that ran and went wrong.
    if !matches!(
        result.status,
        JobStatus::Failed { .. } | JobStatus::TimedOut
    ) {
        return;
    }
    for (name, path) in log_files(run_dir) {
        let bytes = match read_tail(&path, LOG_UPLOAD_LIMIT).await {
            Ok(Some(bytes)) => bytes,
            // No such log: Nextflow never started (a bad lease, missing
            // inputs), and the reasons are already warnings.
            Ok(None) => continue,
            Err(error) => {
                result
                    .warnings
                    .push(format!("log {name} was not uploaded: {error:#}"));
                continue;
            }
        };
        let digest = digest_bytes(algorithm, &bytes);
        let size = bytes.len() as u64;
        let uploaded = if sent.contains(&digest) {
            Ok(())
        } else {
            uploader.send(&digest, bytes).await
        };
        match uploaded {
            Ok(()) => {
                sent.insert(digest.clone());
                result.logs.push(LogFile {
                    name: name.to_string(),
                    size,
                    digest,
                });
            }
            Err(why) => result
                .warnings
                .push(format!("log {name} was not uploaded: {why}")),
        }
    }
}

/// The logs worth showing, by the name the UI shows them under.
fn log_files(run_dir: &Path) -> [(&'static str, PathBuf); 2] {
    [
        ("stdout.log", run_dir.join("logs").join("stdout.log")),
        ("nextflow.log", run_dir.join(".nextflow.log")),
    ]
}

/// A file's last `limit` bytes (all of it if smaller), or `None` if it
/// doesn't exist. Seeks rather than reading everything: a debug log can
/// grow to gigabytes.
async fn read_tail(path: &Path, limit: u64) -> anyhow::Result<Option<Vec<u8>>> {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("opening {}", path.display())),
    };
    let size = file.metadata().await?.len();
    if size > limit {
        file.seek(SeekFrom::Start(size - limit)).await?;
    }
    let mut bytes = Vec::with_capacity(size.min(limit) as usize);
    // `take` stops at `limit` even if the log grew since we looked.
    file.take(limit).read_to_end(&mut bytes).await?;
    Ok(Some(bytes))
}

/// The job an upload belongs to. Borrowed fields: it lives only for the
/// duration of [`upload`].
struct Uploader<'a> {
    client: &'a Client,
    job_id: &'a str,
    attempt: u32,
}

impl Uploader<'_> {
    /// Send one file, retrying what might work next time. `Err` says why
    /// it didn't upload, for the warning.
    async fn send(&self, digest: &Digest, bytes: Vec<u8>) -> Result<(), String> {
        let mut backoff = FIRST_BACKOFF;
        let mut last_error = String::new();
        for try_number in 1..=TRIES {
            // `bytes.clone()`: the request takes ownership of its body, and
            // a retry needs the bytes again.
            let outcome = self
                .client
                .upload(self.job_id, self.attempt, digest, bytes.clone())
                .await;
            match outcome {
                Ok(UploadOutcome::Stored) => return Ok(()),
                Ok(UploadOutcome::Refused(why)) => return Err(why),
                Err(error) => last_error = format!("{error:#}"),
            }
            if try_number < TRIES {
                tokio::time::sleep(backoff).await;
                backoff *= 2;
            }
        }
        Err(last_error)
    }
}

#[cfg(test)]
mod tests {
    use protocol::digest::digest_bytes;
    use protocol::result::{OutputFile, OutputResult};
    use protocol::types::{Cardinality, SemanticType};
    use protocol::version::FormatVersion;

    use super::*;
    use crate::fake_server::{self, Fake, TOKEN};

    const SHA: HashAlgorithm = HashAlgorithm::Sha256;

    fn output(name: &str, ty: SemanticType, files: Vec<OutputFile>) -> OutputResult {
        OutputResult {
            name: name.to_string(),
            cardinality: Cardinality::PerSample,
            ty,
            manifest: format!("outputs/{name}.csv"),
            files,
        }
    }

    /// Write `bytes` at `dir/name` and describe it as an output file.
    fn file(dir: &Path, name: &str, sample: &str, bytes: &[u8]) -> OutputFile {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        OutputFile {
            sample: Some(sample.to_string()),
            path: path.display().to_string(),
            size: bytes.len() as u64,
            digest: digest_bytes(SHA, bytes),
        }
    }

    fn result(status: JobStatus, outputs: Vec<OutputResult>) -> JobResult {
        JobResult {
            format_version: FormatVersion::current(),
            status,
            tasks: vec![],
            outputs,
            warnings: vec![],
            logs: vec![],
        }
    }

    async fn client(fake: Fake) -> (fake_server::Shared, Client) {
        let (fake, base) = fake_server::start(fake).await;
        (fake, Client::new(&base, TOKEN).unwrap())
    }

    #[tokio::test]
    async fn uploads_report_files_only_once_each() {
        let dir = tempfile::tempdir().unwrap();
        let (fake, client) = client(Fake::new()).await;
        let html = file(dir.path(), "gut.html", "gut", b"<html>same</html>");
        let twin = file(dir.path(), "liver.html", "liver", b"<html>same</html>");
        let zip = file(dir.path(), "gut.zip", "gut", b"not a report");
        let mut result = result(
            JobStatus::Succeeded,
            vec![
                output("fastqc_1__html", SemanticType::HtmlReport, vec![html, twin]),
                output("fastqc_1__zip", SemanticType::QcReport, vec![zip]),
            ],
        );

        upload(&client, "job-1", 1, SHA, dir.path(), &mut result).await;

        let fake = fake.lock().unwrap();
        // One upload: the twin has the same digest, the zip isn't a report.
        assert_eq!(fake.count("upload job-1"), 1);
        let digest = digest_bytes(SHA, b"<html>same</html>").to_string();
        assert_eq!(fake.uploads[&digest], b"<html>same</html>");
        assert_eq!(fake.seen[0].1["attempt"], "1");
        assert!(result.warnings.is_empty(), "{:?}", result.warnings);
        // A succeeded job sends no logs.
        assert!(result.logs.is_empty());
    }

    #[tokio::test]
    async fn a_failed_job_uploads_its_logs_and_only_their_tail() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("logs")).unwrap();
        std::fs::write(dir.path().join("logs/stdout.log"), "ERROR ~ boom\n").unwrap();
        // Larger than the limit: only the end is sent.
        let mut big = vec![b'.'; LOG_UPLOAD_LIMIT as usize];
        big.extend_from_slice(b"the end");
        std::fs::write(dir.path().join(".nextflow.log"), &big).unwrap();
        let (fake, client) = client(Fake::new()).await;
        let mut result = result(JobStatus::Failed { exit_code: Some(1) }, vec![]);

        upload(&client, "job-1", 2, SHA, dir.path(), &mut result).await;

        let names: Vec<&str> = result.logs.iter().map(|log| log.name.as_str()).collect();
        assert_eq!(names, ["stdout.log", "nextflow.log"]);
        let fake = fake.lock().unwrap();
        let nextflow_log = &fake.uploads[&result.logs[1].digest.to_string()];
        assert_eq!(nextflow_log.len() as u64, LOG_UPLOAD_LIMIT);
        assert!(nextflow_log.ends_with(b"the end"));
        assert_eq!(result.logs[1].size, LOG_UPLOAD_LIMIT);
        assert_eq!(
            fake.uploads[&result.logs[0].digest.to_string()],
            b"ERROR ~ boom\n"
        );
    }

    /// A job that never started Nextflow has no logs: nothing to send.
    #[tokio::test]
    async fn missing_logs_are_skipped_quietly() {
        let dir = tempfile::tempdir().unwrap();
        let (fake, client) = client(Fake::new()).await;
        let mut result = result(JobStatus::TimedOut, vec![]);

        upload(&client, "job-1", 1, SHA, dir.path(), &mut result).await;

        assert_eq!(fake.lock().unwrap().count("upload"), 0);
        assert!(result.logs.is_empty());
        assert!(result.warnings.is_empty());
    }

    /// A control plane that refuses uploads (here: one from before P1)
    /// costs warnings, never the result.
    #[tokio::test]
    async fn refused_uploads_become_warnings() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("logs")).unwrap();
        std::fs::write(dir.path().join("logs/stdout.log"), "ERROR ~ boom\n").unwrap();
        let (fake, client) = client(Fake {
            refuse_uploads: true,
            ..Fake::new()
        })
        .await;
        let mut result = result(JobStatus::Failed { exit_code: Some(1) }, vec![]);

        upload(&client, "job-1", 1, SHA, dir.path(), &mut result).await;

        // Refused, so not retried.
        assert_eq!(fake.lock().unwrap().count("upload"), 1);
        assert!(result.logs.is_empty());
        assert_eq!(result.warnings.len(), 1);
        assert!(
            result.warnings[0].starts_with("log stdout.log was not uploaded"),
            "{}",
            result.warnings[0]
        );
    }

    #[tokio::test]
    async fn reports_over_the_limit_stay_on_the_machine() {
        let dir = tempfile::tempdir().unwrap();
        let (fake, client) = client(Fake::new()).await;
        let mut huge = file(dir.path(), "multiqc.html", "x", b"<html/>");
        huge.sample = None;
        huge.size = REPORT_UPLOAD_LIMIT + 1;
        let mut result = result(
            JobStatus::Succeeded,
            vec![output(
                "multiqc_1__report",
                SemanticType::HtmlReport,
                vec![huge],
            )],
        );

        upload(&client, "job-1", 1, SHA, dir.path(), &mut result).await;

        assert_eq!(fake.lock().unwrap().count("upload"), 0);
        assert!(result.warnings[0].contains("upload limit"));
    }

    #[tokio::test]
    async fn a_directory_report_stays_on_the_machine() {
        let dir = tempfile::tempdir().unwrap();
        let (fake, client) = client(Fake::new()).await;
        let report_dir = dir.path().join("multiqc_data");
        std::fs::create_dir(&report_dir).unwrap();
        let entry = OutputFile {
            sample: None,
            path: report_dir.display().to_string(),
            size: 0,
            digest: digest_bytes(SHA, b"a tree"),
        };
        let mut result = result(
            JobStatus::Succeeded,
            vec![output(
                "multiqc_1__data",
                SemanticType::HtmlReport,
                vec![entry],
            )],
        );

        upload(&client, "job-1", 1, SHA, dir.path(), &mut result).await;

        assert_eq!(fake.lock().unwrap().count("upload"), 0);
        assert!(
            result.warnings[0].contains("is a directory"),
            "{:?}",
            result.warnings
        );
    }
}
