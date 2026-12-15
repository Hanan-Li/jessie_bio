//! Reports and logs a run's jobs uploaded (docs/design/reports.md §2, §4).
//!
//! An agent uploads each file before it posts the job's result
//! ([`record_upload`]); accepting the result then links the uploads to the
//! run's steps and samples ([`link`]). The bytes themselves are in the
//! [`FileStore`](crate::files::FileStore).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Context;
use axum::extract::rejection::PathRejection;
use axum::extract::{Path, Query, State};
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_SECURITY_POLICY, CONTENT_TYPE, REFERRER_POLICY,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use protocol::digest::Digest;
use protocol::job::{JobInterface, JobOutput};
use protocol::result::JobResult;
use serde::{Deserialize, Serialize};
use sqlx::types::Json as JsonColumn;
use sqlx::{PgPool, Postgres, Transaction};
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::agents::Agent;
use crate::error::{ApiError, ErrorBody};
use crate::links::{LINK_LIFETIME, Signature};
use crate::users::User;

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
    let (run_id, JsonColumn(interface)): (Uuid, JsonColumn<JobInterface>) =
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

// ---------------------------------------------------------------------------
// For the UI (docs/design/reports.md §4)
//
// GET  /api/runs/{id}                → each job's `files` (in runs.rs)
// POST /api/run-files/{id}/link      → { url, expires_in_secs }
// GET  /api/run-files/{id}/content   → the file, sandboxed; with the
//                                      development token or a signed link

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/run-files/{id}/link", post(create_link))
        .route("/api/run-files/{id}/content", get(content))
}

/// This module's part of the OpenAPI description (`crate::openapi`).
#[derive(OpenApi)]
#[openapi(paths(create_link, content), components(schemas(RunFileView)))]
pub(crate) struct Docs;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunFileKind {
    /// A file of a report-typed output: shown in the browser.
    Report,
    /// A failed or timed-out job's log.
    Log,
}

/// A report or log, as the run page lists it under its job.
#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct RunFileView {
    pub id: Uuid,
    pub kind: RunFileKind,
    /// The job attempt that uploaded it: a retried job's earlier attempts
    /// keep their logs.
    pub attempt: i32,
    /// The step and output port, for reports.
    pub node: Option<String>,
    pub output: Option<String>,
    /// For per-sample reports.
    pub sample: Option<String>,
    /// e.g. `gut_1_fastqc.html`, `nextflow.log`.
    pub name: String,
    pub media_type: String,
    pub size: i64,
}

/// Every run file of a run, by job id: reports in step, sample and name
/// order, then logs, newest attempt first.
pub(crate) async fn for_run(
    pool: &PgPool,
    run_id: Uuid,
) -> anyhow::Result<BTreeMap<Uuid, Vec<RunFileView>>> {
    type Row = (
        Uuid,
        Uuid,
        String,
        i32,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        String,
        i64,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, job_id, kind, attempt, node, output, sample, name, media_type, size
         FROM run_files WHERE run_id = $1
         ORDER BY kind DESC, attempt DESC, node, output, sample NULLS FIRST, name",
    )
    .bind(run_id)
    .fetch_all(pool)
    .await?;
    let mut files: BTreeMap<Uuid, Vec<RunFileView>> = BTreeMap::new();
    for (id, job_id, kind, attempt, node, output, sample, name, media_type, size) in rows {
        let kind = match kind.as_str() {
            "report" => RunFileKind::Report,
            "log" => RunFileKind::Log,
            // The table's CHECK allows only those two.
            other => anyhow::bail!("run file {id} has an unknown kind `{other}`"),
        };
        files.entry(job_id).or_default().push(RunFileView {
            id,
            kind,
            attempt,
            node,
            output,
            sample,
            name,
            media_type,
            size,
        });
    }
    Ok(files)
}

#[derive(Debug, Serialize, ToSchema)]
struct Link {
    /// Relative to the API (`/api/run-files/{id}/content?expires=…&sig=…`):
    /// works without the token, for an iframe or a new tab.
    url: String,
    expires_in_secs: u64,
}

#[utoipa::path(
    post,
    path = "/api/run-files/{id}/link",
    tag = "runs",
    params(("id" = Uuid, Path, description = "The run file's id")),
    responses(
        (status = 200, body = Link),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 404, description = "No such file", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn create_link(
    State(state): State<AppState>,
    _user: User,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<Link>, ApiError> {
    let Path(id) = id?;
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM run_files WHERE id = $1")
        .bind(id)
        .fetch_optional(&state.pool)
        .await?;
    exists.ok_or_else(|| ApiError::not_found("run file"))?;
    let Signature { expires, sig } = state.link_key.sign(id);
    Ok(Json(Link {
        url: format!("/api/run-files/{id}/content?expires={expires}&sig={sig}"),
        expires_in_secs: LINK_LIFETIME.as_secs(),
    }))
}

#[derive(Deserialize)]
struct LinkQuery {
    expires: Option<u64>,
    sig: Option<String>,
}

/// What a report may do once it is open: run its own inline scripts and
/// styles, and show inline images and fonts; nothing else. `sandbox`
/// gives it an opaque origin wherever it is opened, so it can't read our
/// storage or call the API as the user; `default-src 'none'` stops it
/// fetching anything from the network.
pub const REPORT_CSP: &str = "sandbox allow-scripts; default-src 'none'; \
     script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
     img-src data: blob:; font-src data:";

#[utoipa::path(
    get,
    path = "/api/run-files/{id}/content",
    tag = "runs",
    params(
        ("id" = Uuid, Path, description = "The run file's id"),
        ("expires" = Option<u64>, Query, description = "From a signed link"),
        ("sig" = Option<String>, Query, description = "From a signed link"),
    ),
    responses(
        (status = 200, description = "The file, served sandboxed", content_type = "application/octet-stream"),
        (status = 401, description = "Neither the development token nor a valid, unexpired link", body = ErrorBody),
        (status = 404, description = "No such file", body = ErrorBody),
    )
)]
async fn content(
    State(state): State<AppState>,
    // `Result<User, _>`: axum hands over the token check's outcome instead
    // of refusing the request, because a signed link is the other way in.
    user: Result<User, ApiError>,
    id: Result<Path<Uuid>, PathRejection>,
    query: Query<LinkQuery>,
) -> Result<Response, ApiError> {
    let Path(id) = id?;
    let signed = match (query.0.expires, query.0.sig) {
        (Some(expires), Some(sig)) => state.link_key.verify(id, &Signature { expires, sig }),
        _ => false,
    };
    if user.is_err() && !signed {
        return Err(ApiError::unauthorized_user());
    }

    let row: Option<(String, String, String)> =
        sqlx::query_as("SELECT digest, media_type, name FROM run_files WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await?;
    let (digest, media_type, name) = row.ok_or_else(|| ApiError::not_found("run file"))?;
    let digest: Digest = digest.parse().map_err(ApiError::internal)?;
    let bytes = state.files.get(&digest).await?.ok_or_else(|| {
        ApiError::internal(format!("run file {id}: {digest} is not in the store"))
    })?;

    let html = media_type.starts_with("text/html");
    let bytes = if html {
        with_storage_shim(bytes)
    } else {
        bytes
    };
    // Only HTML and text are shown in the browser; anything else is a
    // download, never rendered.
    let shown = html || media_type.starts_with("text/plain");
    let disposition = if shown { "inline" } else { "attachment" };
    let headers = [
        (CONTENT_TYPE, media_type),
        (CONTENT_SECURITY_POLICY, REPORT_CSP.to_string()),
        (X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        // The signed link mustn't leak to anything the report links to.
        (REFERRER_POLICY, "no-referrer".to_string()),
        (CACHE_CONTROL, "private, max-age=600".to_string()),
        (
            CONTENT_DISPOSITION,
            format!("{disposition}; filename=\"{}\"", safe_file_name(&name)),
        ),
    ];
    Ok((headers, bytes).into_response())
}

/// An in-memory `localStorage` and `sessionStorage`, and an empty
/// `document.cookie`, put in front of a report's own scripts. A sandboxed
/// document has an opaque origin, so the browser throws on any use of
/// storage or cookies, and reports that keep settings there (MultiQC does)
/// stop at the first throw, stuck on "Loading report". The shim gives them
/// storage that works but is forgotten when the report closes, and stays
/// inside the sandbox. Only what is served
/// changes; the stored file, and its digest, don't.
pub const STORAGE_SHIM: &str = "<script>(function(){function m(){var d={};return{\
getItem:function(k){return Object.prototype.hasOwnProperty.call(d,k)?d[k]:null},\
setItem:function(k,v){d[k]=String(v)},removeItem:function(k){delete d[k]},\
clear:function(){d={}},key:function(i){return Object.keys(d)[i]||null},\
get length(){return Object.keys(d).length}}}\
['localStorage','sessionStorage'].forEach(function(n){try{window[n].length}catch(e){\
Object.defineProperty(window,n,{value:m(),configurable:true})}});\
try{document.cookie}catch(e){var c='';Object.defineProperty(document,'cookie',\
{get:function(){return c},set:function(){},configurable:true})}})();</script>";

/// `bytes` with [`STORAGE_SHIM`] inserted right after the `<head>` tag, so
/// it runs before any of the report's scripts. Not before `<!doctype>`:
/// anything ahead of it switches the browser to quirks mode. A document
/// without a `<head>` tag gets it after the doctype, or at the very start.
fn with_storage_shim(bytes: Vec<u8>) -> Vec<u8> {
    let at = tag_end(&bytes, b"<head")
        .or_else(|| tag_end(&bytes, b"<!doctype"))
        .unwrap_or(0);
    let mut out = Vec::with_capacity(bytes.len() + STORAGE_SHIM.len());
    out.extend_from_slice(&bytes[..at]);
    out.extend_from_slice(STORAGE_SHIM.as_bytes());
    out.extend_from_slice(&bytes[at..]);
    out
}

/// Where the first tag starting with `prefix` (any case) ends: just after
/// its `>`. Only the start of the file is searched: the `<head>` tag comes
/// first, and reports are megabytes.
fn tag_end(bytes: &[u8], prefix: &[u8]) -> Option<usize> {
    let head = &bytes[..bytes.len().min(64 * 1024)];
    let start = head
        .windows(prefix.len())
        .position(|window| window.eq_ignore_ascii_case(prefix))?;
    // `<header>` and `<head-foo>` are other tags.
    let after = head.get(start + prefix.len())?;
    if prefix == b"<head" && !(*after == b'>' || after.is_ascii_whitespace()) {
        return None;
    }
    let close = head[start..].iter().position(|&byte| byte == b'>')?;
    Some(start + close + 1)
}

/// The name for `Content-Disposition`: the agent chose it, so anything
/// that could end the header's quoted string is replaced.
pub(crate) fn safe_file_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_storage_shim_goes_after_the_head_tag() {
        let shimmed = |html: &str| String::from_utf8(with_storage_shim(html.into())).unwrap();
        assert_eq!(
            shimmed("<!doctype html><html><HEAD lang=en><title>x</title></head>"),
            format!("<!doctype html><html><HEAD lang=en>{STORAGE_SHIM}<title>x</title></head>")
        );
        // No head tag: after the doctype, never before it.
        assert_eq!(
            shimmed("<!DOCTYPE html><p>x"),
            format!("<!DOCTYPE html>{STORAGE_SHIM}<p>x")
        );
        assert_eq!(shimmed("<p>x"), format!("{STORAGE_SHIM}<p>x"));
        // `<header>` isn't `<head>`.
        assert_eq!(
            shimmed("<header>x</header>"),
            format!("{STORAGE_SHIM}<header>x</header>")
        );
    }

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

    use axum::http::StatusCode;
    use protocol::digest::digest_bytes;
    use protocol::result::{JobStatus, LogFile};
    use serde_json::json;

    use crate::testing::{self, *};

    /// A FastQC job that succeeded with its HTML report and a log uploaded
    /// and linked. Returns the run and the report's bytes.
    async fn run_with_report(state: &AppState) -> (Uuid, Vec<u8>) {
        let agent = setup(&state.pool).await;
        let (run_id, job) = lease_fastqc_with_report(&state.pool, &agent).await;
        let html = b"<html><script>plot()</script>gut</html>".to_vec();
        let log = b"all fine".to_vec();
        upload(state, &agent, &job, 1, &html).await;
        upload(state, &agent, &job, 1, &log).await;
        let mut result = testing::result(JobStatus::Succeeded);
        result.outputs.push(html_output(&html));
        result.logs.push(LogFile {
            name: "nextflow.log".to_string(),
            size: log.len() as u64,
            digest: digest_bytes(SHA, &log),
        });
        let reply = testing::call(
            state,
            "POST",
            &format!("/api/agent/jobs/{job}/result"),
            Some(&agent.token),
            Some(json!({ "attempt": 1, "result": result })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
        (run_id, html)
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn the_run_lists_its_files_and_a_signed_link_serves_them_sandboxed(pool: PgPool) {
        let state = ui_state(&pool).await;
        let (run_id, html) = run_with_report(&state).await;

        let reply = testing::call(
            &state,
            "GET",
            &format!("/api/runs/{run_id}"),
            Some(DEV_TOKEN),
            None,
        )
        .await;
        let files = &reply.json()["jobs"][0]["files"];
        assert_eq!(files.as_array().unwrap().len(), 2, "{files}");
        let report = &files[0];
        assert_eq!(report["kind"], "report");
        assert_eq!(report["node"], "fastqc_1");
        assert_eq!(report["output"], "html");
        assert_eq!(report["sample"], "gut");
        assert_eq!(report["name"], "gut_1_fastqc.html");
        assert_eq!(report["size"], html.len());
        assert_eq!(files[1]["kind"], "log");
        let id = report["id"].as_str().unwrap();

        let reply = testing::call(
            &state,
            "POST",
            &format!("/api/run-files/{id}/link"),
            Some(DEV_TOKEN),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.json()["expires_in_secs"], 600);
        let url = reply.json()["url"].as_str().unwrap().to_string();
        assert!(url.starts_with(&format!("/api/run-files/{id}/content?expires=")));

        // The link works without the token, as an iframe's request would.
        let reply = testing::call(&state, "GET", &url, None, None).await;
        assert_eq!(reply.status, StatusCode::OK);
        // The report, with the storage shim in front of its scripts.
        assert_eq!(reply.bytes, [STORAGE_SHIM.as_bytes(), &html].concat());
        let header = |name: &str| reply.headers[name].to_str().unwrap().to_string();
        assert_eq!(header("content-type"), "text/html; charset=utf-8");
        assert!(header("content-security-policy").starts_with("sandbox allow-scripts;"));
        assert!(!header("content-security-policy").contains("allow-same-origin"));
        assert_eq!(header("x-content-type-options"), "nosniff");
        assert_eq!(
            header("content-disposition"),
            "inline; filename=\"gut_1_fastqc.html\""
        );

        // The development token works too (the UI fetches logs this way).
        let reply = testing::call(
            &state,
            "GET",
            &format!("/api/run-files/{id}/content"),
            Some(DEV_TOKEN),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn content_needs_the_token_or_a_valid_link(pool: PgPool) {
        let state = ui_state(&pool).await;
        let (run_id, _) = run_with_report(&state).await;
        let id: Uuid = sqlx::query_scalar("SELECT id FROM run_files WHERE run_id = $1 LIMIT 1")
            .bind(run_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        let good = state.link_key.sign(id);
        let other = state.link_key.sign(Uuid::new_v4());

        let content = format!("/api/run-files/{id}/content");
        for query in [
            String::new(),
            format!("?expires={}", good.expires),
            format!("?expires={}&sig={}", good.expires + 1, good.sig),
            // A valid signature, for another file.
            format!("?expires={}&sig={}", other.expires, other.sig),
        ] {
            let reply =
                testing::call(&state, "GET", &format!("{content}{query}"), None, None).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{query}");
        }
        // Links are handed out only with the token.
        let reply = testing::call(
            &state,
            "POST",
            &format!("/api/run-files/{id}/link"),
            None,
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

        let unknown = Uuid::new_v4();
        let reply = testing::call(
            &state,
            "POST",
            &format!("/api/run-files/{unknown}/link"),
            Some(DEV_TOKEN),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
    }
}
