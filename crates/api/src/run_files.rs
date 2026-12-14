//! Reports and logs a run's jobs uploaded (docs/design/reports.md §2).
//!
//! An agent uploads each file before it posts the job's result
//! ([`record_upload`]); accepting the result then links the uploads to the
//! run's steps and samples ([`link`]). The bytes themselves are in the
//! [`FileStore`](crate::files::FileStore).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Context;
use protocol::job::{JobInterface, JobOutput};
use protocol::result::JobResult;
use sqlx::types::Json;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::agents::Agent;

/// Whether `agent` holds the current lease on `attempt` of `job_id`: the
/// same check the heartbeat and result make, so an upload is scoped exactly
/// like them.
pub async fn holds_lease(
    pool: &PgPool,
    agent: &Agent,
    job_id: Uuid,
    attempt: u32,
) -> anyhow::Result<bool> {
    let attempt = i32::try_from(attempt)?;
    let held: Option<i32> = sqlx::query_scalar(
        "SELECT 1 FROM jobs
         WHERE id = $1 AND attempt = $2 AND agent_id = $3 AND state = 'leased'",
    )
    .bind(job_id)
    .bind(attempt)
    .bind(agent.id)
    .fetch_optional(pool)
    .await?;
    Ok(held.is_some())
}

/// Remember that this attempt uploaded `digest`. Uploading it again (a
/// retry) changes nothing.
pub async fn record_upload(
    pool: &PgPool,
    job_id: Uuid,
    attempt: u32,
    digest: &str,
    size: u64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO job_uploads (job_id, attempt, digest, size) VALUES ($1, $2, $3, $4)
         ON CONFLICT DO NOTHING",
    )
    .bind(job_id)
    .bind(i32::try_from(attempt)?)
    .bind(digest)
    .bind(i64::try_from(size)?)
    .execute(pool)
    .await?;
    Ok(())
}

/// Link the files a result names to the run, in the result's own
/// transaction: each file of a report output, and each log, that was
/// uploaded for this job and attempt becomes a row of `run_files`. A file
/// that wasn't uploaded (too large, or the upload failed) is skipped: the
/// agent has already warned, and a missing report must not fail a run
/// whose science succeeded.
///
/// Which outputs are reports, and which node and port each belongs to,
/// comes from the job's interface (written by the compiler at launch), not
/// from the result: the agent says what it produced, never what it means.
pub async fn link(
    tx: &mut Transaction<'_, Postgres>,
    job_id: Uuid,
    attempt: i32,
    result: &JobResult,
) -> anyhow::Result<()> {
    let (run_id, Json(interface)): (Uuid, Json<JobInterface>) =
        sqlx::query_as("SELECT run_id, interface FROM jobs WHERE id = $1")
            .bind(job_id)
            .fetch_one(&mut **tx)
            .await?;
    let uploaded: BTreeSet<String> =
        sqlx::query_scalar("SELECT digest FROM job_uploads WHERE job_id = $1 AND attempt = $2")
            .bind(job_id)
            .bind(attempt)
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .collect();
    if uploaded.is_empty() {
        return Ok(());
    }

    // The interface's report outputs, by name. A `BTreeMap` (rather than a
    // `HashMap`) keeps iteration order stable, which keeps tests simple.
    let reports: BTreeMap<&str, &JobOutput> = interface
        .outputs
        .iter()
        .filter(|output| output.ty.is_report())
        .map(|output| (output.name.as_str(), output))
        .collect();

    for output in &result.outputs {
        let Some(spec) = reports.get(output.name.as_str()) else {
            continue;
        };
        for file in &output.files {
            let digest = file.digest.to_string();
            if !uploaded.contains(&digest) {
                continue;
            }
            let name = file_name(&file.path);
            let row = RunFile {
                run_id,
                job_id,
                attempt,
                kind: "report",
                node: Some(spec.node.clone()),
                output: Some(spec.port.clone()),
                sample: file.sample.clone(),
                media_type: media_type(&name),
                name,
                digest,
                size: file.size,
            };
            row.insert(tx).await?;
        }
    }

    for log in &result.logs {
        let digest = log.digest.to_string();
        if !uploaded.contains(&digest) {
            continue;
        }
        let row = RunFile {
            run_id,
            job_id,
            attempt,
            kind: "log",
            node: None,
            output: None,
            sample: None,
            // Logs are text whatever they're called: never served as HTML.
            media_type: "text/plain; charset=utf-8",
            name: log.name.clone(),
            digest,
            size: log.size,
        };
        row.insert(tx).await?;
    }
    Ok(())
}

/// A row of `run_files`. It owns copies of its strings (cloned from the
/// result), the simple choice: the copies are small and short-lived.
struct RunFile {
    run_id: Uuid,
    job_id: Uuid,
    attempt: i32,
    kind: &'static str,
    node: Option<String>,
    output: Option<String>,
    sample: Option<String>,
    name: String,
    media_type: &'static str,
    digest: String,
    size: u64,
}

impl RunFile {
    async fn insert(&self, tx: &mut Transaction<'_, Postgres>) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO run_files
                 (run_id, job_id, attempt, kind, node, output, sample, name, media_type, digest, size)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(self.run_id)
        .bind(self.job_id)
        .bind(self.attempt)
        .bind(self.kind)
        .bind(&self.node)
        .bind(&self.output)
        .bind(&self.sample)
        .bind(&self.name)
        .bind(self.media_type)
        .bind(&self.digest)
        .bind(i64::try_from(self.size).context("file size")?)
        .execute(&mut **tx)
        .await?;
        Ok(())
    }
}

/// The last part of an agent's path: `gut_1_fastqc.html`.
fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// Served as this type later. Only what reports are today; anything else is
/// a download, never rendered.
fn media_type(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".html") || lower.ends_with(".htm") {
        "text/html; charset=utf-8"
    } else if lower.ends_with(".json") {
        "application/json"
    } else if lower.ends_with(".log") || lower.ends_with(".txt") || lower.ends_with(".tsv") {
        "text/plain; charset=utf-8"
    } else {
        "application/octet-stream"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_and_media_types() {
        assert_eq!(
            file_name("/runs/r1/results/fastqc_1__html/gut/gut_1_fastqc.html"),
            "gut_1_fastqc.html"
        );
        assert_eq!(file_name("report.html"), "report.html");
        assert_eq!(
            media_type("multiqc_report.HTML"),
            "text/html; charset=utf-8"
        );
        assert_eq!(media_type("plot.json"), "application/json");
        assert_eq!(media_type("gut_1_fastqc.zip"), "application/octet-stream");
    }
}
