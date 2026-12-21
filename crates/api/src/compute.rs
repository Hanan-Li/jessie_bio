//! Compute environments and their agents, as the UI shows them
//! (docs/UX.md §4.5 launch dialog, §4.7 Compute page):
//!
//! ```text
//! GET /api/compute-envs → 200 { compute_envs: [ { id, nextflow_version, time_limit_secs, agents: [ … ] } ] }
//! ```
//!
//! Environments and agents are created by setup commands (`api
//! create-compute-env`, `api create-agent`), never through the UI, because
//! creating an agent hands out its token (docs/design/api.md).

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::error::{ApiError, ErrorBody};
use crate::users::User;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/compute-envs", get(list_compute_envs))
}

/// This module's part of the OpenAPI description (`crate::openapi`).
#[derive(OpenApi)]
#[openapi(paths(list_compute_envs))]
pub(crate) struct Docs;

/// An idle agent polls for work at least every 30 s (`agent serve`'s
/// `POLL_MAX`), so one not seen for a minute has missed two polls. A busy
/// agent doesn't poll: it heartbeats its lease instead, so holding a live
/// lease counts as online too (UX §5.1).
const ONLINE_WITHIN_SECS: i32 = 60;

#[derive(Debug, Serialize, ToSchema)]
struct ComputeEnvList {
    compute_envs: Vec<ComputeEnvView>,
}

#[derive(Debug, Serialize, ToSchema)]
struct ComputeEnvView {
    id: String,
    nextflow_version: String,
    /// `null` when runs here have no time limit.
    time_limit_secs: Option<i64>,
    created_at: String,
    /// By name.
    agents: Vec<AgentView>,
}

#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct AgentView {
    id: Uuid,
    name: String,
    /// Skipped in the JSON: the agent sits inside its environment already.
    #[serde(skip)]
    compute_env: String,
    /// What the agent reported on its last poll; `null` until it connects.
    agent_version: Option<String>,
    last_seen_at: Option<String>,
    /// The folders it may read data from, as it last reported them
    /// (docs/design/samplesheets.md §2). `null` until it asks for
    /// inventory work: an agent older than the samplesheet builder never
    /// does, and can't be asked to browse.
    data_roots: Option<Vec<String>>,
    /// Decided here, with the database's clock, so a browser with a wrong
    /// clock can't misreport an agent.
    #[sqlx(try_from = "String")]
    status: AgentStatus,
    /// The jobs it holds a lease on right now ("Busy" in the UI).
    #[sqlx(skip)]
    current_jobs: Vec<CurrentJob>,
}

#[derive(Debug, Serialize, sqlx::FromRow, ToSchema)]
struct CurrentJob {
    #[serde(skip)]
    agent_id: Uuid,
    job_id: Uuid,
    run_id: Uuid,
}

/// Whether an agent is reachable (docs/UX.md §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum AgentStatus {
    /// Polled within the last minute, or holds a live lease.
    Online,
    Offline,
    /// Never polled since it was created.
    NeverConnected,
}

/// From the `CASE` in the query below.
impl TryFrom<String> for AgentStatus {
    type Error = anyhow::Error;

    fn try_from(text: String) -> anyhow::Result<AgentStatus> {
        match text.as_str() {
            "online" => Ok(AgentStatus::Online),
            "offline" => Ok(AgentStatus::Offline),
            "never_connected" => Ok(AgentStatus::NeverConnected),
            other => anyhow::bail!("unknown agent status `{other}`"),
        }
    }
}

/// Three small queries and the nesting done in Rust, rather than one query
/// building the JSON: the handful of environments and agents makes either
/// fast, and this way each row has a plain Rust type.
#[utoipa::path(
    get,
    path = "/api/compute-envs",
    tag = "compute",
    responses(
        (status = 200, description = "Environments by id, each with its agents by name", body = ComputeEnvList),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn list_compute_envs(
    State(state): State<AppState>,
    _user: User,
) -> Result<Json<ComputeEnvList>, ApiError> {
    let envs: Vec<(String, String, Option<i64>, String)> = sqlx::query_as(concat!(
        "SELECT id, nextflow_version, time_limit_secs, ",
        rfc3339!("created_at"),
        " FROM compute_envs ORDER BY id"
    ))
    .fetch_all(&state.pool)
    .await?;

    let mut agents: Vec<AgentView> = sqlx::query_as(concat!(
        "SELECT a.id, a.name, a.compute_env, a.agent_version, ",
        rfc3339!("a.last_seen_at"),
        " AS last_seen_at, a.data_roots,
         CASE
             WHEN a.last_seen_at > now() - $1 * interval '1 second'
                  OR EXISTS (SELECT 1 FROM jobs j WHERE j.agent_id = a.id
                             AND j.state = 'leased' AND j.lease_expires_at > now())
                 THEN 'online'
             WHEN a.last_seen_at IS NULL THEN 'never_connected'
             ELSE 'offline'
         END AS status
         FROM agents a ORDER BY a.name, a.id"
    ))
    .bind(ONLINE_WITHIN_SECS)
    .fetch_all(&state.pool)
    .await?;

    // A finished job keeps its `agent_id` (who ran it), so only `leased`
    // ones are current.
    let jobs: Vec<CurrentJob> = sqlx::query_as(
        "SELECT agent_id, id AS job_id, run_id FROM jobs
         WHERE state = 'leased' ORDER BY created_at",
    )
    .fetch_all(&state.pool)
    .await?;
    for job in jobs {
        if let Some(agent) = agents.iter_mut().find(|agent| agent.id == job.agent_id) {
            agent.current_jobs.push(job);
        }
    }

    let compute_envs = envs
        .into_iter()
        .map(|(id, nextflow_version, time_limit_secs, created_at)| {
            // `extract_if` would move the matching agents out in one pass;
            // a partition into "this environment's" and "the rest" does the
            // same with stable Rust.
            let (mine, rest): (Vec<AgentView>, Vec<AgentView>) = std::mem::take(&mut agents)
                .into_iter()
                .partition(|agent| agent.compute_env == id);
            agents = rest;
            ComputeEnvView {
                id,
                nextflow_version,
                time_limit_secs,
                created_at,
                agents: mine,
            }
        })
        .collect();

    Ok(Json(ComputeEnvList { compute_envs }))
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use sqlx::PgPool;

    use crate::queue;
    use crate::testing::*;

    #[sqlx::test(migrations = "./migrations")]
    async fn lists_environments_with_their_agents_and_status(pool: PgPool) {
        let state = ui_state(&pool).await;
        let busy = setup(&pool).await; // `dev` in `laptop`
        let idle = create_agent(&pool, ENV, "spare").await;
        let _never = create_agent(&pool, ENV, "unused").await;
        create_env(&pool, "cluster").await;
        let gone = create_agent(&pool, "cluster", "old-node").await;

        // `dev` leases a job; `spare` polls and finds nothing more.
        let run_id = launch_fastqc_multiqc(&pool).await;
        let lease = queue::acquire(&pool, &busy.agent, "0.1.0").await.unwrap();
        let job_id = lease.unwrap().lease.job_id;
        assert!(
            queue::acquire(&pool, &idle.agent, "0.1.0")
                .await
                .unwrap()
                .is_none()
        );
        // `old-node` was last seen an hour ago.
        sqlx::query("UPDATE agents SET last_seen_at = now() - interval '1 hour' WHERE id = $1")
            .bind(gone.agent.id)
            .execute(&pool)
            .await
            .unwrap();
        // The busy agent hasn't polled for two minutes (it heartbeats its
        // lease instead): still online.
        sqlx::query("UPDATE agents SET last_seen_at = now() - interval '2 minutes' WHERE id = $1")
            .bind(busy.agent.id)
            .execute(&pool)
            .await
            .unwrap();

        let reply = call(&state, "GET", "/api/compute-envs", Some(DEV_TOKEN), None).await;

        assert_eq!(reply.status, StatusCode::OK);
        let envs = &reply.json()["compute_envs"];
        // Each environment's agents as (name, status, jobs held).
        let summary: Vec<Value> = envs
            .as_array()
            .unwrap()
            .iter()
            .map(|env| {
                let agents: Vec<Value> = env["agents"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| {
                        json!([
                            a["name"],
                            a["status"],
                            a["current_jobs"].as_array().unwrap().len()
                        ])
                    })
                    .collect();
                json!({ env["id"].as_str().unwrap(): agents })
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                json!({ "cluster": [["old-node", "offline", 0]] }),
                json!({ "laptop": [
                    ["dev", "online", 1],
                    ["spare", "online", 0],
                    ["unused", "never_connected", 0]
                ] }),
            ]
        );
        let laptop = &envs[1];
        assert_eq!(laptop["nextflow_version"], "26.10.5");
        assert_eq!(laptop["time_limit_secs"], 3600);
        assert_eq!(
            laptop["agents"][0]["current_jobs"][0],
            json!({ "job_id": job_id, "run_id": run_id.to_string() })
        );
        assert_eq!(laptop["agents"][0]["agent_version"], "0.1.0");
        assert!(laptop["agents"][2]["last_seen_at"].is_null());
        assert!(laptop["agents"][0].get("compute_env").is_none());
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn needs_the_development_token(pool: PgPool) {
        let state = ui_state(&pool).await;
        let reply = call(&state, "GET", "/api/compute-envs", None, None).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
}
