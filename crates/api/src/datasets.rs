//! Registering datasets (docs/design/api.md, "Datasets and input digests"):
//!
//! ```text
//! POST /api/datasets { name, location: { agent_id }, samples: [
//!     { sample: "gut", files: [ { uri: "/data/ggal/ggal_gut_1.fq", digest: "sha256:…", size: 691873 }, … ] } ] }
//!   → 201 { dataset_id }
//! ```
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
//! the digests come from whoever registers the dataset: in P0c the
//! `scripts/register-dataset.sh` stand-in, which runs `sha256sum`; from P1
//! the agent itself, through the inventory flow.

use std::collections::BTreeSet;

use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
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
        .route("/api/datasets/{id}", get(dataset))
}

/// This module's part of the OpenAPI description (`crate::openapi`).
#[derive(OpenApi)]
#[openapi(paths(create_dataset, list_datasets, dataset))]
pub(crate) struct Docs;

#[derive(Debug, Deserialize, ToSchema)]
struct NewDataset {
    name: String,
    location: Location,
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
    files: Vec<NewFile>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewFile {
    uri: String,
    /// Parsed while reading the body: a malformed digest is refused before
    /// the handler runs.
    digest: Digest,
    size: u64,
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
        (status = 422, description = "`invalid_dataset`: an unknown agent, no samples, or a repeated sample or file", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn create_dataset(
    State(state): State<AppState>,
    _user: User,
    body: Result<Json<NewDataset>, JsonRejection>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let Json(dataset) = body?;

    let mut problems = check(&dataset);
    let agent_known: Option<Uuid> = sqlx::query_scalar("SELECT id FROM agents WHERE id = $1")
        .bind(dataset.location.agent_id)
        .fetch_optional(&state.pool)
        .await?;
    if agent_known.is_none() {
        problems.push(format!(
            "agent {} does not exist",
            dataset.location.agent_id
        ));
    }
    if !problems.is_empty() {
        let count = problems.len();
        return Err(ApiError::unprocessable(
            "invalid_dataset",
            format!(
                "the dataset has {count} problem{}",
                if count == 1 { "" } else { "s" }
            ),
            problems.into(),
        ));
    }

    // The dataset and all its files, or nothing.
    let mut tx = state.pool.begin().await?;
    let dataset_id: Uuid =
        sqlx::query_scalar("INSERT INTO datasets (name, agent_id) VALUES ($1, $2) RETURNING id")
            .bind(dataset.name.trim())
            .bind(dataset.location.agent_id)
            .fetch_one(&mut *tx)
            .await?;
    for sample in &dataset.samples {
        for (position, file) in sample.files.iter().enumerate() {
            sqlx::query(
                "INSERT INTO dataset_files (dataset_id, sample, position, uri, digest, size)
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(dataset_id)
            .bind(&sample.sample)
            .bind(i32::try_from(position).map_err(anyhow::Error::from)?)
            .bind(&file.uri)
            .bind(file.digest.to_string())
            .bind(i64::try_from(file.size).map_err(anyhow::Error::from)?)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(Created { dataset_id })))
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
    /// By sample name, each with its files in order (R1 before R2).
    samples: Vec<SampleView>,
    /// The runs that read this dataset, newest first (provenance,
    /// UX §4.6).
    runs: Vec<RunUse>,
}

#[derive(Debug, Serialize, ToSchema)]
struct SampleView {
    sample: String,
    files: Vec<FileView>,
}

#[derive(Debug, Serialize, ToSchema)]
struct FileView {
    uri: String,
    digest: String,
    size: i64,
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
        #[sqlx(flatten)]
        location: LocationView,
    }
    let row: Option<Row> = sqlx::query_as(concat!(
        "SELECT d.name, ",
        rfc3339!("d.created_at"),
        " AS created_at, d.agent_id, a.name AS agent_name, a.compute_env
         FROM datasets d JOIN agents a ON a.id = d.agent_id
         WHERE d.id = $1"
    ))
    .bind(dataset_id)
    .fetch_optional(&state.pool)
    .await?;
    let row = row.ok_or_else(|| ApiError::not_found("dataset"))?;

    let files: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT sample, uri, digest, size FROM dataset_files
         WHERE dataset_id = $1 ORDER BY sample, position",
    )
    .bind(dataset_id)
    .fetch_all(&state.pool)
    .await?;
    // Rows arrive sorted by sample, so a sample's files are consecutive:
    // start a new sample whenever the name changes.
    let mut samples: Vec<SampleView> = Vec::new();
    for (sample, uri, digest, size) in files {
        let file = FileView { uri, digest, size };
        match samples.last_mut() {
            Some(last) if last.sample == sample => last.files.push(file),
            _ => samples.push(SampleView {
                sample,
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
            // P0c datasets are on an agent's disk, so a URI is an absolute
            // path there. Relative to what, otherwise?
            if !file.uri.starts_with('/') {
                problems.push(format!(
                    "file `{}` of sample `{name}` must be an absolute path",
                    file.uri
                ));
            }
        }
    }
    problems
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
