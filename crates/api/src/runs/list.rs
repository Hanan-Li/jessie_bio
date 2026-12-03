//! The runs list (docs/UX.md §4.2, §11 step 7):
//!
//! ```text
//! GET /api/runs?state=running → 200 { runs: [ { run_id, state, pipeline_name, steps, datasets, … } ] }
//! ```
//!
//! A file of its own (the module `runs::list`), because `runs.rs` is long
//! already. Everything a row shows comes from one query, so a page of runs
//! is one round trip to the database.

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::types::Json as JsonColumn;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::error::{ApiError, ErrorBody};
use crate::queue::RunState;
use crate::users::User;

/// Newest runs only: enough for the list until it gets paging.
const LIMIT: i64 = 100;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(super) struct ListQuery {
    /// Only runs in this state.
    #[param(value_type = Option<RunState>)]
    state: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct RunList {
    runs: Vec<RunSummary>,
}

#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct RunSummary {
    run_id: Uuid,
    /// Read as text, then turned into the enum by its `TryFrom<String>`.
    #[sqlx(try_from = "String")]
    state: RunState,
    created_at: String,
    finished_at: Option<String>,
    pipeline_version_id: Option<Uuid>,
    pipeline_id: Option<Uuid>,
    pipeline_name: Option<String>,
    pipeline_version: Option<i32>,
    /// From its jobs (every job of a run is in the same environment).
    compute_env: Option<String>,
    /// The datasets it read, by run input.
    /// (Stored as JSON; described as the list it is.)
    #[schema(value_type = Vec<RunDataset>)]
    datasets: JsonColumn<Vec<RunDataset>>,
    /// How many steps are in each state. A step's state is its job's
    /// (docs/UX.md §5.1), so these are the jobs' node counts summed by
    /// job state. Steps in none of the three are waiting (blocked or
    /// queued), skipped or cancelled.
    #[sqlx(flatten)]
    steps: StepCounts,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
struct RunDataset {
    input: String,
    dataset_id: Uuid,
    name: String,
}

#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct StepCounts {
    total: i64,
    succeeded: i64,
    /// In a leased job. A running run with none here is waiting for an
    /// agent.
    running: i64,
    failed: i64,
}

#[utoipa::path(
    get,
    path = "/api/runs",
    tag = "runs",
    params(ListQuery),
    responses(
        (status = 200, description = "Newest first, at most 100", body = RunList),
        (status = 400, description = "An unknown `state`", body = ErrorBody),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
pub(super) async fn list_runs(
    State(state): State<AppState>,
    _user: User,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<RunList>, ApiError> {
    let Query(query) = query.map_err(|rejection| {
        ApiError::client(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            rejection.body_text(),
        )
    })?;
    if let Some(wanted) = &query.state
        && wanted.parse::<RunState>().is_err()
    {
        let states: Vec<&str> = RunState::ALL.iter().map(|state| state.as_str()).collect();
        return Err(ApiError::client(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            format!("`state` must be one of {}", states.join(", ")),
        ));
    }

    // `LATERAL` lets each subquery use the run of its own row: one for the
    // step counts, one for the datasets. `cardinality` is an array's
    // length (0 for an empty one, where `array_length` gives NULL).
    let runs: Vec<RunSummary> = sqlx::query_as(concat!(
        "SELECT r.id AS run_id, r.state, ",
        rfc3339!("r.created_at"),
        " AS created_at, ",
        rfc3339!("r.finished_at"),
        " AS finished_at, r.pipeline_version_id, p.id AS pipeline_id, p.name AS pipeline_name,
                v.version AS pipeline_version, s.compute_env, d.datasets,
                s.total, s.succeeded, s.running, s.failed
         FROM runs r
         LEFT JOIN pipeline_versions v ON v.id = r.pipeline_version_id
         LEFT JOIN pipelines p ON p.id = v.pipeline_id
         CROSS JOIN LATERAL (
             SELECT min(j.compute_env) AS compute_env,
                    COALESCE(sum(cardinality(j.nodes)), 0)::BIGINT AS total,
                    COALESCE(sum(cardinality(j.nodes)) FILTER (WHERE j.state = 'succeeded'), 0)::BIGINT AS succeeded,
                    COALESCE(sum(cardinality(j.nodes)) FILTER (WHERE j.state = 'leased'), 0)::BIGINT AS running,
                    COALESCE(sum(cardinality(j.nodes)) FILTER (WHERE j.state = 'failed'), 0)::BIGINT AS failed
             FROM jobs j WHERE j.run_id = r.id
         ) s
         CROSS JOIN LATERAL (
             SELECT COALESCE(
                 jsonb_agg(jsonb_build_object('input', i.name, 'dataset_id', ds.id, 'name', ds.name)
                           ORDER BY i.name),
                 '[]') AS datasets
             FROM run_inputs i JOIN datasets ds ON ds.id = i.dataset_id
             WHERE i.run_id = r.id
         ) d
         WHERE $1::TEXT IS NULL OR r.state = $1
         ORDER BY r.created_at DESC, r.id
         LIMIT $2"
    ))
    .bind(&query.state)
    .bind(LIMIT)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(RunList { runs }))
}
