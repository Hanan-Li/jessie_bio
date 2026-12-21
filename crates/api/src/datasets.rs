//! Registering datasets (docs/design/api.md, "Datasets and input digests";
//! docs/design/samplesheets.md §6):
//!
//! ```text
//! POST /api/datasets { name, location: { agent_id }, columns: ["condition"], samples: [
//!     { sample: "gut", files: [ { file_id }, … ], metadata: { condition: "control" } } ] }
//!   → 201 { dataset_id }
//! POST /api/datasets/check   the same body → 200 { errors: [ … ], warnings: [ … ] }
//! ```
//!
//! A file is a FileRecord found by an agent's scan (`{ file_id }`, the
//! samplesheet builder), or a raw path with its digest (`{ uri, digest,
//! size }`, `scripts/register-dataset.sh`).
//!
//! Reading them back (docs/UX.md §6), for the launch dialog and the
//! Datasets page:
//!
//! ```text
//! GET /api/datasets       → 200 { datasets: [ { id, name, location, samples, files, total_size, … } ] }
//! GET /api/datasets/{id}  → 200 { id, name, location, samples: [ { sample, files } ], runs: [ … ] }
//! ```
//!
//! A dataset is a set of samples, each with its files in order (R1 before
//! R2), on one agent's disk. The control plane never reads the bytes, so
//! the digests come from whoever registers the dataset: the agent itself,
//! through the inventory flow (`inventory`), or the
//! `scripts/register-dataset.sh` stand-in, which runs `sha256sum`.
//!
//! Datasets never change once created: a run records the dataset it read.

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use protocol::digest::Digest;
use serde::{Deserialize, Serialize};
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::error::{ApiError, ErrorBody};
use crate::queue::RunState;
use crate::users::User;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/datasets", get(list_datasets).post(create_dataset))
        .route("/api/datasets/check", post(check_dataset))
        .route("/api/datasets/{id}", get(dataset))
}

/// This module's part of the OpenAPI description (`crate::openapi`).
#[derive(OpenApi)]
#[openapi(paths(create_dataset, check_dataset, list_datasets, dataset))]
pub(crate) struct Docs;

#[derive(Debug, Deserialize, ToSchema)]
struct NewDataset {
    name: String,
    location: Location,
    /// Metadata column names, in the order the grid shows them.
    #[serde(default)]
    columns: Vec<String>,
    /// In the order the grid shows them.
    samples: Vec<NewSample>,
}

/// Where the files are. Only "on this agent's disk" in P0c; S3 and other
/// storage come later, as more fields or a tagged enum.
#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = NewDatasetLocation)]
struct Location {
    agent_id: Uuid,
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewSample {
    sample: String,
    /// One (single-end) or two (paired: R1, then R2).
    files: Vec<NewFile>,
    /// A value for each column; a column left out is an empty cell.
    #[serde(default)]
    metadata: BTreeMap<String, String>,
}

/// `untagged`: serde tries each variant in turn and takes the first whose
/// fields fit, so the JSON needs no `"kind"` field.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(untagged)]
enum NewFile {
    /// A file an agent's scan found and hashed (samplesheets.md §4).
    Record { file_id: Uuid },
    /// A path on the agent's machine, with the digest and size someone
    /// else computed (`scripts/register-dataset.sh`). The digest is parsed
    /// while reading the body: a malformed one is refused before the
    /// handler runs.
    Path {
        uri: String,
        digest: Digest,
        size: u64,
    },
}

/// A file with everything launch needs, whichever way it was given.
#[derive(Debug, Clone)]
struct ResolvedFile {
    file_id: Option<Uuid>,
    uri: String,
    digest: String,
    size: i64,
}

/// What's wrong (stops create) and what looks wrong (doesn't).
#[derive(Debug, Default, Serialize, ToSchema)]
struct DatasetCheck {
    errors: Vec<String>,
    warnings: Vec<String>,
}

#[derive(Serialize, ToSchema)]
#[schema(as = DatasetCreated)]
struct Created {
    dataset_id: Uuid,
}

#[utoipa::path(
    post,
    path = "/api/datasets",
    tag = "datasets",
    request_body = NewDataset,
    responses(
        (status = 201, body = Created),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 422, description = "`invalid_dataset`: every error `POST /api/datasets/check` would list", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn create_dataset(
    State(state): State<AppState>,
    _user: User,
    body: Result<Json<NewDataset>, JsonRejection>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let Json(dataset) = body?;
    let (report, files) = examine(&state.pool, &dataset).await?;
    if !report.errors.is_empty() {
        let count = report.errors.len();
        return Err(ApiError::unprocessable(
            "invalid_dataset",
            format!(
                "the dataset has {count} problem{}",
                if count == 1 { "" } else { "s" }
            ),
            report.errors.into(),
        ));
    }

    // The dataset, its samples and their files, or nothing.
    let mut tx = state.pool.begin().await?;
    let dataset_id: Uuid = sqlx::query_scalar(
        "INSERT INTO datasets (name, agent_id, columns) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(dataset.name.trim())
    .bind(dataset.location.agent_id)
    .bind(&dataset.columns)
    .fetch_one(&mut *tx)
    .await?;
    for (position, (sample, files)) in dataset.samples.iter().zip(&files).enumerate() {
        // Empty cells aren't stored: a missing key is an empty cell.
        let metadata: BTreeMap<&String, &String> = sample
            .metadata
            .iter()
            .filter(|(_, value)| !value.trim().is_empty())
            .collect();
        sqlx::query(
            "INSERT INTO dataset_samples (dataset_id, sample, position, metadata)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(dataset_id)
        .bind(&sample.sample)
        .bind(i32::try_from(position).map_err(anyhow::Error::from)?)
        .bind(sqlx::types::Json(&metadata))
        .execute(&mut *tx)
        .await?;
        for (position, file) in files.iter().enumerate() {
            sqlx::query(
                "INSERT INTO dataset_files (dataset_id, sample, position, uri, digest, size, file_id)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(dataset_id)
            .bind(&sample.sample)
            .bind(i32::try_from(position).map_err(anyhow::Error::from)?)
            .bind(&file.uri)
            .bind(&file.digest)
            .bind(file.size)
            .bind(file.file_id)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(Created { dataset_id })))
}

/// The samplesheet builder's live problems list: every check that create
/// makes, without creating anything (samplesheets.md §5). Always `200`,
/// errors or not: the request itself was fine.
#[utoipa::path(
    post,
    path = "/api/datasets/check",
    tag = "datasets",
    request_body = NewDataset,
    responses(
        (status = 200, description = "Errors stop create; warnings don't", body = DatasetCheck),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn check_dataset(
    State(state): State<AppState>,
    _user: User,
    body: Result<Json<NewDataset>, JsonRejection>,
) -> Result<Json<DatasetCheck>, ApiError> {
    let Json(dataset) = body?;
    let (report, _) = examine(&state.pool, &dataset).await?;
    Ok(Json(report))
}

/// Everything wrong with a dataset, and its files resolved (one list per
/// sample, in order). Checks that need no database are in [`check`].
async fn examine(
    pool: &sqlx::PgPool,
    dataset: &NewDataset,
) -> Result<(DatasetCheck, Vec<Vec<ResolvedFile>>), ApiError> {
    let mut report = DatasetCheck {
        errors: check(dataset),
        warnings: warnings(dataset),
    };
    let agent_known: Option<Uuid> = sqlx::query_scalar("SELECT id FROM agents WHERE id = $1")
        .bind(dataset.location.agent_id)
        .fetch_optional(pool)
        .await?;
    if agent_known.is_none() {
        report.errors.push(format!(
            "agent {} does not exist",
            dataset.location.agent_id
        ));
    }

    // Every FileRecord named, in one query.
    let ids: Vec<Uuid> = dataset
        .samples
        .iter()
        .flat_map(|sample| &sample.files)
        .filter_map(|file| match file {
            NewFile::Record { file_id } => Some(*file_id),
            NewFile::Path { .. } => None,
        })
        .collect();
    let records: Vec<(Uuid, Uuid, String, String, i64)> =
        sqlx::query_as("SELECT id, agent_id, path, digest, size FROM files WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(pool)
            .await?;
    let records: BTreeMap<Uuid, (Uuid, String, String, i64)> = records
        .into_iter()
        .map(|(id, agent, path, digest, size)| (id, (agent, path, digest, size)))
        .collect();

    let mut resolved = Vec::new();
    let mut uses: BTreeMap<String, usize> = BTreeMap::new();
    for sample in &dataset.samples {
        let mut files = Vec::new();
        for file in &sample.files {
            let file = match file {
                NewFile::Path { uri, digest, size } => ResolvedFile {
                    file_id: None,
                    uri: uri.clone(),
                    digest: digest.to_string(),
                    size: i64::try_from(*size).map_err(anyhow::Error::from)?,
                },
                NewFile::Record { file_id } => match records.get(file_id) {
                    None => {
                        report.errors.push(format!(
                            "file {file_id} of sample `{}` was not found by any scan",
                            sample.sample
                        ));
                        continue;
                    }
                    // A dataset is on one agent's disk.
                    Some((agent, path, _, _)) if *agent != dataset.location.agent_id => {
                        report.errors.push(format!(
                            "{path} (sample `{}`) is on another agent's machine",
                            sample.sample
                        ));
                        continue;
                    }
                    Some((_, path, digest, size)) => ResolvedFile {
                        file_id: Some(*file_id),
                        uri: path.clone(),
                        digest: digest.clone(),
                        size: *size,
                    },
                },
            };
            *uses.entry(file.uri.clone()).or_default() += 1;
            files.push(file);
        }
        resolved.push(files);
    }
    for (uri, count) in uses {
        if count > 1 {
            report.errors.push(format!(
                "{uri} is used {count} times; each file belongs to one sample"
            ));
        }
    }
    Ok((report, resolved))
}

// ---------------------------------------------------------------------------
// Reading back

/// Where a dataset's files are, as the UI shows it: the agent, and the
/// compute environment that agent belongs to. Launch only accepts a
/// dataset whose agent is in the run's environment, so the launch dialog
/// needs `compute_env` to grey out the others.
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct LocationView {
    agent_id: Uuid,
    agent_name: String,
    compute_env: String,
}

#[derive(Debug, Serialize, ToSchema)]
struct DatasetList {
    datasets: Vec<DatasetSummary>,
}

/// A row of the datasets list and the launch dialog's picker ("4 samples,
/// 8 files").
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct DatasetSummary {
    id: Uuid,
    name: String,
    /// `flatten` reads these three fields from the same row's columns
    /// and nests them in the JSON as `location: { … }`.
    #[sqlx(flatten)]
    location: LocationView,
    samples: i64,
    files: i64,
    /// Bytes, summed over every file.
    total_size: i64,
    created_at: String,
}

/// Newest first. Registering refuses a dataset without files, so the
/// inner join drops nothing.
#[utoipa::path(
    get,
    path = "/api/datasets",
    tag = "datasets",
    responses(
        (status = 200, description = "Newest first", body = DatasetList),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn list_datasets(
    State(state): State<AppState>,
    _user: User,
) -> Result<Json<DatasetList>, ApiError> {
    // `count(*)` and `sum` return BIGINT and NUMERIC; the casts give
    // every number the same Rust type, `i64`.
    let datasets: Vec<DatasetSummary> = sqlx::query_as(concat!(
        "SELECT d.id, d.name, d.agent_id, a.name AS agent_name, a.compute_env,
                count(DISTINCT f.sample) AS samples, count(*) AS files,
                sum(f.size)::BIGINT AS total_size, ",
        rfc3339!("d.created_at"),
        " AS created_at
         FROM datasets d
         JOIN agents a ON a.id = d.agent_id
         JOIN dataset_files f ON f.dataset_id = d.id
         WHERE d.project_id IS NULL
         GROUP BY d.id, a.id
         ORDER BY d.created_at DESC, d.name"
    ))
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(DatasetList { datasets }))
}

#[derive(Debug, Serialize, ToSchema)]
struct DatasetView {
    id: Uuid,
    name: String,
    location: LocationView,
    created_at: String,
    /// Metadata column names, in grid order.
    columns: Vec<String>,
    /// In grid order, each with its files in order (R1 before R2).
    samples: Vec<SampleView>,
    /// The runs that read this dataset, newest first (provenance,
    /// UX §4.6).
    runs: Vec<RunUse>,
}

#[derive(Debug, Serialize, ToSchema)]
struct SampleView {
    sample: String,
    /// A value for each column that has one; empty cells are left out.
    metadata: BTreeMap<String, String>,
    files: Vec<FileView>,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = DatasetFileView)]
struct FileView {
    uri: String,
    digest: String,
    size: i64,
    /// The FileRecord it came from; `null` for a file registered by path.
    file_id: Option<Uuid>,
}

#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct RunUse {
    run_id: Uuid,
    /// Which run input the dataset fed: `fastqc_1__reads`.
    input: String,
    #[sqlx(try_from = "String")]
    state: RunState,
    created_at: String,
    /// `null` for runs launched without a pipeline (only the queue's own
    /// tests do that).
    pipeline_name: Option<String>,
    pipeline_version: Option<i32>,
}

#[utoipa::path(
    get,
    path = "/api/datasets/{id}",
    tag = "datasets",
    params(("id" = Uuid, Path, description = "The dataset's id")),
    responses(
        (status = 200, body = DatasetView),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 404, description = "No such dataset", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn dataset(
    State(state): State<AppState>,
    _user: User,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<DatasetView>, ApiError> {
    let Path(dataset_id) = id?;
    // A struct rather than a tuple, so `flatten` can read the location.
    #[derive(sqlx::FromRow)]
    struct Row {
        name: String,
        created_at: String,
        columns: Vec<String>,
        #[sqlx(flatten)]
        location: LocationView,
    }
    let row: Option<Row> = sqlx::query_as(concat!(
        "SELECT d.name, d.columns, ",
        rfc3339!("d.created_at"),
        " AS created_at, d.agent_id, a.name AS agent_name, a.compute_env
         FROM datasets d JOIN agents a ON a.id = d.agent_id
         WHERE d.id = $1"
    ))
    .bind(dataset_id)
    .fetch_optional(&state.pool)
    .await?;
    let row = row.ok_or_else(|| ApiError::not_found("dataset"))?;

    type FileRow = (
        String,
        sqlx::types::Json<BTreeMap<String, String>>,
        String,
        String,
        i64,
        Option<Uuid>,
    );
    let files: Vec<FileRow> = sqlx::query_as(
        "SELECT s.sample, s.metadata, f.uri, f.digest, f.size, f.file_id
         FROM dataset_samples s JOIN dataset_files f USING (dataset_id, sample)
         WHERE s.dataset_id = $1 ORDER BY s.position, f.position",
    )
    .bind(dataset_id)
    .fetch_all(&state.pool)
    .await?;
    // Rows arrive in sample order, so a sample's files are consecutive:
    // start a new sample whenever the name changes.
    let mut samples: Vec<SampleView> = Vec::new();
    for (sample, metadata, uri, digest, size, file_id) in files {
        let file = FileView {
            uri,
            digest,
            size,
            file_id,
        };
        match samples.last_mut() {
            Some(last) if last.sample == sample => last.files.push(file),
            _ => samples.push(SampleView {
                sample,
                metadata: metadata.0,
                files: vec![file],
            }),
        }
    }

    let runs: Vec<RunUse> = sqlx::query_as(concat!(
        "SELECT r.id AS run_id, i.name AS input, r.state, ",
        rfc3339!("r.created_at"),
        " AS created_at, p.name AS pipeline_name, v.version AS pipeline_version
         FROM run_inputs i
         JOIN runs r ON r.id = i.run_id
         LEFT JOIN pipeline_versions v ON v.id = r.pipeline_version_id
         LEFT JOIN pipelines p ON p.id = v.pipeline_id
         WHERE i.dataset_id = $1
         ORDER BY r.created_at DESC, i.name"
    ))
    .bind(dataset_id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(DatasetView {
        id: dataset_id,
        name: row.name,
        location: row.location,
        created_at: row.created_at,
        columns: row.columns,
        samples,
        runs,
    }))
}

/// Every problem with a dataset that can be seen without the database, in
/// plain words. All are collected, not just the first, as in validation.
fn check(dataset: &NewDataset) -> Vec<String> {
    let mut problems = Vec::new();
    if dataset.name.trim().is_empty() {
        problems.push("a dataset needs a name".to_string());
    }
    if dataset.samples.is_empty() {
        problems.push("a dataset needs at least one sample".to_string());
    }
    let mut seen = BTreeSet::new();
    for sample in &dataset.samples {
        let name = &sample.sample;
        if !is_valid_sample_name(name) {
            problems.push(format!(
                "sample name `{name}` must start with a letter or digit and contain only \
                 letters, digits, `_`, `-` and `.`"
            ));
        }
        if !seen.insert(name.as_str()) {
            problems.push(format!("sample `{name}` is listed more than once"));
        }
        if sample.files.is_empty() {
            problems.push(format!("sample `{name}` has no files"));
        }
        for file in &sample.files {
            // Datasets are on an agent's disk, so a URI is an absolute
            // path there. Relative to what, otherwise?
            if let NewFile::Path { uri, .. } = file
                && !uri.starts_with('/')
            {
                problems.push(format!(
                    "file `{uri}` of sample `{name}` must be an absolute path"
                ));
            }
        }
        if sample.files.len() > 2 {
            problems.push(format!(
                "sample `{name}` has {} files: a sample has one (single-end) or two \
                 (paired: R1, then R2)",
                sample.files.len()
            ));
        }
        for (column, value) in &sample.metadata {
            if !dataset.columns.contains(column) {
                problems.push(format!(
                    "sample `{name}` has a value for `{column}`, which is not a column"
                ));
            }
            if value.chars().count() > MAX_VALUE_CHARS || value.contains(['\n', '\r']) {
                problems.push(format!(
                    "sample `{name}`'s `{column}` must be one line of at most \
                     {MAX_VALUE_CHARS} characters"
                ));
            }
        }
    }
    let single = dataset.samples.iter().any(|sample| sample.files.len() == 1);
    let paired = dataset.samples.iter().any(|sample| sample.files.len() == 2);
    if single && paired {
        problems.push(
            "some samples have one file and some two: a dataset is all single-end or all \
             paired"
                .to_string(),
        );
    }
    let mut columns = BTreeSet::new();
    for column in &dataset.columns {
        if !is_valid_column(column) {
            problems.push(format!(
                "column `{column}` must start with a letter, contain only letters, digits and \
                 `_`, be at most {MAX_COLUMN_CHARS} characters, and not be `id`, `sample` or \
                 `single_end`"
            ));
        }
        if !columns.insert(column.as_str()) {
            problems.push(format!("column `{column}` is listed more than once"));
        }
    }
    problems
}

const MAX_COLUMN_CHARS: usize = 32;
const MAX_VALUE_CHARS: usize = 200;

/// Column names become keys in Nextflow's `meta` map or headers of a
/// sample sheet (decided in M5, samplesheets.md §8), so they are kept to
/// identifiers, and the names `meta` already uses are refused.
fn is_valid_column(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    name.len() <= MAX_COLUMN_CHARS
        && first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !matches!(name, "id" | "sample" | "single_end")
}

/// What looks wrong but may be intended (samplesheets.md §5).
fn warnings(dataset: &NewDataset) -> Vec<String> {
    let mut warnings = Vec::new();
    let value = |sample: &NewSample, column: &str| -> Option<String> {
        sample
            .metadata
            .get(column)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    for column in &dataset.columns {
        let empty = dataset
            .samples
            .iter()
            .filter(|sample| value(sample, column).is_none())
            .count();
        if empty > 0 {
            warnings.push(format!(
                "`{column}` is empty for {empty} sample{}",
                if empty == 1 { "" } else { "s" }
            ));
        }
    }
    // Comparing groups needs replicates: two or more samples per condition.
    if dataset.columns.iter().any(|column| column == "condition") {
        let mut groups: BTreeMap<String, usize> = BTreeMap::new();
        for sample in &dataset.samples {
            if let Some(condition) = value(sample, "condition") {
                *groups.entry(condition).or_default() += 1;
            }
        }
        for (condition, count) in groups {
            if count == 1 {
                warnings.push(format!(
                    "condition `{condition}` has only one sample, so it has no replicates"
                ));
            }
        }
    }
    warnings
}

/// Sample names travel far: into CSV manifests, Nextflow's `meta.id`, and
/// directory names (`results/<output>/<sample>/`) on the agent's machine.
/// A name like `../../x` must never get that far, so names are kept to a
/// safe set of characters.
fn is_valid_sample_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphanumeric()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;
    use sqlx::PgPool;

    use super::is_valid_sample_name;
    use crate::testing::*;

    #[test]
    fn sample_names_cannot_escape_a_directory() {
        for good in ["gut", "S1", "liver_2", "A-1.rep2"] {
            assert!(is_valid_sample_name(good), "{good}");
        }
        for bad in ["", "..", "../x", ".hidden", "a/b", "a b", "a,b", "-x"] {
            assert!(!is_valid_sample_name(bad), "{bad:?}");
        }
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn registers_samples_and_their_files_in_order(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = setup(&pool).await;

        let reply = register_reads(&state, agent.agent.id).await;

        assert_eq!(reply.status, StatusCode::CREATED);
        let rows: Vec<(String, i32, String)> = sqlx::query_as(
            "SELECT sample, position, uri FROM dataset_files ORDER BY sample, position",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            rows,
            vec![
                ("gut".to_string(), 0, "/data/ggal/ggal_gut_1.fq".to_string()),
                ("gut".to_string(), 1, "/data/ggal/ggal_gut_2.fq".to_string()),
            ]
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn lists_datasets_with_counts_and_location(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = setup(&pool).await;
        let older = register_reads(&state, agent.agent.id).await.json()["dataset_id"].clone();
        let file = |name: &str| json!({ "uri": format!("/data/{name}"), "digest": digest_of(name), "size": 10 });
        let body = json!({
            "name": "two samples",
            "location": { "agent_id": agent.agent.id },
            "samples": [
                { "sample": "a", "files": [file("a_1.fq"), file("a_2.fq")] },
                { "sample": "b", "files": [file("b_1.fq"), file("b_2.fq")] }
            ]
        });
        let reply = call(&state, "POST", "/api/datasets", Some(DEV_TOKEN), Some(body)).await;
        let newer = reply.json()["dataset_id"].clone();
        // `now()` is the transaction's start time, so two quick
        // registrations can tie; make the order certain.
        sqlx::query("UPDATE datasets SET created_at = now() - interval '1 minute' WHERE id = $1")
            .bind(uuid::Uuid::parse_str(older.as_str().unwrap()).unwrap())
            .execute(&pool)
            .await
            .unwrap();

        let reply = call(&state, "GET", "/api/datasets", Some(DEV_TOKEN), None).await;

        assert_eq!(reply.status, StatusCode::OK);
        let list = reply.json()["datasets"].clone();
        assert_eq!(list.as_array().unwrap().len(), 2);
        assert_eq!(list[0]["id"], newer, "newest first");
        assert_eq!(list[0]["name"], "two samples");
        assert_eq!(list[0]["samples"], 2);
        assert_eq!(list[0]["files"], 4);
        assert_eq!(list[0]["total_size"], 40);
        assert_eq!(
            list[0]["location"],
            json!({ "agent_id": agent.agent.id, "agent_name": "dev", "compute_env": ENV })
        );
        assert_eq!(list[1]["id"], older);
        assert_eq!(list[1]["samples"], 1);
        assert_eq!(list[1]["total_size"], 200);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn shows_a_dataset_its_files_and_the_runs_that_used_it(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = setup(&pool).await;
        let dataset = register_reads(&state, agent.agent.id).await.json()["dataset_id"].clone();
        let body = Some(json!({ "name": "QC", "canvas": test_canvas() }));
        let saved = call(&state, "POST", "/api/pipelines", Some(DEV_TOKEN), body).await;
        let launch = json!({
            "pipeline_version_id": saved.json()["pipeline_version_id"],
            "compute_env": ENV,
            "inputs": { "fastqc_1__reads": dataset }
        });
        let run = call(&state, "POST", "/api/runs", Some(DEV_TOKEN), Some(launch)).await;
        assert_eq!(run.status, StatusCode::CREATED, "{:?}", run.json());
        let run_id = run.json()["run_id"].clone();

        let path = format!("/api/datasets/{}", dataset.as_str().unwrap());
        let reply = call(&state, "GET", &path, Some(DEV_TOKEN), None).await;

        assert_eq!(reply.status, StatusCode::OK);
        let view = reply.json();
        assert_eq!(view["name"], "ggal reads");
        assert_eq!(view["location"]["agent_name"], "dev");
        let samples = view["samples"].as_array().unwrap();
        assert_eq!(samples.len(), 1);
        assert_eq!(samples[0]["sample"], "gut");
        let uris: Vec<&str> = samples[0]["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| file["uri"].as_str().unwrap())
            .collect();
        assert_eq!(
            uris,
            ["/data/ggal/ggal_gut_1.fq", "/data/ggal/ggal_gut_2.fq"]
        );
        assert_eq!(samples[0]["files"][0]["digest"], digest_of("ggal_gut_1.fq"));
        assert_eq!(samples[0]["files"][0]["size"], 100);
        let runs = view["runs"].as_array().unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["run_id"], run_id);
        assert_eq!(runs[0]["input"], "fastqc_1__reads");
        assert_eq!(runs[0]["state"], "running");
        assert_eq!(runs[0]["pipeline_name"], "QC");
        assert_eq!(runs[0]["pipeline_version"], 1);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn an_unknown_dataset_is_not_found(pool: PgPool) {
        let state = ui_state(&pool).await;
        let path = format!("/api/datasets/{}", uuid::Uuid::new_v4());
        let reply = call(&state, "GET", &path, Some(DEV_TOKEN), None).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
        assert_eq!(reply.json()["error"]["code"], "not_found");
        let reply = call(&state, "GET", "/api/datasets/nope", Some(DEV_TOKEN), None).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn lists_every_problem(pool: PgPool) {
        let state = ui_state(&pool).await;
        let file = json!({ "uri": "relative/a.fq", "digest": digest_of("a"), "size": 1 });
        let body = json!({
            "name": "",
            "location": { "agent_id": uuid::Uuid::new_v4() },
            "samples": [
                { "sample": "../evil", "files": [file] },
                { "sample": "s1", "files": [] },
                { "sample": "s1", "files": [] }
            ]
        });

        let reply = call(&state, "POST", "/api/datasets", Some(DEV_TOKEN), Some(body)).await;

        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        let error = &reply.json()["error"];
        assert_eq!(error["code"], "invalid_dataset");
        let details: Vec<String> = serde_json::from_value(error["details"].clone()).unwrap();
        assert_eq!(details.len(), 7, "{details:#?}");
        let has = |text: &str| details.iter().any(|detail| detail.contains(text));
        assert!(has("needs a name"));
        assert!(has("sample name `../evil`"));
        assert!(has("must be an absolute path"));
        assert!(has("sample `s1` has no files"));
        assert!(has("sample `s1` is listed more than once"));
        assert!(has("does not exist"));
    }

    /// FileRecords as a scan would leave them, on `agent`'s machine.
    async fn file_records(pool: &PgPool, agent: uuid::Uuid, paths: &[&str]) -> Vec<String> {
        let mut ids = Vec::new();
        for path in paths {
            let id: uuid::Uuid = sqlx::query_scalar(
                "INSERT INTO files (agent_id, path, size, digest, modified_at)
                 VALUES ($1, $2, 7, $3, now()) RETURNING id",
            )
            .bind(agent)
            .bind(path)
            .bind(digest_of(path))
            .fetch_one(pool)
            .await
            .unwrap();
            ids.push(id.to_string());
        }
        ids
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn creates_a_dataset_from_file_records_with_metadata(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = setup(&pool).await;
        let ids = file_records(
            &pool,
            agent.agent.id,
            &["/d/wt_R1.fq", "/d/wt_R2.fq", "/d/ko_R1.fq", "/d/ko_R2.fq"],
        )
        .await;
        // Grid order, not name order: wt before ko.
        let body = json!({
            "name": "Knockout",
            "location": { "agent_id": agent.agent.id },
            "columns": ["condition", "batch"],
            "samples": [
                { "sample": "wt", "files": [{ "file_id": ids[0] }, { "file_id": ids[1] }],
                  "metadata": { "condition": "control", "batch": " " } },
                { "sample": "ko", "files": [{ "file_id": ids[2] }, { "file_id": ids[3] }],
                  "metadata": { "condition": "knockout", "batch": "b1" } }
            ]
        });
        let reply = call(&state, "POST", "/api/datasets", Some(DEV_TOKEN), Some(body)).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.json());

        let path = format!(
            "/api/datasets/{}",
            reply.json()["dataset_id"].as_str().unwrap()
        );
        let view = call(&state, "GET", &path, Some(DEV_TOKEN), None)
            .await
            .json();
        assert_eq!(view["columns"], json!(["condition", "batch"]));
        assert_eq!(view["samples"][0]["sample"], "wt");
        // The blank cell isn't stored.
        assert_eq!(
            view["samples"][0]["metadata"],
            json!({ "condition": "control" })
        );
        assert_eq!(view["samples"][1]["metadata"]["batch"], "b1");
        let wt = &view["samples"][0]["files"];
        assert_eq!(wt[0]["uri"], "/d/wt_R1.fq");
        assert_eq!(wt[0]["file_id"], ids[0]);
        assert_eq!(wt[0]["digest"], digest_of("/d/wt_R1.fq"));
        assert_eq!(wt[1]["size"], 7);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn check_lists_errors_and_warnings_without_creating_anything(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = setup(&pool).await;
        let other = create_agent(&pool, ENV, "other").await;
        let mine = file_records(&pool, agent.agent.id, &["/d/a.fq", "/d/b.fq", "/d/c.fq"]).await;
        let theirs = file_records(&pool, other.agent.id, &["/elsewhere/x.fq"]).await;
        let body = json!({
            "name": "Check me",
            "location": { "agent_id": agent.agent.id },
            "columns": ["condition", "id", "condition"],
            "samples": [
                { "sample": "a", "files": [{ "file_id": mine[0] }], "metadata": { "condition": "treated" } },
                { "sample": "b", "files": [{ "file_id": mine[1] }, { "file_id": mine[0] }],
                  "metadata": { "condition": "control", "colour": "red" } },
                { "sample": "c", "files": [{ "file_id": theirs[0] }],
                  "metadata": { "condition": "control" } },
                { "sample": "d", "files": [{ "file_id": uuid::Uuid::new_v4() }] }
            ]
        });

        let reply = call(
            &state,
            "POST",
            "/api/datasets/check",
            Some(DEV_TOKEN),
            Some(body),
        )
        .await;

        assert_eq!(reply.status, StatusCode::OK);
        let errors: Vec<String> = serde_json::from_value(reply.json()["errors"].clone()).unwrap();
        let has = |text: &str| errors.iter().any(|error| error.contains(text));
        assert!(has("all single-end or all paired"), "{errors:#?}");
        assert!(has("`colour`, which is not a column"), "{errors:#?}");
        assert!(has("column `id` must start"), "{errors:#?}");
        assert!(
            has("column `condition` is listed more than once"),
            "{errors:#?}"
        );
        assert!(has("on another agent's machine"), "{errors:#?}");
        assert!(has("was not found by any scan"), "{errors:#?}");
        assert!(has("/d/a.fq is used 2 times"), "{errors:#?}");
        assert_eq!(errors.len(), 7, "{errors:#?}");
        let warnings: Vec<String> =
            serde_json::from_value(reply.json()["warnings"].clone()).unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("condition `treated` has only one sample"))
        );
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("`condition` is empty for 1 sample"))
        );

        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM datasets")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn column_names() {
        for good in ["condition", "batch_2", "Replicate"] {
            assert!(super::is_valid_column(good), "{good}");
        }
        for bad in [
            "",
            "id",
            "sample",
            "single_end",
            "2nd",
            "_x",
            "a-b",
            "a b",
            &"x".repeat(33),
        ] {
            assert!(!super::is_valid_column(bad), "{bad:?}");
        }
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_malformed_digest_is_refused(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = setup(&pool).await;
        let body = json!({
            "name": "reads",
            "location": { "agent_id": agent.agent.id },
            "samples": [{ "sample": "gut", "files": [
                { "uri": "/data/a.fq", "digest": "md5:abc", "size": 1 }
            ] }]
        });
        let reply = call(&state, "POST", "/api/datasets", Some(DEV_TOKEN), Some(body)).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.json()["error"]["code"], "invalid_request");
    }
}
