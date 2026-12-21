//! Inventory requests (docs/design/samplesheets.md §3, §4): the
//! samplesheet builder asks an agent to browse or scan a folder on its
//! machine, and the files a scan finds become FileRecords.
//!
//! ```text
//! UI (development token)
//! POST /api/inventories                      NewInventory → 201 { inventory_id }
//! GET  /api/inventories/{id}                              → 200 InventoryView
//!
//! agent (agent token), with the job lease's rules (docs/design/protocol.md §1)
//! POST /api/agent/inventory/lease            InventoryLeaseRequest → InventoryLease, or 204
//! POST /api/agent/inventory/{id}/heartbeat   InventoryHeartbeat    → 204, or 409
//! POST /api/agent/inventory/{id}/result      InventoryResult       → 200, 409 or 422
//! ```
//!
//! A small queue of its own rather than a kind of job: an agent runs one
//! job at a time, possibly for hours, and a scientist clicking through
//! folders can't wait for it. The agent polls this queue every couple of
//! seconds, beside its job loop. All its SQL is here; nothing else writes
//! the `inventories` table.

use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use protocol::digest::HashAlgorithm;
use protocol::inventory::{
    InventoryHeartbeat, InventoryKind, InventoryLease, InventoryLeaseRequest, InventoryOutcome,
    InventoryResult, Listing, SCAN_MAX_FILES, Scan, is_fastq,
};
use protocol::version::FormatVersion;
use serde::{Deserialize, Serialize};
use sqlx::types::Json as JsonColumn;
use sqlx::{PgPool, Postgres, Transaction};
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::agents::Agent;
use crate::error::{ApiError, ErrorBody};
use crate::queue::{HEARTBEAT_EVERY_SECS, LEASE_SECS};
use crate::samplesheet;
use crate::users::User;

/// Two tries: a browse or scan is cheap to ask for again, and a person is
/// watching, so a third silent retry would only make them wait longer.
pub const MAX_ATTEMPTS: i32 = 2;
/// How long a request may wait to be leased before it fails. The agent
/// polls every 2 s, so a running agent picks one up almost at once; these
/// leave room for a busy machine. A scan gets longer, as it is the step a
/// scientist most wants to survive a hiccup.
pub const BROWSE_START_SECS: i32 = 30;
pub const SCAN_START_SECS: i32 = 120;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/inventories", post(create_inventory))
        .route("/api/inventories/{id}", get(inventory))
        .route("/api/agent/inventory/lease", post(lease))
        .route("/api/agent/inventory/{id}/heartbeat", post(heartbeat))
        .route("/api/agent/inventory/{id}/result", post(result))
}

/// The UI endpoints' part of the OpenAPI description (`crate::openapi`).
/// The agent endpoints are left out, as in `agent_api`: the agent shares
/// the `protocol` types directly.
#[derive(OpenApi)]
#[openapi(paths(create_inventory, inventory))]
pub(crate) struct Docs;

fn start_secs(kind: InventoryKind) -> i32 {
    match kind {
        InventoryKind::Browse => BROWSE_START_SECS,
        InventoryKind::Scan => SCAN_START_SECS,
    }
}

// ---------------------------------------------------------------------------
// The UI endpoints

#[derive(Debug, Deserialize, ToSchema)]
struct NewInventory {
    agent_id: Uuid,
    kind: KindView,
    /// One of the agent's `data_roots` (`GET /api/compute-envs`).
    root: String,
    /// A folder inside `root`, relative to it, `/`-separated; empty for the
    /// root itself.
    #[serde(default)]
    path: String,
}

/// `InventoryKind` for the OpenAPI description: the protocol crate knows
/// nothing about utoipa, so the API has its own copy and converts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = InventoryKind)]
enum KindView {
    Browse,
    Scan,
}

impl From<KindView> for InventoryKind {
    fn from(kind: KindView) -> InventoryKind {
        match kind {
            KindView::Browse => InventoryKind::Browse,
            KindView::Scan => InventoryKind::Scan,
        }
    }
}

impl From<InventoryKind> for KindView {
    fn from(kind: InventoryKind) -> KindView {
        match kind {
            InventoryKind::Browse => KindView::Browse,
            InventoryKind::Scan => KindView::Scan,
        }
    }
}

#[derive(Serialize, ToSchema)]
#[schema(as = InventoryCreated)]
struct Created {
    inventory_id: Uuid,
}

/// Ask an agent to browse or scan a folder. The answer comes later: poll
/// `GET /api/inventories/{id}`.
#[utoipa::path(
    post,
    path = "/api/inventories",
    tag = "datasets",
    request_body = NewInventory,
    responses(
        (status = 201, body = Created),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 409, description = "`agent_cannot_browse`: the agent has never polled for inventory work (it is too old, or has never connected)", body = ErrorBody),
        (status = 422, description = "`invalid_inventory`: an unknown agent, a root that isn't one of its data roots, or a path that leaves the root", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn create_inventory(
    State(state): State<AppState>,
    _user: User,
    body: Result<Json<NewInventory>, JsonRejection>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let Json(request) = body?;
    // `Option<Option<…>>`: the outer `None` is "no such agent", the inner
    // one "an agent that has never reported its data roots".
    let roots: Option<Option<Vec<String>>> =
        sqlx::query_scalar("SELECT data_roots FROM agents WHERE id = $1")
            .bind(request.agent_id)
            .fetch_optional(&state.pool)
            .await?;
    let roots = match roots {
        None => {
            return Err(invalid(vec![format!(
                "agent {} does not exist",
                request.agent_id
            )]));
        }
        Some(None) => {
            return Err(ApiError::client(
                StatusCode::CONFLICT,
                "agent_cannot_browse",
                "this agent has never asked for inventory work: it may be older than the \
                 samplesheet builder, or it has never connected. Upgrade or start it, then try again",
            ));
        }
        Some(Some(roots)) => roots,
    };

    let mut problems = Vec::new();
    if !roots.contains(&request.root) {
        problems.push(format!(
            "{} is not one of this agent's data roots ({})",
            request.root,
            roots.join(", ")
        ));
    }
    if let Err(problem) = check_relative(&request.path) {
        problems.push(problem);
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }

    let kind = InventoryKind::from(request.kind);
    let inventory_id: Uuid = sqlx::query_scalar(
        "INSERT INTO inventories (agent_id, kind, root, path, start_by)
         VALUES ($1, $2, $3, $4, now() + $5 * interval '1 second') RETURNING id",
    )
    .bind(request.agent_id)
    .bind(kind.as_str())
    .bind(&request.root)
    .bind(&request.path)
    .bind(start_secs(kind))
    .fetch_one(&state.pool)
    .await?;
    Ok((StatusCode::CREATED, Json(Created { inventory_id })))
}

fn invalid(problems: Vec<String>) -> ApiError {
    let count = problems.len();
    ApiError::unprocessable(
        "invalid_inventory",
        format!(
            "the request has {count} problem{}",
            if count == 1 { "" } else { "s" }
        ),
        problems.into(),
    )
}

/// A path relative to a data root that stays inside it, by its text. The
/// agent checks again after resolving symbolic links (samplesheets.md §2);
/// this catches the obvious cases early, with a clear message.
///
/// Split by hand rather than with `std::path::Path::components`, which
/// quietly drops `.` parts and repeated slashes: here those are refused.
fn check_relative(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Ok(());
    }
    if path.len() > 1024 || path.contains('\0') || path.contains('\\') {
        return Err(format!("`{path}` is not a folder path"));
    }
    let plain = path
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..");
    if !plain {
        return Err(format!(
            "`{path}` must be a folder inside the data root: relative, \
             without `.`, `..` or empty parts"
        ));
    }
    Ok(())
}

/// What the UI polls while the agent works, and then shows.
#[derive(Debug, Serialize, ToSchema)]
struct InventoryView {
    id: Uuid,
    agent_id: Uuid,
    kind: KindView,
    root: String,
    path: String,
    state: InventoryState,
    /// From the agent's heartbeats, e.g. "hashing 14 of 48 files".
    progress: Option<String>,
    /// Why it failed, for the scientist.
    error: Option<String>,
    created_at: String,
    finished_at: Option<String>,
    /// A finished browse.
    listing: Option<ListingView>,
    /// A finished scan.
    scan: Option<ScanView>,
}

/// Where a request is. `queued` and `leased` both read "working" in the
/// UI; the difference is whether the agent has picked it up yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum InventoryState {
    Queued,
    Leased,
    Done,
    Failed,
}

impl TryFrom<String> for InventoryState {
    type Error = anyhow::Error;

    fn try_from(text: String) -> anyhow::Result<InventoryState> {
        match text.as_str() {
            "queued" => Ok(InventoryState::Queued),
            "leased" => Ok(InventoryState::Leased),
            "done" => Ok(InventoryState::Done),
            "failed" => Ok(InventoryState::Failed),
            other => anyhow::bail!("unknown inventory state `{other}`"),
        }
    }
}

/// One folder's contents (protocol's `Listing`, described for OpenAPI).
#[derive(Debug, Serialize, Deserialize, ToSchema)]
struct ListingView {
    /// Names, sorted.
    folders: Vec<String>,
    /// FASTQ files only, sorted by name.
    files: Vec<ListedFileView>,
    /// The folder had more entries than an agent lists; some are missing.
    truncated: bool,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
struct ListedFileView {
    name: String,
    size: u64,
}

#[derive(Debug, Serialize, ToSchema)]
struct ScanView {
    /// In the order the agent found them.
    files: Vec<FileView>,
    /// The scan stopped early (too many files, or folders too deep).
    truncated: bool,
    /// Samples suggested from the file names (`samplesheet::propose`):
    /// where the samplesheet builder's grid starts.
    proposed: ProposedView,
}

#[derive(Debug, Serialize, ToSchema)]
struct ProposedView {
    /// In name order; each with one file (single-end) or two (R1, R2).
    samples: Vec<ProposedSampleView>,
    /// Files in no sample: in a paired scan, those without a mate.
    left_out: Vec<Uuid>,
    /// Why files were left out or samples renamed.
    warnings: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
struct ProposedSampleView {
    sample: String,
    file_ids: Vec<Uuid>,
}

fn proposed_view(files: &[FileView]) -> ProposedView {
    let found: Vec<samplesheet::Found> = files
        .iter()
        .map(|file| samplesheet::Found {
            file_id: file.file_id,
            path: file.path.clone(),
        })
        .collect();
    let proposal = samplesheet::propose(&found);
    ProposedView {
        samples: proposal
            .samples
            .into_iter()
            .map(|sample| ProposedSampleView {
                sample: sample.sample,
                file_ids: sample.files,
            })
            .collect(),
        left_out: proposal.left_out,
        warnings: proposal.warnings,
    }
}

/// A FileRecord: a file an agent found and hashed. Datasets made in the
/// samplesheet builder point at these by id.
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
#[schema(as = ScannedFileView)]
struct FileView {
    file_id: Uuid,
    /// Absolute, on the agent's machine.
    path: String,
    size: i64,
    digest: String,
}

/// What a finished request stored in `result`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Stored {
    Listing(ListingView),
    Scan { truncated: bool },
}

#[utoipa::path(
    get,
    path = "/api/inventories/{id}",
    tag = "datasets",
    params(("id" = Uuid, Path, description = "The inventory request")),
    responses(
        (status = 200, body = InventoryView),
        (status = 404, description = "No such request", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn inventory(
    State(state): State<AppState>,
    _user: User,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<InventoryView>, ApiError> {
    let Path(id) = id?;
    type Row = (
        Uuid,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        Option<JsonColumn<Stored>>,
    );
    let row: Option<Row> = sqlx::query_as(concat!(
        "SELECT agent_id, kind, root, path, state, progress, error, ",
        rfc3339!("created_at"),
        ", ",
        rfc3339!("finished_at"),
        ", result FROM inventories WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(&state.pool)
    .await?;
    let Some((
        agent_id,
        kind,
        root,
        path,
        db_state,
        progress,
        error,
        created_at,
        finished_at,
        stored,
    )) = row
    else {
        return Err(ApiError::not_found("inventory request"));
    };
    let kind: InventoryKind = kind.parse().map_err(ApiError::internal)?;
    let db_state = InventoryState::try_from(db_state).map_err(ApiError::internal)?;

    let mut listing = None;
    let mut scan = None;
    match stored.map(|column| column.0) {
        Some(Stored::Listing(view)) => listing = Some(view),
        Some(Stored::Scan { truncated }) => {
            let files: Vec<FileView> = sqlx::query_as(
                "SELECT f.id AS file_id, f.path, f.size, f.digest
                 FROM inventory_files i JOIN files f ON f.id = i.file_id
                 WHERE i.inventory_id = $1 ORDER BY i.position",
            )
            .bind(id)
            .fetch_all(&state.pool)
            .await?;
            let proposed = proposed_view(&files);
            scan = Some(ScanView {
                files,
                truncated,
                proposed,
            });
        }
        None => {}
    }

    Ok(Json(InventoryView {
        id,
        agent_id,
        kind: kind.into(),
        root,
        path,
        state: db_state,
        progress,
        error,
        created_at,
        finished_at,
        listing,
        scan,
    }))
}

// ---------------------------------------------------------------------------
// The agent endpoints

fn lease_lost() -> ApiError {
    ApiError::client(
        StatusCode::CONFLICT,
        "lease_lost",
        "this agent no longer holds this attempt of the inventory request: drop it",
    )
}

/// Poll for inventory work, reporting the agent's data roots.
async fn lease(
    State(state): State<AppState>,
    agent: Agent,
    body: Result<Json<InventoryLeaseRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(request) = body?;
    match acquire(&state.pool, &agent, &request).await? {
        Some(lease) => Ok(Json(lease).into_response()),
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

async fn heartbeat(
    State(state): State<AppState>,
    agent: Agent,
    id: Result<Path<Uuid>, PathRejection>,
    body: Result<Json<InventoryHeartbeat>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Path(id) = id?;
    let Json(beat) = body?;
    let renewed = sqlx::query(
        "UPDATE inventories SET lease_expires_at = now() + $4 * interval '1 second', progress = $5
         WHERE id = $1 AND attempt = $2 AND agent_id = $3 AND state = 'leased'",
    )
    .bind(id)
    .bind(i32::try_from(beat.attempt).map_err(anyhow::Error::from)?)
    .bind(agent.id)
    .bind(LEASE_SECS)
    .bind(beat.progress.as_deref())
    .execute(&state.pool)
    .await?
    .rows_affected();
    if renewed == 1 {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(lease_lost())
    }
}

#[derive(Serialize)]
struct ResultAccepted {
    /// `done` or `failed`, for logs.
    state: &'static str,
}

async fn result(
    State(state): State<AppState>,
    agent: Agent,
    id: Result<Path<Uuid>, PathRejection>,
    body: Result<Json<InventoryResult>, JsonRejection>,
) -> Result<Json<ResultAccepted>, ApiError> {
    let Path(id) = id?;
    let Json(report) = body?;
    match complete(&state.pool, &agent, id, report.attempt, &report.outcome).await? {
        Completion::Recorded(state) => Ok(Json(ResultAccepted { state })),
        Completion::Stale => Err(lease_lost()),
        Completion::Invalid(problems) => Err(ApiError::unprocessable(
            "invalid_result",
            "the inventory result doesn't fit the request; it was recorded as failed",
            problems.into(),
        )),
    }
}

// ---------------------------------------------------------------------------
// The queue

/// Record the agent's data roots, then claim its oldest queued request
/// still within its start deadline. The same `SKIP LOCKED` claim as jobs
/// (`queue::acquire`), so two copies of an agent never get the same one.
pub async fn acquire(
    pool: &PgPool,
    agent: &Agent,
    request: &InventoryLeaseRequest,
) -> anyhow::Result<Option<InventoryLease>> {
    sqlx::query(
        "UPDATE agents SET agent_version = $2, data_roots = $3, last_seen_at = now()
         WHERE id = $1",
    )
    .bind(agent.id)
    .bind(&request.agent_version)
    .bind(&request.data_roots)
    .execute(pool)
    .await?;

    let row: Option<(Uuid, i32, String, String, String, String)> = sqlx::query_as(
        "UPDATE inventories i
         SET state = 'leased', attempt = i.attempt + 1, progress = NULL,
             lease_expires_at = now() + $2 * interval '1 second'
         FROM agents a JOIN compute_envs c ON c.id = a.compute_env
         WHERE a.id = i.agent_id
           AND i.id = (SELECT id FROM inventories
                       WHERE state = 'queued' AND agent_id = $1 AND start_by > now()
                       ORDER BY created_at
                       FOR UPDATE SKIP LOCKED
                       LIMIT 1)
         RETURNING i.id, i.attempt, i.kind, i.root, i.path, c.hash_algorithm",
    )
    .bind(agent.id)
    .bind(LEASE_SECS)
    .fetch_optional(pool)
    .await?;
    let Some((id, attempt, kind, root, path, hash_algorithm)) = row else {
        return Ok(None);
    };
    Ok(Some(InventoryLease {
        format_version: FormatVersion::current(),
        inventory_id: id.to_string(),
        attempt: u32::try_from(attempt)?,
        kind: kind.parse().map_err(anyhow::Error::msg)?,
        root,
        path,
        hash_algorithm: hash_algorithm
            .parse::<HashAlgorithm>()
            .map_err(anyhow::Error::msg)?,
        heartbeat_every_secs: HEARTBEAT_EVERY_SECS,
    }))
}

#[derive(Debug, PartialEq, Eq)]
pub enum Completion {
    /// `done` or `failed`. Also the answer to a retried result for the
    /// same attempt, so a timeout after the first one arrived is harmless.
    Recorded(&'static str),
    /// Not this agent's current attempt.
    Stale,
    /// The result doesn't fit the request; recorded as failed.
    Invalid(Vec<String>),
}

/// Record an agent's answer, in one transaction: the request's new state,
/// and for a scan every file it found.
pub async fn complete(
    pool: &PgPool,
    agent: &Agent,
    id: Uuid,
    attempt: u32,
    outcome: &InventoryOutcome,
) -> anyhow::Result<Completion> {
    let attempt = i32::try_from(attempt)?;
    let mut tx = pool.begin().await?;
    let row: Option<(String, String, String, i32, Option<Uuid>)> = sqlx::query_as(
        "SELECT state, kind, root, attempt, agent_id FROM inventories WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((state, kind, root, current, holder)) = row else {
        return Ok(Completion::Stale);
    };
    if current != attempt || holder != Some(agent.id) {
        return Ok(Completion::Stale);
    }
    match state.as_str() {
        "leased" => {}
        // The same attempt reporting again: its first report got through.
        "done" => return Ok(Completion::Recorded("done")),
        "failed" => return Ok(Completion::Recorded("failed")),
        _ => return Ok(Completion::Stale),
    }
    let kind: InventoryKind = kind.parse().map_err(anyhow::Error::msg)?;

    let problems = check_outcome(kind, &root, outcome);
    if !problems.is_empty() {
        let reason = format!("the agent's answer was not usable: {}", problems.join("; "));
        finish(&mut tx, id, "failed", None, Some(&reason)).await?;
        tx.commit().await?;
        return Ok(Completion::Invalid(problems));
    }

    let recorded = match outcome {
        InventoryOutcome::Listed(listing) => {
            let stored = Stored::Listing(listing_view(listing));
            finish(&mut tx, id, "done", Some(&stored), None).await?;
            "done"
        }
        InventoryOutcome::Scanned(scan) => {
            record_files(&mut tx, agent, id, scan).await?;
            let stored = Stored::Scan {
                truncated: scan.truncated,
            };
            finish(&mut tx, id, "done", Some(&stored), None).await?;
            "done"
        }
        InventoryOutcome::Failed { reason } => {
            finish(&mut tx, id, "failed", None, Some(reason)).await?;
            "failed"
        }
    };
    tx.commit().await?;
    Ok(Completion::Recorded(recorded))
}

fn listing_view(listing: &Listing) -> ListingView {
    ListingView {
        folders: listing.folders.clone(),
        files: listing
            .files
            .iter()
            .map(|file| ListedFileView {
                name: file.name.clone(),
                size: file.size,
            })
            .collect(),
        truncated: listing.truncated,
    }
}

/// The agent is trusted to have checked its data roots, but its answer is
/// still checked against the question: the right kind of outcome, and for
/// a scan, FASTQ files inside the root that was asked about. Every problem
/// is listed.
fn check_outcome(kind: InventoryKind, root: &str, outcome: &InventoryOutcome) -> Vec<String> {
    let mut problems = Vec::new();
    match (kind, outcome) {
        (_, InventoryOutcome::Failed { .. }) => {}
        (InventoryKind::Browse, InventoryOutcome::Listed(_)) => {}
        (InventoryKind::Scan, InventoryOutcome::Scanned(scan)) => {
            if scan.files.len() > SCAN_MAX_FILES {
                problems.push(format!(
                    "{} files, more than the {SCAN_MAX_FILES} a scan may return",
                    scan.files.len()
                ));
            }
            let prefix = format!("{}/", root.trim_end_matches('/'));
            for file in &scan.files {
                let name = file.path.rsplit('/').next().unwrap_or_default();
                let inside = file.path.starts_with(&prefix)
                    && check_relative(&file.path[prefix.len()..]).is_ok();
                if !inside {
                    problems.push(format!("{} is not inside {root}", file.path));
                } else if !is_fastq(name) {
                    problems.push(format!("{} is not a FASTQ file", file.path));
                }
            }
        }
        (InventoryKind::Browse, _) => problems.push("a browse must answer with a listing".into()),
        (InventoryKind::Scan, _) => problems.push("a scan must answer with scanned files".into()),
    }
    problems
}

/// Each file becomes a FileRecord, or finds the one an earlier scan made
/// (same agent, path and digest), and is linked to this scan in order.
///
/// One statement per file: a scan has at most 2,000, inside one
/// transaction on a local connection, so well under a second. Batching
/// with `UNNEST` can come if it ever matters.
async fn record_files(
    tx: &mut Transaction<'_, Postgres>,
    agent: &Agent,
    id: Uuid,
    scan: &Scan,
) -> anyhow::Result<()> {
    for (position, file) in scan.files.iter().enumerate() {
        // `DO UPDATE` rather than `DO NOTHING`, so `RETURNING` gives the id
        // of a row that already existed too. Setting `size` to itself
        // changes nothing (same digest, same bytes).
        let file_id: Uuid = sqlx::query_scalar(
            "INSERT INTO files (agent_id, path, size, digest, modified_at)
             VALUES ($1, $2, $3, $4, to_timestamp($5))
             ON CONFLICT (agent_id, path, digest) DO UPDATE SET size = EXCLUDED.size
             RETURNING id",
        )
        .bind(agent.id)
        .bind(&file.path)
        .bind(i64::try_from(file.size)?)
        .bind(file.digest.to_string())
        .bind(file.modified_secs as f64)
        .fetch_one(&mut **tx)
        .await?;
        sqlx::query(
            "INSERT INTO inventory_files (inventory_id, position, file_id) VALUES ($1, $2, $3)",
        )
        .bind(id)
        .bind(i32::try_from(position)?)
        .bind(file_id)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn finish(
    tx: &mut Transaction<'_, Postgres>,
    id: Uuid,
    state: &str,
    stored: Option<&Stored>,
    error: Option<&str>,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE inventories SET state = $2, result = $3, error = $4, progress = NULL,
                                lease_expires_at = NULL, finished_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(state)
    .bind(stored.map(JsonColumn))
    .bind(error)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The reaper's part for inventory requests, called with `queue::reap`:
/// expired leases go back to the queue with a fresh start deadline, or
/// fail after the last attempt; queued requests past their start deadline
/// fail, so an offline agent shows up as an error. Each is one conditional
/// statement, so replicas reaping at once can't both move a row. Returns
/// how many requests it moved.
pub async fn reap(pool: &PgPool) -> anyhow::Result<u64> {
    let retried = sqlx::query(
        "UPDATE inventories
         SET state = 'queued', lease_expires_at = NULL, progress = NULL,
             start_by = now() + CASE kind WHEN 'browse' THEN $1 ELSE $2 END * interval '1 second'
         WHERE state = 'leased' AND lease_expires_at < now() AND attempt < max_attempts",
    )
    .bind(BROWSE_START_SECS)
    .bind(SCAN_START_SECS)
    .execute(pool)
    .await?
    .rows_affected();
    let lost = sqlx::query(
        "UPDATE inventories
         SET state = 'failed', lease_expires_at = NULL, progress = NULL, finished_at = now(),
             error = 'the agent stopped answering while working on this; is it still running?'
         WHERE state = 'leased' AND lease_expires_at < now() AND attempt >= max_attempts",
    )
    .execute(pool)
    .await?
    .rows_affected();
    let unclaimed = sqlx::query(
        "UPDATE inventories
         SET state = 'failed', finished_at = now(),
             error = 'the agent didn''t pick this up; is it running?'
         WHERE state = 'queued' AND start_by <= now()",
    )
    .execute(pool)
    .await?
    .rows_affected();
    Ok(retried + lost + unclaimed)
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use protocol::digest::digest_bytes;
    use serde_json::{Value, json};
    use sqlx::PgPool;

    use super::*;
    use crate::testing::*;

    const ROOT: &str = "/data/sequencing";

    fn poll() -> Value {
        json!({ "agent_version": "0.1.0", "data_roots": [ROOT] })
    }

    /// An agent that has polled once, so it can be asked to browse.
    async fn polled_agent(state: &AppState) -> TestAgent {
        let agent = setup(&state.pool).await;
        let reply = call(
            state,
            "POST",
            "/api/agent/inventory/lease",
            Some(&agent.token),
            Some(poll()),
        )
        .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
        agent
    }

    async fn ask(state: &AppState, agent: &TestAgent, kind: &str, path: &str) -> Reply {
        call(
            state,
            "POST",
            "/api/inventories",
            Some(DEV_TOKEN),
            Some(json!({ "agent_id": agent.agent.id, "kind": kind, "root": ROOT, "path": path })),
        )
        .await
    }

    async fn ask_ok(state: &AppState, agent: &TestAgent, kind: &str, path: &str) -> String {
        let reply = ask(state, agent, kind, path).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.json());
        reply.json()["inventory_id"].as_str().unwrap().to_string()
    }

    async fn lease_one(state: &AppState, agent: &TestAgent) -> InventoryLease {
        let reply = call(
            state,
            "POST",
            "/api/agent/inventory/lease",
            Some(&agent.token),
            Some(poll()),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        serde_json::from_value(reply.json()).unwrap()
    }

    async fn report(state: &AppState, agent: &TestAgent, id: &str, body: Value) -> Reply {
        call(
            state,
            "POST",
            &format!("/api/agent/inventory/{id}/result"),
            Some(&agent.token),
            Some(body),
        )
        .await
    }

    async fn view(state: &AppState, id: &str) -> Value {
        let reply = call(
            state,
            "GET",
            &format!("/api/inventories/{id}"),
            Some(DEV_TOKEN),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK);
        reply.json()
    }

    fn scanned(files: &[(&str, &str)]) -> Value {
        let files: Vec<Value> = files
            .iter()
            .map(|(path, content)| {
                json!({
                    "path": path,
                    "size": content.len(),
                    "digest": digest_bytes(SHA, content.as_bytes()).to_string(),
                    "modified_secs": 1_766_275_200,
                })
            })
            .collect();
        json!({ "outcome": "scanned", "files": files, "truncated": false })
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_browse_goes_from_the_ui_to_the_agent_and_back(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let id = ask_ok(&state, &agent, "browse", "run42").await;
        assert_eq!(view(&state, &id).await["state"], "queued");

        let lease = lease_one(&state, &agent).await;
        assert_eq!(lease.inventory_id, id);
        assert_eq!(lease.kind, InventoryKind::Browse);
        assert_eq!((lease.root.as_str(), lease.path.as_str()), (ROOT, "run42"));
        assert_eq!(lease.attempt, 1);
        assert_eq!(view(&state, &id).await["state"], "leased");

        let reply = report(
            &state,
            &agent,
            &id,
            json!({ "attempt": 1, "outcome": {
                "outcome": "listed",
                "folders": ["fastq"],
                "files": [{ "name": "A_R1.fq.gz", "size": 12 }],
            }}),
        )
        .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());

        let done = view(&state, &id).await;
        assert_eq!(done["state"], "done");
        assert_eq!(done["listing"]["folders"], json!(["fastq"]));
        assert_eq!(done["listing"]["files"][0]["name"], "A_R1.fq.gz");
        assert_eq!(done["listing"]["truncated"], false);
        assert_eq!(done["scan"], Value::Null);
        assert!(done["finished_at"].is_string());
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_scan_records_file_records_and_a_rescan_finds_the_same_ones(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let files = [
            ("/data/sequencing/run42/A_R1.fq", "@a1"),
            ("/data/sequencing/run42/A_R2.fq", "@a2"),
        ];

        let mut seen = Vec::new();
        for _ in 0..2 {
            let id = ask_ok(&state, &agent, "scan", "run42").await;
            let lease = lease_one(&state, &agent).await;
            assert_eq!(lease.kind, InventoryKind::Scan);
            let mut body = json!({ "attempt": 1 });
            body["outcome"] = scanned(&files);
            let reply = report(&state, &agent, &id, body).await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.json());

            let done = view(&state, &id).await;
            assert_eq!(done["state"], "done");
            let found = done["scan"]["files"].as_array().unwrap().clone();
            assert_eq!(found.len(), 2);
            assert_eq!(found[0]["path"], files[0].0);
            assert_eq!(found[1]["size"], 3);
            // Paired up and named from the file names.
            let proposed = &done["scan"]["proposed"];
            assert_eq!(proposed["samples"][0]["sample"], "A");
            assert_eq!(
                proposed["samples"][0]["file_ids"],
                json!([found[0]["file_id"], found[1]["file_id"]])
            );
            seen.push(found);
        }
        // The second scan found the same FileRecords, not new ones.
        assert_eq!(seen[0], seen[1]);
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM files")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 2);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_scan_answer_outside_the_root_is_refused_and_fails_the_request(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let id = ask_ok(&state, &agent, "scan", "").await;
        lease_one(&state, &agent).await;

        let mut body = json!({ "attempt": 1 });
        body["outcome"] = scanned(&[
            ("/etc/passwd.fq", "x"),
            ("/data/sequencing/../secret.fq", "y"),
            ("/data/sequencing/notes.txt", "z"),
        ]);
        let reply = report(&state, &agent, &id, body).await;

        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            reply.json()["error"]["details"].as_array().unwrap().len(),
            3
        );
        let failed = view(&state, &id).await;
        assert_eq!(failed["state"], "failed");
        assert!(failed["error"].as_str().unwrap().contains("not usable"));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM files")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0, "nothing from a refused answer is kept");
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_failed_answer_carries_its_reason_to_the_ui(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let id = ask_ok(&state, &agent, "browse", "nope").await;
        lease_one(&state, &agent).await;
        let body =
            json!({ "attempt": 1, "outcome": { "outcome": "failed", "reason": "no such folder" } });
        assert_eq!(
            report(&state, &agent, &id, body.clone()).await.status,
            StatusCode::OK
        );
        // Reporting the same attempt again is harmless.
        assert_eq!(
            report(&state, &agent, &id, body).await.status,
            StatusCode::OK
        );

        let failed = view(&state, &id).await;
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["error"], "no such folder");
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn only_the_holder_of_the_current_attempt_may_answer(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let other = create_agent(&pool, ENV, "other").await;
        let id = ask_ok(&state, &agent, "browse", "").await;
        lease_one(&state, &agent).await;
        let listed = json!({ "outcome": "listed", "folders": [], "files": [] });

        let reply = report(
            &state,
            &other,
            &id,
            json!({ "attempt": 1, "outcome": listed }),
        )
        .await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
        let reply = report(
            &state,
            &agent,
            &id,
            json!({ "attempt": 2, "outcome": listed }),
        )
        .await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
        let beat = call(
            &state,
            "POST",
            &format!("/api/agent/inventory/{id}/heartbeat"),
            Some(&other.token),
            Some(json!({ "attempt": 1 })),
        )
        .await;
        assert_eq!(beat.status, StatusCode::CONFLICT);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn heartbeats_carry_progress_to_the_ui(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let id = ask_ok(&state, &agent, "scan", "").await;
        lease_one(&state, &agent).await;
        let beat = call(
            &state,
            "POST",
            &format!("/api/agent/inventory/{id}/heartbeat"),
            Some(&agent.token),
            Some(json!({ "attempt": 1, "progress": "hashing 14 of 48 files" })),
        )
        .await;
        assert_eq!(beat.status, StatusCode::NO_CONTENT);
        assert_eq!(
            view(&state, &id).await["progress"],
            "hashing 14 of 48 files"
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn requests_are_checked_before_anything_is_queued(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = setup(&pool).await;

        // Never polled: it can't be asked yet.
        let reply = ask(&state, &agent, "browse", "").await;
        assert_eq!(reply.status, StatusCode::CONFLICT);
        assert_eq!(reply.json()["error"]["code"], "agent_cannot_browse");

        call(
            &state,
            "POST",
            "/api/agent/inventory/lease",
            Some(&agent.token),
            Some(poll()),
        )
        .await;
        for path in ["../etc", "/etc", "a/../../b", "a//b", "./a", "a\\b"] {
            let reply = ask(&state, &agent, "browse", path).await;
            assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{path}");
            assert_eq!(reply.json()["error"]["code"], "invalid_inventory");
        }
        let reply = call(
            &state,
            "POST",
            "/api/inventories",
            Some(DEV_TOKEN),
            Some(json!({ "agent_id": agent.agent.id, "kind": "scan", "root": "/home" })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            reply.json()["error"]["details"][0]
                .as_str()
                .unwrap()
                .contains("not one of this agent's data roots")
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM inventories")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn polling_records_the_agents_data_roots(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let roots: Option<Vec<String>> =
            sqlx::query_scalar("SELECT data_roots FROM agents WHERE id = $1")
                .bind(agent.agent.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(roots, Some(vec![ROOT.to_string()]));
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn an_agent_only_gets_its_own_requests(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let other = create_agent(&pool, ENV, "other").await;
        ask_ok(&state, &agent, "browse", "").await;
        let reply = call(
            &state,
            "POST",
            "/api/agent/inventory/lease",
            Some(&other.token),
            Some(poll()),
        )
        .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn the_reaper_retries_once_then_fails_and_fails_unclaimed_requests(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = polled_agent(&state).await;
        let id = ask_ok(&state, &agent, "scan", "").await;
        let expire = "UPDATE inventories SET lease_expires_at = now() - interval '1 second'
                      WHERE id = $1::uuid";

        // First attempt lost: back in the queue.
        lease_one(&state, &agent).await;
        sqlx::query(expire).bind(&id).execute(&pool).await.unwrap();
        assert_eq!(reap(&pool).await.unwrap(), 1);
        assert_eq!(view(&state, &id).await["state"], "queued");

        // Second, the last: failed, with a reason a person understands.
        assert_eq!(lease_one(&state, &agent).await.attempt, 2);
        sqlx::query(expire).bind(&id).execute(&pool).await.unwrap();
        assert_eq!(reap(&pool).await.unwrap(), 1);
        let failed = view(&state, &id).await;
        assert_eq!(failed["state"], "failed");
        assert!(
            failed["error"]
                .as_str()
                .unwrap()
                .contains("stopped answering")
        );

        // Never picked up: failed once its start deadline passes, and no
        // longer offered to the agent.
        let late = ask_ok(&state, &agent, "browse", "").await;
        sqlx::query("UPDATE inventories SET start_by = now() WHERE id = $1::uuid")
            .bind(&late)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(reap(&pool).await.unwrap(), 1);
        let failed = view(&state, &late).await;
        assert_eq!(failed["state"], "failed");
        assert!(
            failed["error"]
                .as_str()
                .unwrap()
                .contains("didn't pick this up")
        );
        assert_eq!(reap(&pool).await.unwrap(), 0);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn unknown_requests_are_404(pool: PgPool) {
        let state = ui_state(&pool).await;
        let reply = call(
            &state,
            "GET",
            &format!("/api/inventories/{}", Uuid::new_v4()),
            Some(DEV_TOKEN),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
    }

    #[test]
    fn relative_paths() {
        for ok in ["", "run42", "run42/fastq", "a b/c-d.e"] {
            assert!(check_relative(ok).is_ok(), "{ok}");
        }
        for bad in ["/", "/abs", "..", "a/..", "a/./b", "a//b", "a/", "a\0b"] {
            assert!(check_relative(bad).is_err(), "{bad}");
        }
    }
}
