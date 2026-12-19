//! Checking, saving and reading back pipelines (docs/design/api.md,
//! docs/UX.md §6):
//!
//! ```text
//! POST /api/validate                { canvas }                 → 200 { valid: true }, or 422 with every problem
//! POST /api/pipelines               { name, canvas, layout? }  → 201 { pipeline_id, pipeline_version_id, version }
//! GET  /api/pipelines               → 200 { pipelines: [ { id, name, latest_version, updated_at, … } ] }
//! GET  /api/pipelines/{id}          → 200 { id, name, created_at, versions: [ … ] }
//! GET  /api/pipeline-versions/{id}  → 200 { canvas, layout, run_inputs, … }
//! ```
//!
//! Validate stores nothing: the canvas editor calls it on every change to
//! highlight broken nodes. Saving validates too and then stores the canvas
//! as a new, **immutable** version of the named pipeline: a run records
//! the exact version it ran, so changing a pipeline means a new version,
//! never an edit.
//!
//! The layout (where the builder drew each node, UX §7 D1) is saved beside
//! the canvas, never inside it: the compiler doesn't see it, so moving a
//! box can't change what runs.

use std::collections::BTreeMap;

use axum::extract::rejection::{JsonRejection, PathRejection};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use compiler::canvas::Canvas;
use compiler::execution_plan::{ExecutionPlan, JobId};
use compiler::pipeline_graph::PipelineGraph;
use compiler::spec::SpecRegistry;
use compiler::validate::{ValidationError, validate};
use protocol::job::{InputSource, JobInput};
use protocol::types::{Cardinality, SemanticType};
use serde::{Deserialize, Serialize};
use sqlx::types::Json as JsonColumn;
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::error::{ApiError, ErrorBody};
use crate::users::User;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/validate", post(validate_canvas))
        // One path, two methods: GET lists, POST saves.
        .route("/api/pipelines", get(list_pipelines).post(create_pipeline))
        .route("/api/pipelines/{id}", get(pipeline))
        .route("/api/pipeline-versions/{id}", get(pipeline_version))
}

/// This module's part of the OpenAPI description (`crate::openapi`).
#[derive(OpenApi)]
#[openapi(
    paths(
        validate_canvas,
        create_pipeline,
        list_pipelines,
        pipeline,
        pipeline_version
    ),
    components(schemas(ValidationError))
)]
pub(crate) struct Docs;

/// `canvas` is typed: a body that isn't canvas-shaped (a misspelled
/// field, a missing `edges`) is refused while parsing, as
/// `invalid_request`, before validation even starts.
#[derive(Deserialize, ToSchema)]
struct ValidateRequest {
    canvas: Canvas,
}

#[derive(Serialize, ToSchema)]
struct Valid {
    valid: bool,
}

#[utoipa::path(
    post,
    path = "/api/validate",
    tag = "pipelines",
    request_body = ValidateRequest,
    responses(
        (status = 200, description = "The canvas is valid", body = Valid),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 422, description = "`invalid_pipeline`: every problem in `details`, each a `ValidationError` plus a `message`", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn validate_canvas(
    State(state): State<AppState>,
    _user: User,
    body: Result<Json<ValidateRequest>, JsonRejection>,
) -> Result<Json<Valid>, ApiError> {
    let Json(request) = body?;
    check(&request.canvas, &state.registry)?;
    Ok(Json(Valid { valid: true }))
}

/// Validate a canvas, turning a failure into the API's `422`.
pub(crate) fn check(canvas: &Canvas, registry: &SpecRegistry) -> Result<PipelineGraph, ApiError> {
    validate(canvas, registry).map_err(|errors| invalid_pipeline(&errors))
}

/// `422 invalid_pipeline`, with every validation error in `details`: its
/// fields (typed, from `ValidationError`'s `Serialize`) plus a readable
/// `message`, so the frontend can mark each broken node and show why.
fn invalid_pipeline(errors: &[ValidationError]) -> ApiError {
    let details: Vec<serde_json::Value> = errors
        .iter()
        .map(|error| {
            let mut detail = serde_json::to_value(error).expect("validation errors serialize");
            detail["message"] = error.to_string().into();
            detail
        })
        .collect();
    let count = errors.len();
    let problems = if count == 1 { "problem" } else { "problems" };
    ApiError::unprocessable(
        "invalid_pipeline",
        format!("the pipeline has {count} {problems}"),
        details.into(),
    )
}

/// The run inputs of a valid pipeline: the input ports nothing on the
/// canvas feeds, keyed by data name (`fastqc_1__reads`). Launch matches a
/// request's datasets against these, and the builder and launch dialog
/// show them, so both come from this one function.
pub(crate) fn run_inputs(plan: &ExecutionPlan) -> BTreeMap<String, JobInput> {
    // A Reference step's outputs come from its genome list, not from a
    // dataset (docs/design/quantification.md §2), so they aren't asked for.
    let references = plan.pipeline().reference_files();
    (0..plan.jobs().len())
        .flat_map(|index| plan.interface(JobId(index)).inputs)
        .filter(|input| matches!(input.source, InputSource::Run { .. }))
        .filter(|input| !references.contains_key(&input.name))
        .map(|input| (input.name.clone(), input))
        .collect()
}

/// Where the builder drew each node: node id → position. Optional on save.
/// It is never a reason to refuse a save (UX §7 D1): positions for nodes
/// that aren't on the canvas are dropped, and nodes without one are placed
/// by the UI.
pub(crate) type Layout = BTreeMap<String, Position>;

/// React Flow's coordinates: pixels from the canvas origin, fractions
/// allowed.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, ToSchema)]
pub(crate) struct Position {
    x: f64,
    y: f64,
}

#[derive(Deserialize, ToSchema)]
struct CreatePipeline {
    name: String,
    canvas: Canvas,
    #[serde(default)]
    // utoipa can't see through a type alias, so the schema names the type.
    #[schema(value_type = Option<BTreeMap<String, Position>>)]
    layout: Option<Layout>,
}

#[derive(Serialize, ToSchema)]
#[schema(as = PipelineCreated)]
struct Created {
    pipeline_id: Uuid,
    pipeline_version_id: Uuid,
    version: i32,
}

#[utoipa::path(
    post,
    path = "/api/pipelines",
    tag = "pipelines",
    request_body = CreatePipeline,
    responses(
        (status = 201, description = "Saved as a new version", body = Created),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 422, description = "`invalid_pipeline` (as for validate) or `invalid_name`", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn create_pipeline(
    State(state): State<AppState>,
    _user: User,
    body: Result<Json<CreatePipeline>, JsonRejection>,
) -> Result<(StatusCode, Json<Created>), ApiError> {
    let Json(request) = body?;
    let name = request.name.trim();
    if name.is_empty() {
        return Err(ApiError::client(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_request",
            "a pipeline needs a name",
        ));
    }
    // Only a valid canvas is ever stored, so every stored version can be
    // launched (as long as its nodes stay published, which they do).
    check(&request.canvas, &state.registry)?;
    let layout = request.layout.map(|mut layout| {
        // `retain` keeps only the entries the closure says yes to.
        layout.retain(|node, _| request.canvas.nodes.iter().any(|n| &n.id == node));
        layout
    });

    let mut tx = state.pool.begin().await?;
    // Create the pipeline the first time its name is used. `DO NOTHING`
    // rather than "look, then insert": two first saves at once can't both
    // insert, because the unique index decides.
    sqlx::query(
        "INSERT INTO pipelines (name) VALUES ($1)
         ON CONFLICT (project_id, name) DO NOTHING",
    )
    .bind(name)
    .execute(&mut *tx)
    .await?;
    // Lock the pipeline's row, so two saves at once number their versions
    // one after the other instead of both picking the same next number.
    let pipeline_id: Uuid = sqlx::query_scalar(
        "SELECT id FROM pipelines WHERE project_id IS NULL AND name = $1 FOR UPDATE",
    )
    .bind(name)
    .fetch_one(&mut *tx)
    .await?;
    let (pipeline_version_id, version): (Uuid, i32) = sqlx::query_as(
        "INSERT INTO pipeline_versions (pipeline_id, version, canvas, layout)
         SELECT $1, COALESCE(max(version), 0) + 1, $2, $3 FROM pipeline_versions WHERE pipeline_id = $1
         RETURNING id, version",
    )
    .bind(pipeline_id)
    .bind(JsonColumn(&request.canvas))
    // An `Option` binds as SQL NULL when it is `None`.
    .bind(layout.map(JsonColumn))
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok((
        StatusCode::CREATED,
        Json(Created {
            pipeline_id,
            pipeline_version_id,
            version,
        }),
    ))
}

// ---------------------------------------------------------------------------
// Reading back

#[derive(Debug, Serialize, ToSchema)]
struct PipelineList {
    pipelines: Vec<PipelineSummary>,
}

/// A row of the pipelines list (UX §4.4): enough to open the latest
/// version without another request.
#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct PipelineSummary {
    id: Uuid,
    name: String,
    latest_version: i32,
    latest_version_id: Uuid,
    /// When the latest version was saved.
    updated_at: String,
}

/// Most recently saved first. Every stored pipeline has at least one
/// version (both are written in one transaction), so the inner join drops
/// nothing.
#[utoipa::path(
    get,
    path = "/api/pipelines",
    tag = "pipelines",
    responses(
        (status = 200, description = "Most recently saved first", body = PipelineList),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn list_pipelines(
    State(state): State<AppState>,
    _user: User,
) -> Result<Json<PipelineList>, ApiError> {
    // `DISTINCT ON (p.id)` keeps the first row per pipeline in the
    // `ORDER BY`, which is its highest version.
    let pipelines: Vec<PipelineSummary> = sqlx::query_as(concat!(
        "SELECT id, name, latest_version, latest_version_id, ",
        rfc3339!("saved_at"),
        " AS updated_at FROM (
             SELECT DISTINCT ON (p.id) p.id, p.name, v.version AS latest_version,
                    v.id AS latest_version_id, v.created_at AS saved_at
             FROM pipelines p JOIN pipeline_versions v ON v.pipeline_id = p.id
             WHERE p.project_id IS NULL
             ORDER BY p.id, v.version DESC
         ) latest
         ORDER BY saved_at DESC, name"
    ))
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(PipelineList { pipelines }))
}

#[derive(Debug, Serialize, ToSchema)]
struct PipelineView {
    id: Uuid,
    name: String,
    created_at: String,
    /// Newest first, for the builder's version picker.
    versions: Vec<VersionSummary>,
}

#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct VersionSummary {
    id: Uuid,
    version: i32,
    created_at: String,
}

#[utoipa::path(
    get,
    path = "/api/pipelines/{id}",
    tag = "pipelines",
    params(("id" = Uuid, Path, description = "The pipeline's id")),
    responses(
        (status = 200, body = PipelineView),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 404, description = "No such pipeline", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn pipeline(
    State(state): State<AppState>,
    _user: User,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<PipelineView>, ApiError> {
    let Path(pipeline_id) = id?;
    let row: Option<(String, String)> = sqlx::query_as(concat!(
        "SELECT name, ",
        rfc3339!("created_at"),
        " FROM pipelines WHERE id = $1"
    ))
    .bind(pipeline_id)
    .fetch_optional(&state.pool)
    .await?;
    let (name, created_at) = row.ok_or_else(|| ApiError::not_found("pipeline"))?;

    let versions: Vec<VersionSummary> = sqlx::query_as(concat!(
        "SELECT id, version, ",
        rfc3339!("created_at"),
        " AS created_at FROM pipeline_versions WHERE pipeline_id = $1 ORDER BY version DESC"
    ))
    .bind(pipeline_id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(PipelineView {
        id: pipeline_id,
        name,
        created_at,
        versions,
    }))
}

/// One version, as the builder opens it and the launch dialog reads it.
#[derive(Debug, Serialize, ToSchema)]
struct PipelineVersionView {
    id: Uuid,
    pipeline_id: Uuid,
    pipeline_name: String,
    version: i32,
    created_at: String,
    canvas: Canvas,
    /// `null` when the version was saved without one.
    // utoipa can't see through a type alias, so the schema names the type.
    #[schema(value_type = Option<BTreeMap<String, Position>>)]
    layout: Option<Layout>,
    /// What a launch must supply, one per unconnected input port, so the
    /// launch dialog can ask for a dataset of the right kind.
    run_inputs: Vec<RunInputView>,
}

#[derive(Debug, Serialize, ToSchema)]
struct RunInputView {
    /// The key a launch request uses: `fastqc_1__reads`.
    name: String,
    node: String,
    port: String,
    #[serde(rename = "type")]
    ty: SemanticType,
    cardinality: Cardinality,
}

#[utoipa::path(
    get,
    path = "/api/pipeline-versions/{id}",
    tag = "pipelines",
    params(("id" = Uuid, Path, description = "The pipeline version's id")),
    responses(
        (status = 200, body = PipelineVersionView),
        (status = 400, description = "The request isn't shaped right", body = ErrorBody),
        (status = 404, description = "No such pipeline version", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn pipeline_version(
    State(state): State<AppState>,
    _user: User,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<PipelineVersionView>, ApiError> {
    let Path(version_id) = id?;
    type Row = (
        Uuid,
        String,
        i32,
        String,
        JsonColumn<Canvas>,
        Option<JsonColumn<Layout>>,
    );
    let row: Option<Row> = sqlx::query_as(concat!(
        "SELECT v.pipeline_id, p.name, v.version, ",
        rfc3339!("v.created_at"),
        ", v.canvas, v.layout
         FROM pipeline_versions v JOIN pipelines p ON p.id = v.pipeline_id
         WHERE v.id = $1"
    ))
    .bind(version_id)
    .fetch_optional(&state.pool)
    .await?;
    let (pipeline_id, pipeline_name, version, created_at, JsonColumn(canvas), layout) =
        row.ok_or_else(|| ApiError::not_found("pipeline version"))?;

    // Stored versions validated when they were saved, and nodes stay
    // published, so this succeeds; if the rules ever tighten, the error
    // says which nodes no longer validate.
    let pipeline = check(&canvas, &state.registry)?;
    let run_inputs = run_inputs(&ExecutionPlan::build(pipeline))
        .into_values()
        .map(|input| {
            let InputSource::Run { node, port } = input.source else {
                unreachable!("run_inputs keeps only run inputs");
            };
            RunInputView {
                name: input.name,
                node,
                port,
                ty: input.ty,
                cardinality: input.cardinality,
            }
        })
        .collect();

    Ok(Json(PipelineVersionView {
        id: version_id,
        pipeline_id,
        pipeline_name,
        version,
        created_at,
        canvas,
        layout: layout.map(|JsonColumn(layout)| layout),
        run_inputs,
    }))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;
    use sqlx::PgPool;

    use crate::testing::*;

    #[sqlx::test(migrations = "./migrations")]
    async fn ui_endpoints_need_the_development_token(pool: PgPool) {
        let state = ui_state(&pool).await;
        let agent = setup(&pool).await;
        let body = Some(json!({ "canvas": test_canvas() }));
        for token in [None, Some("wrong"), Some(agent.token.as_str())] {
            let reply = call(&state, "POST", "/api/validate", token, body.clone()).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "token {token:?}");
            assert_eq!(reply.json()["error"]["code"], "unauthorized");
        }
        // And the development token doesn't open the agent endpoints.
        let reply = call(
            &state,
            "POST",
            "/api/agent/lease",
            Some(DEV_TOKEN),
            Some(json!({ "agent_version": "0.1.0" })),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);

        // A server started without a development token lets nobody in.
        let closed = bare_state(&pool);
        let reply = call(&closed, "POST", "/api/validate", Some(DEV_TOKEN), body).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn validate_accepts_the_test_canvas(pool: PgPool) {
        let state = ui_state(&pool).await;
        let body = Some(json!({ "canvas": test_canvas() }));
        let reply = call(&state, "POST", "/api/validate", Some(DEV_TOKEN), body).await;
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(reply.json(), json!({ "valid": true }));
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn validate_lists_every_problem_typed(pool: PgPool) {
        let state = ui_state(&pool).await;
        let canvas = json!({
            "nodes": [
                { "id": "fastqc_1", "spec": "fastqc", "version": "9.9.9" },
                { "id": "multiqc_1", "spec": "multiqc", "version": "0.1.0" }
            ],
            "edges": [
                { "from": { "node": "ghost", "port": "zip" },
                  "to": { "node": "multiqc_1", "port": "multiqc_files" } }
            ]
        });
        let body = Some(json!({ "canvas": canvas }));
        let reply = call(&state, "POST", "/api/validate", Some(DEV_TOKEN), body).await;

        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        let error = &reply.json()["error"];
        assert_eq!(error["code"], "invalid_pipeline");
        assert_eq!(error["message"], "the pipeline has 2 problems");
        assert_eq!(error["details"][0]["code"], "unknown_spec");
        assert_eq!(error["details"][0]["node"], "fastqc_1");
        assert_eq!(error["details"][0]["version"], "9.9.9");
        assert!(
            error["details"][0]["message"]
                .as_str()
                .unwrap()
                .contains("does not exist")
        );
        assert_eq!(error["details"][1]["code"], "unknown_node");
        assert_eq!(error["details"][1]["node"], "ghost");
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_body_that_is_not_a_canvas_is_an_invalid_request(pool: PgPool) {
        let state = ui_state(&pool).await;
        let body = Some(json!({ "canvas": { "nodes": [], "edgse": [] } }));
        let reply = call(&state, "POST", "/api/validate", Some(DEV_TOKEN), body).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.json()["error"]["code"], "invalid_request");
        assert!(
            reply.json()["error"]["message"]
                .as_str()
                .unwrap()
                .contains("edgse")
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn saving_again_makes_a_new_version(pool: PgPool) {
        let state = ui_state(&pool).await;
        let save = || Some(json!({ "name": "QC", "canvas": test_canvas() }));
        let first = call(&state, "POST", "/api/pipelines", Some(DEV_TOKEN), save()).await;
        assert_eq!(first.status, StatusCode::CREATED);
        assert_eq!(first.json()["version"], 1);
        let second = call(&state, "POST", "/api/pipelines", Some(DEV_TOKEN), save()).await;
        assert_eq!(second.json()["version"], 2);
        assert_eq!(first.json()["pipeline_id"], second.json()["pipeline_id"]);
        assert_ne!(
            first.json()["pipeline_version_id"],
            second.json()["pipeline_version_id"]
        );

        let other = Some(json!({ "name": "Other", "canvas": test_canvas() }));
        let other = call(&state, "POST", "/api/pipelines", Some(DEV_TOKEN), other).await;
        assert_eq!(other.json()["version"], 1);
        assert_ne!(other.json()["pipeline_id"], first.json()["pipeline_id"]);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn an_invalid_pipeline_is_not_stored(pool: PgPool) {
        let state = ui_state(&pool).await;
        let mut canvas = test_canvas();
        canvas["nodes"][0]["version"] = json!("9.9.9");
        let body = Some(json!({ "name": "QC", "canvas": canvas }));
        let reply = call(&state, "POST", "/api/pipelines", Some(DEV_TOKEN), body).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);

        let blank = Some(json!({ "name": "  ", "canvas": test_canvas() }));
        let reply = call(&state, "POST", "/api/pipelines", Some(DEV_TOKEN), blank).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);

        let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM pipelines")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, 0);
    }

    async fn save(state: &crate::AppState, body: serde_json::Value) -> serde_json::Value {
        let reply = call(state, "POST", "/api/pipelines", Some(DEV_TOKEN), Some(body)).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.json());
        reply.json()
    }

    async fn get(state: &crate::AppState, uri: &str) -> serde_json::Value {
        let reply = call(state, "GET", uri, Some(DEV_TOKEN), None).await;
        assert_eq!(reply.status, StatusCode::OK, "{uri}");
        reply.json()
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn a_saved_version_reads_back_with_its_layout_and_run_inputs(pool: PgPool) {
        let state = ui_state(&pool).await;
        let layout = json!({
            "fastqc_1": { "x": 230.5, "y": 50.0 },
            "multiqc_1": { "x": 520.0, "y": 50.0 },
            "deleted_step": { "x": 0.0, "y": 0.0 }
        });
        let saved = save(
            &state,
            json!({ "name": "QC", "canvas": test_canvas(), "layout": layout }),
        )
        .await;

        let id = saved["pipeline_version_id"].as_str().unwrap();
        let version = get(&state, &format!("/api/pipeline-versions/{id}")).await;
        assert_eq!(version["pipeline_id"], saved["pipeline_id"]);
        assert_eq!(version["pipeline_name"], "QC");
        assert_eq!(version["version"], 1);
        // The canvas comes back as stored, parameters included.
        assert_eq!(version["canvas"], test_canvas());
        // Positions of nodes that aren't on the canvas are dropped.
        assert_eq!(
            version["layout"],
            json!({
                "fastqc_1": { "x": 230.5, "y": 50.0 },
                "multiqc_1": { "x": 520.0, "y": 50.0 }
            })
        );
        // FastQC's reads are fed by nothing, so a launch supplies them;
        // MultiQC's reports come from FastQC.
        assert_eq!(
            version["run_inputs"],
            json!([{
                "name": "fastqc_1__reads",
                "node": "fastqc_1",
                "port": "reads",
                "type": { "format": "fastq", "paired": true },
                "cardinality": "per_sample"
            }])
        );
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn layout_is_optional_and_never_part_of_the_canvas(pool: PgPool) {
        let state = ui_state(&pool).await;
        let saved = save(&state, json!({ "name": "QC", "canvas": test_canvas() })).await;
        let id = saved["pipeline_version_id"].as_str().unwrap();
        let version = get(&state, &format!("/api/pipeline-versions/{id}")).await;
        assert_eq!(version["layout"], json!(null));

        // A position inside a canvas node is still refused: the canvas is
        // exactly what the compiler reads.
        let mut canvas = test_canvas();
        canvas["nodes"][0]["position"] = json!({ "x": 1, "y": 2 });
        let body = Some(json!({ "name": "QC", "canvas": canvas }));
        let reply = call(&state, "POST", "/api/pipelines", Some(DEV_TOKEN), body).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.json()["error"]["code"], "invalid_request");

        // A layout that isn't positions is a malformed request too.
        let body = Some(json!({
            "name": "QC",
            "canvas": test_canvas(),
            "layout": { "fastqc_1": { "x": "left" } }
        }));
        let reply = call(&state, "POST", "/api/pipelines", Some(DEV_TOKEN), body).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.json()["error"]["code"], "invalid_request");
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn pipelines_list_their_latest_version_most_recent_first(pool: PgPool) {
        let state = ui_state(&pool).await;
        assert_eq!(
            get(&state, "/api/pipelines").await,
            json!({ "pipelines": [] })
        );

        let first = save(&state, json!({ "name": "QC", "canvas": test_canvas() })).await;
        save(&state, json!({ "name": "Other", "canvas": test_canvas() })).await;
        let latest = save(&state, json!({ "name": "QC", "canvas": test_canvas() })).await;

        let list = get(&state, "/api/pipelines").await;
        let pipelines = list["pipelines"].as_array().unwrap();
        assert_eq!(pipelines.len(), 2);
        // QC was saved last, so it comes first, at its second version.
        assert_eq!(pipelines[0]["name"], "QC");
        assert_eq!(pipelines[0]["id"], first["pipeline_id"]);
        assert_eq!(pipelines[0]["latest_version"], 2);
        assert_eq!(
            pipelines[0]["latest_version_id"],
            latest["pipeline_version_id"]
        );
        assert!(pipelines[0]["updated_at"].as_str().unwrap().ends_with('Z'));
        assert_eq!(pipelines[1]["name"], "Other");
        assert_eq!(pipelines[1]["latest_version"], 1);

        let id = first["pipeline_id"].as_str().unwrap();
        let pipeline = get(&state, &format!("/api/pipelines/{id}")).await;
        assert_eq!(pipeline["name"], "QC");
        let versions = pipeline["versions"].as_array().unwrap();
        let numbers: Vec<_> = versions.iter().map(|v| v["version"].clone()).collect();
        assert_eq!(numbers, [json!(2), json!(1)], "newest first");
        assert_eq!(versions[0]["id"], latest["pipeline_version_id"]);
        assert_eq!(versions[1]["id"], first["pipeline_version_id"]);
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn unknown_pipelines_and_versions_are_404(pool: PgPool) {
        let state = ui_state(&pool).await;
        let missing = uuid::Uuid::new_v4();
        for uri in [
            format!("/api/pipelines/{missing}"),
            format!("/api/pipeline-versions/{missing}"),
        ] {
            let reply = call(&state, "GET", &uri, Some(DEV_TOKEN), None).await;
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "{uri}");
            assert_eq!(reply.json()["error"]["code"], "not_found");
        }
        let reply = call(
            &state,
            "GET",
            "/api/pipelines/not-a-uuid",
            Some(DEV_TOKEN),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        // And reading needs the development token, like every UI endpoint.
        let reply = call(&state, "GET", "/api/pipelines", None, None).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
}
