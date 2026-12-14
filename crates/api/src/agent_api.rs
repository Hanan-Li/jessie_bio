//! The `/api/agent/*` endpoints (docs/design/protocol.md, docs/design/api.md): the only part of
//! the API an agent token opens, and the only part an agent can call.
//!
//! ```text
//! POST /api/agent/lease                  LeaseRequest     → LeaseResponse, or 204
//! POST /api/agent/jobs/{id}/heartbeat    HeartbeatRequest → HeartbeatReply, or 409
//! PUT  /api/agent/jobs/{id}/files/{digest}?attempt=N
//!                                        the file's bytes → 204, 409 or 422
//! POST /api/agent/jobs/{id}/result       ResultReport     → 200, or 409
//! GET  /api/agent/blobs/{digest}                          → the blob's bytes, or 404
//! ```
//!
//! Every handler takes an [`Agent`] argument, so axum checks the token
//! before the handler runs; the queue then scopes each call to that
//! agent's own leases and compute environment.

use axum::body::Bytes;
use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, ETAG};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use protocol::digest::{Digest, digest_bytes};
use protocol::lease::{HeartbeatReply, HeartbeatRequest, LeaseRequest, ResultReport};
use protocol::result::REPORT_UPLOAD_LIMIT;
use protocol::version::FormatVersion;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::AppState;
use crate::agents::Agent;
use crate::blobs;
use crate::error::ApiError;
use crate::queue::{self, Completion};
use crate::run_files;

/// The largest result body accepted. axum's default for JSON bodies is
/// 2 MB, and a `JobResult` lists every task (about 200 bytes each), so a
/// run of roughly 10,000 tasks would get `413`, be retried, reaped, and
/// fail after its 3 attempts. 64 MiB fits about 300,000 tasks; reporting
/// tasks incrementally is the longer-term fix (DESIGN.md §12).
pub const RESULT_BODY_LIMIT: usize = 64 * 1024 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/agent/lease", post(lease))
        .route("/api/agent/jobs/{id}/heartbeat", post(heartbeat))
        // `.layer` on the handler raises the limit for this route only;
        // every other route keeps the 2 MB default.
        .route(
            "/api/agent/jobs/{id}/result",
            post(result).layer(DefaultBodyLimit::max(RESULT_BODY_LIMIT)),
        )
        .route(
            "/api/agent/jobs/{id}/files/{digest}",
            put(upload).layer(DefaultBodyLimit::max(UPLOAD_BODY_LIMIT)),
        )
        .route("/api/agent/blobs/{digest}", get(blob))
}

/// The largest file an agent may upload: a little over the agent's own cap
/// (`REPORT_UPLOAD_LIMIT`), which is the real limit; this one protects the
/// server from a client that ignores it.
pub const UPLOAD_BODY_LIMIT: usize = REPORT_UPLOAD_LIMIT as usize;

#[derive(Deserialize)]
struct UploadQuery {
    attempt: u32,
}

/// Upload a report or log, before the result names it
/// (docs/design/reports.md §2). Scoped to the lease like a heartbeat;
/// the body must hash to the digest in the path, so a truncated or
/// corrupted upload is never stored. Idempotent: a retry is harmless.
async fn upload(
    State(state): State<AppState>,
    agent: Agent,
    path: Result<Path<(Uuid, String)>, PathRejection>,
    query: Result<Query<UploadQuery>, QueryRejection>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let Path((job_id, digest)) = path?;
    let Query(UploadQuery { attempt }) = query.map_err(|rejection| {
        ApiError::client(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            rejection.body_text(),
        )
    })?;
    let digest: Digest = digest
        .parse()
        .map_err(|error| ApiError::client(StatusCode::BAD_REQUEST, "invalid_request", error))?;
    if !run_files::holds_lease(&state.pool, &agent, job_id, attempt).await? {
        return Err(lease_lost());
    }
    // Hash with the algorithm the digest names. `body` is `Bytes`, a
    // reference-counted buffer: borrowing it as `&[u8]` copies nothing.
    let actual = digest_bytes(digest.algorithm(), &body);
    if actual != digest {
        return Err(ApiError::client(
            StatusCode::UNPROCESSABLE_ENTITY,
            "digest_mismatch",
            format!("the body hashes to {actual}, not {digest}: upload it again"),
        ));
    }
    state.files.put(&digest, &body).await?;
    run_files::record_upload(
        &state.pool,
        job_id,
        attempt,
        &digest.to_string(),
        body.len() as u64,
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

fn lease_lost() -> ApiError {
    ApiError::client(
        StatusCode::CONFLICT,
        "lease_lost",
        "this agent no longer holds this attempt of the job (its lease expired, \
         or a newer attempt holds it): stop the job and discard its work",
    )
}

/// Poll for work.
async fn lease(
    State(state): State<AppState>,
    agent: Agent,
    body: Result<Json<LeaseRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(request) = body?;
    match queue::acquire(&state.pool, &agent, &request.agent_version).await? {
        Some(lease) => Ok(Json(lease).into_response()),
        // Nothing to do: the agent waits and polls again.
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

async fn heartbeat(
    State(state): State<AppState>,
    agent: Agent,
    id: Result<Path<Uuid>, PathRejection>,
    body: Result<Json<HeartbeatRequest>, JsonRejection>,
) -> Result<Json<HeartbeatReply>, ApiError> {
    let Path(job_id) = id?;
    let Json(request) = body?;
    let action = queue::heartbeat(
        &state.pool,
        &agent,
        job_id,
        request.attempt,
        request.progress.as_deref(),
    )
    .await?
    .ok_or_else(lease_lost)?;
    Ok(Json(HeartbeatReply {
        format_version: FormatVersion::current(),
        action,
    }))
}

#[derive(Serialize)]
struct ResultAccepted {
    /// The job's state after the result, for logs. Agents don't act on it.
    job_state: String,
}

async fn result(
    State(state): State<AppState>,
    agent: Agent,
    id: Result<Path<Uuid>, PathRejection>,
    body: Result<Json<ResultReport>, JsonRejection>,
) -> Result<Json<ResultAccepted>, ApiError> {
    let Path(job_id) = id?;
    let Json(report) = body?;
    match queue::complete(&state.pool, &agent, job_id, report.attempt, &report.result).await? {
        Completion::Recorded(job_state) | Completion::AlreadyRecorded(job_state) => {
            Ok(Json(ResultAccepted {
                job_state: job_state.to_string(),
            }))
        }
        Completion::Stale => Err(lease_lost()),
    }
}

/// A project file, by digest. Blobs never change, so the response may be
/// cached forever; `private` because it is only for this agent's
/// environment, so a shared proxy mustn't hand it to anyone else.
async fn blob(
    State(state): State<AppState>,
    agent: Agent,
    digest: Result<Path<String>, PathRejection>,
) -> Result<Response, ApiError> {
    let Path(digest) = digest?;
    // Parse before querying: a malformed digest can't name any blob.
    let digest: Digest = digest.parse().map_err(|_| ApiError::not_found("blob"))?;
    let digest = digest.to_string();
    let bytes = blobs::fetch_for_env(&state.pool, &agent.compute_env, &digest)
        .await?
        .ok_or_else(|| ApiError::not_found("blob"))?;
    Ok((
        [
            (CONTENT_TYPE, "application/octet-stream".to_string()),
            (
                CACHE_CONTROL,
                "private, max-age=31536000, immutable".to_string(),
            ),
            (ETAG, format!("\"{digest}\"")),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use axum::http::{StatusCode, header};
    use protocol::blob::{BlobRef, Tree};
    use protocol::digest::digest_bytes;
    use protocol::job::JobOutput;
    use protocol::lease::LeaseResponse;
    use protocol::result::{JobStatus, LogFile, OutputFile, OutputResult, TaskRecord, TaskStatus};
    use protocol::types::{Cardinality, SemanticType};
    use serde_json::{Value, json};
    use sqlx::PgPool;
    use uuid::Uuid;

    use crate::AppState;
    use crate::testing::{self, *};

    /// Agent-endpoint calls need no node library or development token.
    async fn call(
        pool: &PgPool,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> Reply {
        let state: AppState = bare_state(pool);
        testing::call(&state, method, uri, token, body).await
    }

    fn poll() -> Option<Value> {
        Some(json!({ "agent_version": "0.1.0" }))
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn agent_endpoints_need_an_agent_token(pool: PgPool) {
        setup(&pool).await;
        for token in [None, Some("jat_not_a_real_token"), Some("dev-user-token")] {
            let reply = call(&pool, "POST", "/api/agent/lease", token, poll()).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
            assert_eq!(reply.json()["error"]["code"], "unauthorized");
        }
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn nothing_to_do_is_204(pool: PgPool) {
        let agent = setup(&pool).await;
        let reply = call(
            &pool,
            "POST",
            "/api/agent/lease",
            Some(&agent.token),
            poll(),
        )
        .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        assert!(reply.bytes.is_empty());
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn lease_heartbeat_result_over_http(pool: PgPool) {
        let agent = setup(&pool).await;
        let run_id = launch_fastqc_multiqc(&pool).await;
        let token = Some(agent.token.as_str());

        let reply = call(&pool, "POST", "/api/agent/lease", token, poll()).await;
        assert_eq!(reply.status, StatusCode::OK);
        let lease: LeaseResponse = serde_json::from_slice(&reply.bytes).unwrap();
        let job = lease.lease.job_id.clone();

        let beat = format!("/api/agent/jobs/{job}/heartbeat");
        let reply = call(
            &pool,
            "POST",
            &beat,
            token,
            Some(json!({ "attempt": 1, "progress": "starting" })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            reply.json(),
            json!({ "format_version": 1, "action": "continue" })
        );

        // A stale attempt is told its lease is gone.
        let reply = call(&pool, "POST", &beat, token, Some(json!({ "attempt": 7 }))).await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
        assert_eq!(reply.json()["error"]["code"], "lease_lost");

        let report = json!({ "attempt": 1, "result": fastqc_succeeded("fastqc_1__zip") });
        let done = format!("/api/agent/jobs/{job}/result");
        let reply = call(&pool, "POST", &done, token, Some(report.clone())).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.json(), json!({ "job_state": "succeeded" }));
        // Sent again (a lost reply): still 200.
        assert_eq!(
            call(&pool, "POST", &done, token, Some(report)).await.status,
            StatusCode::OK
        );

        assert_eq!(job_state(&pool, run_id, 1).await, "queued");
    }

    /// A result with a task per Nextflow task can pass axum's 2 MB default
    /// body limit; the result route takes it, other routes still don't.
    #[sqlx::test(migrations = "./migrations")]
    async fn large_results_are_accepted(pool: PgPool) {
        let agent = setup(&pool).await;
        launch_fastqc_multiqc(&pool).await;
        let token = Some(agent.token.as_str());
        let reply = call(&pool, "POST", "/api/agent/lease", token, poll()).await;
        let lease: LeaseResponse = serde_json::from_slice(&reply.bytes).unwrap();
        let job = lease.lease.job_id;

        let mut result = fastqc_succeeded("fastqc_1__zip");
        result.tasks = (0..20_000)
            .map(|i| TaskRecord {
                task_id: i,
                hash: format!("{:02x}/{:06x}", i % 256, i),
                name: format!("FASTQC_fastqc_1 (sample_{i})"),
                process: "FASTQC_fastqc_1".to_string(),
                tag: Some(format!("sample_{i}")),
                status: TaskStatus::Completed,
                exit_code: Some(0),
                duration_ms: Some(12_345),
                realtime_ms: Some(10_000),
            })
            .collect();
        let report = json!({ "attempt": 1, "result": result });
        let size = report.to_string().len();
        assert!(size > 2 * 1024 * 1024, "only {size} bytes");

        let reply = call(
            &pool,
            "POST",
            &format!("/api/agent/jobs/{job}/result"),
            token,
            Some(report.clone()),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());
        assert_eq!(reply.json(), json!({ "job_state": "succeeded" }));

        // The raised limit is for results only.
        let reply = call(&pool, "POST", "/api/agent/lease", token, Some(report)).await;
        assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn another_agent_cannot_touch_the_job(pool: PgPool) {
        let agent = setup(&pool).await;
        let other = create_agent(&pool, ENV, "other").await;
        launch_fastqc_multiqc(&pool).await;
        let reply = call(
            &pool,
            "POST",
            "/api/agent/lease",
            Some(&agent.token),
            poll(),
        )
        .await;
        let lease: LeaseResponse = serde_json::from_slice(&reply.bytes).unwrap();
        let job = lease.lease.job_id;

        let body = json!({ "attempt": 1, "result": result(JobStatus::Succeeded) });
        let reply = call(
            &pool,
            "POST",
            &format!("/api/agent/jobs/{job}/result"),
            Some(&other.token),
            Some(body),
        )
        .await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
        let reply = call(
            &pool,
            "POST",
            &format!("/api/agent/jobs/{job}/heartbeat"),
            Some(&other.token),
            Some(json!({ "attempt": 1 })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn bad_requests_use_the_error_shape(pool: PgPool) {
        let agent = setup(&pool).await;
        let token = Some(agent.token.as_str());

        // A newer agent protocol than this server knows.
        let reply = call(
            &pool,
            "POST",
            "/api/agent/lease",
            token,
            Some(json!({ "format_version": 2, "agent_version": "9.0" })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.json()["error"]["code"], "invalid_request");
        assert!(
            reply.json()["error"]["message"]
                .as_str()
                .unwrap()
                .contains("upgrade")
        );

        let reply = call(
            &pool,
            "POST",
            "/api/agent/jobs/not-a-uuid/heartbeat",
            token,
            Some(json!({ "attempt": 1 })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(reply.json()["error"]["code"], "invalid_request");
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn blobs_are_served_verified_and_only_to_their_environment(pool: PgPool) {
        let agent = setup(&pool).await;
        create_env(&pool, "hpc").await;
        let outsider = create_agent(&pool, "hpc", "hpc-1").await;
        launch_fastqc_multiqc(&pool).await;
        let reply = call(
            &pool,
            "POST",
            "/api/agent/lease",
            Some(&agent.token),
            poll(),
        )
        .await;
        let lease: LeaseResponse = serde_json::from_slice(&reply.bytes).unwrap();

        // The tree, then a file it lists, each checked against its digest
        // the way the agent will.
        let tree_uri = format!("/api/agent/blobs/{}", lease.project.digest);
        let reply = call(&pool, "GET", &tree_uri, Some(&agent.token), None).await;
        assert_eq!(reply.status, StatusCode::OK);
        lease.project.verify(&reply.bytes).unwrap();
        assert_eq!(
            reply.headers[header::CACHE_CONTROL],
            "private, max-age=31536000, immutable"
        );
        assert_eq!(
            reply.headers[header::ETAG],
            format!("\"{}\"", lease.project.digest)
        );

        let tree = Tree::from_blob_bytes(&reply.bytes).unwrap();
        let file: &BlobRef = &tree.files["main.nf"];
        let reply = call(
            &pool,
            "GET",
            &format!("/api/agent/blobs/{}", file.digest),
            Some(&agent.token),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        file.verify(&reply.bytes).unwrap();

        // An agent of another environment can't read it, even knowing the
        // digest; nor can anyone fetch a blob no job uses (the node
        // library's modules) or a malformed digest.
        let reply = call(&pool, "GET", &tree_uri, Some(&outsider.token), None).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
        assert_eq!(reply.json()["error"]["code"], "not_found");
        let unused = BlobRef::of(SHA, b"not used by any job");
        let reply = call(
            &pool,
            "GET",
            &format!("/api/agent/blobs/{}", unused.digest),
            Some(&agent.token),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
        let reply = call(
            &pool,
            "GET",
            "/api/agent/blobs/sha256:nothex",
            Some(&agent.token),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
    }

    /// A FastQC job whose interface also has the `html` report output, as
    /// the real FastQC spec does. Returns the run and the lease's job id.
    async fn lease_fastqc_with_report(pool: &PgPool, agent: &TestAgent) -> (Uuid, String) {
        let tree = store_project(pool, "fastqc").await;
        let mut job = fastqc_job(&tree);
        job.interface.outputs.push(JobOutput {
            name: "fastqc_1__html".to_string(),
            node: "fastqc_1".to_string(),
            port: "html".to_string(),
            cardinality: Cardinality::PerSample,
            ty: SemanticType::HtmlReport,
        });
        let run_id = launch(pool, vec![job]).await;
        let reply = call(pool, "POST", "/api/agent/lease", Some(&agent.token), poll()).await;
        let lease: LeaseResponse = serde_json::from_slice(&reply.bytes).unwrap();
        (run_id, lease.lease.job_id)
    }

    /// The `fastqc_1__html` output, one report for `gut` with these bytes.
    fn html_output(bytes: &[u8]) -> OutputResult {
        OutputResult {
            name: "fastqc_1__html".to_string(),
            cardinality: Cardinality::PerSample,
            ty: SemanticType::HtmlReport,
            manifest: "outputs/fastqc_1__html.csv".to_string(),
            files: vec![OutputFile {
                sample: Some("gut".to_string()),
                path: "/runs/r1/results/fastqc_1__html/gut/gut_1_fastqc.html".to_string(),
                size: bytes.len() as u64,
                digest: digest_bytes(SHA, bytes),
            }],
        }
    }

    async fn upload(
        state: &AppState,
        agent: &TestAgent,
        job: &str,
        attempt: u32,
        bytes: &[u8],
    ) -> Reply {
        let digest = digest_bytes(SHA, bytes);
        call_bytes(
            state,
            "PUT",
            &format!("/api/agent/jobs/{job}/files/{digest}?attempt={attempt}"),
            Some(&agent.token),
            bytes.to_vec(),
        )
        .await
    }

    async fn run_files(
        pool: &PgPool,
        run_id: Uuid,
    ) -> Vec<(String, Option<String>, Option<String>, String, String)> {
        sqlx::query_as(
            "SELECT kind, node, sample, name, media_type FROM run_files
             WHERE run_id = $1 ORDER BY kind DESC, name",
        )
        .bind(run_id)
        .fetch_all(pool)
        .await
        .unwrap()
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn uploaded_reports_and_logs_are_stored_and_linked_to_the_run(pool: PgPool) {
        let agent = setup(&pool).await;
        let state = bare_state(&pool);
        let (run_id, job) = lease_fastqc_with_report(&pool, &agent).await;
        let html = b"<html>gut</html>";
        let log = b"ERROR ~ boom";

        assert_eq!(
            upload(&state, &agent, &job, 1, html).await.status,
            StatusCode::NO_CONTENT
        );
        // A retry of the same upload is harmless.
        assert_eq!(
            upload(&state, &agent, &job, 1, html).await.status,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            upload(&state, &agent, &job, 1, log).await.status,
            StatusCode::NO_CONTENT
        );
        assert_eq!(
            state
                .files
                .get(&digest_bytes(SHA, html))
                .await
                .unwrap()
                .as_deref(),
            Some(&html[..])
        );

        let mut result = fastqc_succeeded("fastqc_1__zip");
        result.outputs.push(html_output(html));
        result.logs = vec![LogFile {
            name: "nextflow.log".to_string(),
            size: log.len() as u64,
            digest: digest_bytes(SHA, log),
        }];
        let reply = testing::call(
            &state,
            "POST",
            &format!("/api/agent/jobs/{job}/result"),
            Some(&agent.token),
            Some(json!({ "attempt": 1, "result": result })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());

        // The report, with its step and sample; the log. The zip output
        // isn't a report, so it isn't linked even though it has a digest.
        assert_eq!(
            run_files(&pool, run_id).await,
            vec![
                (
                    "report".to_string(),
                    Some("fastqc_1".to_string()),
                    Some("gut".to_string()),
                    "gut_1_fastqc.html".to_string(),
                    "text/html; charset=utf-8".to_string(),
                ),
                (
                    "log".to_string(),
                    None,
                    None,
                    "nextflow.log".to_string(),
                    "text/plain; charset=utf-8".to_string(),
                ),
            ]
        );
    }

    /// A report the agent couldn't upload (too large, or the upload failed)
    /// is skipped; the result is still accepted.
    #[sqlx::test(migrations = "./migrations")]
    async fn a_report_that_was_not_uploaded_is_not_linked(pool: PgPool) {
        let agent = setup(&pool).await;
        let state = bare_state(&pool);
        let (run_id, job) = lease_fastqc_with_report(&pool, &agent).await;
        // Something else was uploaded, so this isn't "no uploads at all".
        assert_eq!(
            upload(&state, &agent, &job, 1, b"other").await.status,
            StatusCode::NO_CONTENT
        );

        let mut result = fastqc_succeeded("fastqc_1__zip");
        result
            .outputs
            .push(html_output(b"<html>never uploaded</html>"));
        let reply = testing::call(
            &state,
            "POST",
            &format!("/api/agent/jobs/{job}/result"),
            Some(&agent.token),
            Some(json!({ "attempt": 1, "result": result })),
        )
        .await;
        assert_eq!(reply.json(), json!({ "job_state": "succeeded" }));
        assert!(run_files(&pool, run_id).await.is_empty());
    }

    /// An upload must hash to its digest, and only the lease holder's
    /// current attempt may upload.
    #[sqlx::test(migrations = "./migrations")]
    async fn uploads_are_verified_and_scoped_to_the_lease(pool: PgPool) {
        let agent = setup(&pool).await;
        let other = create_agent(&pool, ENV, "other").await;
        let state = bare_state(&pool);
        let (_, job) = lease_fastqc_with_report(&pool, &agent).await;

        // Bytes that don't match the digest in the path.
        let digest = digest_bytes(SHA, b"what was promised");
        let reply = call_bytes(
            &state,
            "PUT",
            &format!("/api/agent/jobs/{job}/files/{digest}?attempt=1"),
            Some(&agent.token),
            b"what arrived".to_vec(),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.json()["error"]["code"], "digest_mismatch");
        assert_eq!(state.files.get(&digest).await.unwrap(), None);

        // Another agent, and a stale attempt.
        let reply = upload(&state, &other, &job, 1, b"x").await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
        assert_eq!(reply.json()["error"]["code"], "lease_lost");
        assert_eq!(
            upload(&state, &agent, &job, 2, b"x").await.status,
            StatusCode::CONFLICT
        );

        // A missing attempt, and a malformed digest.
        let reply = call_bytes(
            &state,
            "PUT",
            &format!("/api/agent/jobs/{job}/files/{digest}"),
            Some(&agent.token),
            b"x".to_vec(),
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(reply.json()["error"]["code"], "invalid_request");
        let reply = call_bytes(
            &state,
            "PUT",
            &format!("/api/agent/jobs/{job}/files/sha256:nothex?attempt=1"),
            Some(&agent.token),
            b"x".to_vec(),
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);

        // Nothing was recorded for any of them.
        let uploads: i64 = sqlx::query_scalar("SELECT count(*) FROM job_uploads")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(uploads, 0);
    }

    /// A result can only link files uploaded for its own job and attempt:
    /// naming a digest someone else uploaded links nothing.
    #[sqlx::test(migrations = "./migrations")]
    async fn a_result_cannot_link_files_uploaded_by_another_job(pool: PgPool) {
        let agent = setup(&pool).await;
        let state = bare_state(&pool);
        let html = b"<html>another project's report</html>";
        // Stored by some other job: the bytes are in the store.
        state
            .files
            .put(&digest_bytes(SHA, html), html)
            .await
            .unwrap();

        let (run_id, job) = lease_fastqc_with_report(&pool, &agent).await;
        assert_eq!(
            upload(&state, &agent, &job, 1, b"own").await.status,
            StatusCode::NO_CONTENT
        );
        let mut result = fastqc_succeeded("fastqc_1__zip");
        result.outputs.push(html_output(html));
        testing::call(
            &state,
            "POST",
            &format!("/api/agent/jobs/{job}/result"),
            Some(&agent.token),
            Some(json!({ "attempt": 1, "result": result })),
        )
        .await;
        assert!(run_files(&pool, run_id).await.is_empty());
    }
}
