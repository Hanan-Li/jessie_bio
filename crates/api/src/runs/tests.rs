//! Tests for `runs`, in a file of their own because there are many.
//! `mod tests;` at the end of `runs.rs` makes this file the module
//! `runs::tests`, so `super::*` still reaches the private items there.

use axum::http::StatusCode;
use protocol::blob::Tree;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::AppState;
use crate::agents::Agent;
use crate::queue::{self, Completion};
use crate::testing::*;

/// Save the test canvas as a pipeline; returns its version id.
async fn save_pipeline(state: &AppState, canvas: Value) -> String {
    let body = Some(json!({ "name": "QC", "canvas": canvas }));
    let reply = call(state, "POST", "/api/pipelines", Some(DEV_TOKEN), body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.json());
    reply.json()["pipeline_version_id"]
        .as_str()
        .unwrap()
        .to_string()
}

async fn launch_run(state: &AppState, body: Value) -> Reply {
    call(state, "POST", "/api/runs", Some(DEV_TOKEN), Some(body)).await
}

async fn get_run(state: &AppState, run_id: &str) -> Value {
    let reply = call(
        state,
        "GET",
        &format!("/api/runs/{run_id}"),
        Some(DEV_TOKEN),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    reply.json()
}

/// A pipeline, a dataset on the `laptop` agent, and a launch request for
/// them: everything a run needs.
struct Ready {
    state: AppState,
    agent: TestAgent,
    launch: Value,
}

async fn ready(pool: &PgPool) -> Ready {
    let state = ui_state(pool).await;
    let agent = setup(pool).await;
    let version = save_pipeline(&state, test_canvas()).await;
    let dataset = register_reads(&state, agent.agent.id).await.json()["dataset_id"].clone();
    let launch = json!({
        "pipeline_version_id": version,
        "compute_env": ENV,
        "inputs": { "fastqc_1__reads": dataset }
    });
    Ready {
        state,
        agent,
        launch,
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn a_launched_run_is_leased_with_its_compiled_project(pool: PgPool) {
    let Ready {
        state,
        agent,
        launch,
    } = ready(&pool).await;

    let reply = launch_run(&state, launch.clone()).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.json());
    let run_id = reply.json()["run_id"].as_str().unwrap().to_string();
    let run: Uuid = run_id.parse().unwrap();

    // FastQC and MultiQC are both batch nodes, so the plan is one segment.
    assert_eq!(run_state(&pool, run).await, ("running".to_string(), false));
    let (jobs, version): (i64, Option<Uuid>) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM jobs WHERE run_id = r.id), r.pipeline_version_id
         FROM runs r WHERE r.id = $1",
    )
    .bind(run)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(jobs, 1);
    assert_eq!(json!(version), launch["pipeline_version_id"]);
    assert_eq!(job_state(&pool, run, 0).await, "queued");
    // Provenance: which dataset fed the input.
    let fed: Uuid = sqlx::query_scalar("SELECT dataset_id FROM run_inputs WHERE run_id = $1")
        .bind(run)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(json!(fed), launch["inputs"]["fastqc_1__reads"]);

    // The agent's view: the lease carries the dataset's files, R1 then R2,
    // and the project tree lists what the compiler generated.
    let lease = queue::acquire(&pool, &agent.agent, "0.1.0")
        .await
        .unwrap()
        .expect("the launched job is queued for this agent");
    assert_eq!(lease.run.run_id, run_id);
    let reads = &lease.inputs["fastqc_1__reads"];
    let uris: Vec<&str> = reads.files.iter().map(|f| f.uri.as_str()).collect();
    assert_eq!(
        uris,
        ["/data/ggal/ggal_gut_1.fq", "/data/ggal/ggal_gut_2.fq"]
    );
    assert_eq!(reads.files[0].sample.as_deref(), Some("gut"));
    assert_eq!(
        reads.files[0].digest.to_string(),
        digest_of("ggal_gut_1.fq")
    );

    let tree_bytes: Vec<u8> = sqlx::query_scalar("SELECT bytes FROM blobs WHERE digest = $1")
        .bind(lease.project.digest.to_string())
        .fetch_one(&pool)
        .await
        .unwrap();
    lease.project.verify(&tree_bytes).unwrap();
    let tree = Tree::from_blob_bytes(&tree_bytes).unwrap();
    let paths: Vec<&str> = tree.files.keys().map(String::as_str).collect();
    assert_eq!(
        paths,
        [
            "job.json",
            "main.nf",
            "modules/fastqc/0.2.0/main.nf",
            "modules/multiqc/0.2.0/main.nf",
            "nextflow.config"
        ]
    );
    // The module blob is the one the node library published at startup:
    // stored once, shared by every project that uses it (and by FastQC
    // 0.1.0, 0.2.0 and 0.3.0, whose module files are the same).
    let modules: i64 =
        sqlx::query_scalar("SELECT count(*) FROM node_specs n WHERE n.module_digest = $1")
            .bind(
                tree.files["modules/fastqc/0.2.0/main.nf"]
                    .digest
                    .to_string(),
            )
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(modules, 3);

    // The job is pinned to the agent whose disk holds the reads.
    let pinned: Option<Uuid> =
        sqlx::query_scalar("SELECT pinned_agent FROM jobs WHERE run_id = $1::uuid")
            .bind(&run_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pinned, Some(agent.agent.id));

    // The agent reports success, and the run is done: launch fed a real
    // queue.
    let job_id = lease.lease.job_id.parse().unwrap();
    let done = queue::complete(
        &pool,
        &agent.agent,
        job_id,
        lease.lease.attempt,
        &fastqc_succeeded("fastqc_1__zip"),
    )
    .await
    .unwrap();
    assert!(matches!(done, Completion::Recorded(_)));
    assert_eq!(run_state(&pool, run).await, ("succeeded".to_string(), true));
}

#[sqlx::test(migrations = "./migrations")]
async fn launching_twice_reuses_the_stored_project(pool: PgPool) {
    let Ready { state, launch, .. } = ready(&pool).await;
    assert_eq!(
        launch_run(&state, launch.clone()).await.status,
        StatusCode::CREATED
    );
    let blobs = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM blobs")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let before = blobs().await;
    assert_eq!(launch_run(&state, launch).await.status, StatusCode::CREATED);
    assert_eq!(blobs().await, before, "the same project is the same blobs");
}

#[sqlx::test(migrations = "./migrations")]
async fn launch_lists_every_problem_with_the_request(pool: PgPool) {
    let Ready {
        state, mut launch, ..
    } = ready(&pool).await;
    launch["compute_env"] = json!("nowhere");
    launch["inputs"] = json!({
        "multiqc_1__multiqc_files": Uuid::new_v4(),
    });

    let reply = launch_run(&state, launch).await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let error = &reply.json()["error"];
    assert_eq!(error["code"], "invalid_launch");
    let codes: Vec<&str> = error["details"]
        .as_array()
        .unwrap()
        .iter()
        .map(|detail| detail["code"].as_str().unwrap())
        .collect();
    assert_eq!(
        codes,
        ["unknown_compute_env", "missing_input", "unknown_input"]
    );
    assert_eq!(error["details"][1]["input"], "fastqc_1__reads");
    assert!(
        error["details"][0]["message"]
            .as_str()
            .unwrap()
            .contains("`nowhere` does not exist")
    );
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM runs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(runs, 0, "nothing is stored for a refused launch");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_dataset_must_be_reachable_from_the_compute_environment(pool: PgPool) {
    let Ready {
        state, mut launch, ..
    } = ready(&pool).await;
    create_env(&pool, "hpc").await;
    let hpc_agent: Agent = create_agent(&pool, "hpc", "hpc-1").await.agent;
    let elsewhere = register_reads(&state, hpc_agent.id).await.json()["dataset_id"].clone();
    launch["inputs"]["fastqc_1__reads"] = elsewhere;

    let reply = launch_run(&state, launch.clone()).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        reply.json()["error"]["details"][0]["code"],
        "dataset_elsewhere"
    );
    assert_eq!(reply.json()["error"]["details"][0]["dataset_env"], "hpc");

    launch["inputs"]["fastqc_1__reads"] = json!(Uuid::new_v4());
    let reply = launch_run(&state, launch).await;
    assert_eq!(
        reply.json()["error"]["details"][0]["code"],
        "unknown_dataset"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn paired_reads_need_two_files_per_sample(pool: PgPool) {
    let Ready {
        state,
        agent,
        mut launch,
    } = ready(&pool).await;
    let body = json!({
        "name": "R1 only",
        "location": { "agent_id": agent.agent.id },
        "samples": [{ "sample": "gut", "files": [
            { "uri": "/data/ggal/ggal_gut_1.fq", "digest": digest_of("r1"), "size": 1 }
        ] }]
    });
    let reply = call(&state, "POST", "/api/datasets", Some(DEV_TOKEN), Some(body)).await;
    launch["inputs"]["fastqc_1__reads"] = reply.json()["dataset_id"].clone();

    let reply = launch_run(&state, launch).await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let detail = &reply.json()["error"]["details"][0];
    assert_eq!(detail["code"], "wrong_file_count");
    assert_eq!(detail["sample"], "gut");
    assert_eq!(detail["expected"], 2);
    assert_eq!(detail["found"], 1);
}

#[sqlx::test(migrations = "./migrations")]
async fn an_unknown_pipeline_version_is_404(pool: PgPool) {
    let Ready {
        state, mut launch, ..
    } = ready(&pool).await;
    let nobody = Uuid::new_v4();
    launch["pipeline_version_id"] = json!(nobody);
    let reply = launch_run(&state, launch).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(
        reply.json()["error"]["message"],
        "pipeline version not found"
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn two_unconnected_nodes_are_two_jobs(pool: PgPool) {
    // Two FastQC nodes with nothing between them: two segments, so two
    // jobs, each with its own input and both queued at once.
    let Ready {
        state, mut launch, ..
    } = ready(&pool).await;
    let canvas = json!({
        "nodes": [
            { "id": "fastqc_1", "spec": "fastqc", "version": "0.1.0" },
            { "id": "fastqc_2", "spec": "fastqc", "version": "0.1.0" }
        ],
        "edges": []
    });
    launch["pipeline_version_id"] = json!(save_pipeline(&state, canvas).await);
    let dataset = launch["inputs"]["fastqc_1__reads"].clone();
    launch["inputs"]["fastqc_2__reads"] = dataset;

    let reply = launch_run(&state, launch).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.json());
    let run: Uuid = reply.json()["run_id"].as_str().unwrap().parse().unwrap();
    assert_eq!(job_state(&pool, run, 0).await, "queued");
    assert_eq!(job_state(&pool, run, 1).await, "queued");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_run_shows_its_jobs_tasks_and_outputs(pool: PgPool) {
    let Ready {
        state,
        agent,
        launch,
    } = ready(&pool).await;
    let run_id = launch_run(&state, launch.clone()).await.json()["run_id"]
        .as_str()
        .unwrap()
        .to_string();

    let run = get_run(&state, &run_id).await;
    assert_eq!(run["state"], "running");
    assert_eq!(run["compute_env"], ENV);
    assert_eq!(run["pipeline_version_id"], launch["pipeline_version_id"]);
    assert_eq!(run["inputs"], launch["inputs"]);
    assert_eq!(run["finished_at"], Value::Null);
    assert_eq!(run["pipeline_name"], "QC");
    assert_eq!(run["pipeline_version"], 1);
    assert_eq!(run["jobs"].as_array().unwrap().len(), 1);
    assert_eq!(run["jobs"][0]["state"], "queued");
    // One segment runs both steps, in order.
    assert_eq!(run["jobs"][0]["nodes"], json!(["fastqc_1", "multiqc_1"]));
    assert!(
        run["jobs"][0]["created_at"]
            .as_str()
            .unwrap()
            .ends_with('Z')
    );
    assert_eq!(run["jobs"][0]["finished_at"], Value::Null);

    let lease = queue::acquire(&pool, &agent.agent, "0.1.0")
        .await
        .unwrap()
        .unwrap();
    let mut result = fastqc_succeeded("fastqc_1__zip");
    result.tasks = vec![protocol::result::TaskRecord {
        task_id: 1,
        hash: "4e/01d43c".to_string(),
        name: "FASTQC_fastqc_1 (gut)".to_string(),
        process: "FASTQC_fastqc_1".to_string(),
        tag: Some("gut".to_string()),
        status: protocol::result::TaskStatus::Completed,
        exit_code: Some(0),
        duration_ms: Some(1200),
        realtime_ms: Some(900),
    }];
    let job_id = lease.lease.job_id.parse().unwrap();
    let done = queue::complete(&pool, &agent.agent, job_id, lease.lease.attempt, &result)
        .await
        .unwrap();
    assert!(matches!(done, Completion::Recorded(_)));

    let run = get_run(&state, &run_id).await;
    assert_eq!(run["state"], "succeeded");
    assert!(run["finished_at"].as_str().unwrap().ends_with('Z'));
    let job = &run["jobs"][0];
    assert_eq!(job["state"], "succeeded");
    assert!(job["finished_at"].as_str().unwrap().ends_with('Z'));
    assert_eq!(job["attempt"], 1);
    assert_eq!(job["agent_id"], json!(agent.agent.id));
    assert_eq!(
        job["tasks"],
        json!([{ "name": "FASTQC_fastqc_1 (gut)", "status": "completed",
                 "exit_code": 0, "duration_ms": 1200 }])
    );
    assert_eq!(job["outputs"][0]["name"], "fastqc_1__zip");
    assert_eq!(job["outputs"][0]["sample"], "gut");
    assert_eq!(job["outputs"][0]["digest"], digest_of("fastqc_1__zip"));

    // A finished run can't be cancelled.
    let reply = call(
        &state,
        "POST",
        &format!("/api/runs/{run_id}/cancel"),
        Some(DEV_TOKEN),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.json()["error"]["code"], "run_finished");
}

#[sqlx::test(migrations = "./migrations")]
async fn cancelling_a_queued_run_cancels_its_jobs(pool: PgPool) {
    let Ready { state, launch, .. } = ready(&pool).await;
    let run_id = launch_run(&state, launch).await.json()["run_id"]
        .as_str()
        .unwrap()
        .to_string();

    let reply = call(
        &state,
        "POST",
        &format!("/api/runs/{run_id}/cancel"),
        Some(DEV_TOKEN),
        None,
    )
    .await;

    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json()["state"], "cancelled");
    let run = get_run(&state, &run_id).await;
    assert_eq!(run["state"], "cancelled");
    assert_eq!(run["jobs"][0]["state"], "cancelled");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_running_job_is_asked_to_stop(pool: PgPool) {
    let Ready {
        state,
        agent,
        launch,
    } = ready(&pool).await;
    let run_id = launch_run(&state, launch).await.json()["run_id"]
        .as_str()
        .unwrap()
        .to_string();
    let lease = queue::acquire(&pool, &agent.agent, "0.1.0")
        .await
        .unwrap()
        .unwrap();

    let uri = format!("/api/runs/{run_id}/cancel");
    let reply = call(&state, "POST", &uri, Some(DEV_TOKEN), None).await;
    assert_eq!(reply.status, StatusCode::OK);

    let job = &get_run(&state, &run_id).await["jobs"][0];
    assert_eq!(
        job["state"], "leased",
        "still running until the agent stops it"
    );
    assert_eq!(job["cancel_requested"], true);
    let action = queue::heartbeat(
        &pool,
        &agent.agent,
        lease.lease.job_id.parse().unwrap(),
        lease.lease.attempt,
        None,
    )
    .await
    .unwrap();
    assert_eq!(action, Some(protocol::lease::HeartbeatAction::Cancel));
}

#[sqlx::test(migrations = "./migrations")]
async fn unknown_runs_are_404(pool: PgPool) {
    let state = ui_state(&pool).await;
    let nobody = Uuid::new_v4();
    let reply = call(
        &state,
        "GET",
        &format!("/api/runs/{nobody}"),
        Some(DEV_TOKEN),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let reply = call(
        &state,
        "POST",
        &format!("/api/runs/{nobody}/cancel"),
        Some(DEV_TOKEN),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[test]
fn a_per_dataset_input_drops_sample_names() {
    use protocol::lease::InputFile;
    use protocol::types::Cardinality;

    let file = |sample: &str| {
        (
            sample.to_string(),
            InputFile {
                sample: Some(sample.to_string()),
                uri: format!("/data/{sample}.fq"),
                digest: protocol::digest::digest_bytes(SHA, sample.as_bytes()),
                size: 1,
            },
        )
    };
    let resolved = super::resolve(Cardinality::PerDataset, vec![file("a"), file("b")]);
    assert_eq!(resolved.cardinality, Cardinality::PerDataset);
    assert!(resolved.files.iter().all(|f| f.sample.is_none()));
    assert_eq!(resolved.files.len(), 2);

    let resolved = super::resolve(Cardinality::PerSample, vec![file("a")]);
    assert_eq!(resolved.files[0].sample.as_deref(), Some("a"));
}

#[sqlx::test(migrations = "./migrations")]
async fn runs_are_listed_newest_first_with_step_counts(pool: PgPool) {
    let Ready {
        state,
        agent,
        launch,
    } = ready(&pool).await;
    // Run A: FastQC → MultiQC, one job running both steps.
    let older = launch_run(&state, launch.clone()).await.json()["run_id"].clone();
    // Run B: two unconnected FastQC steps, so two jobs of one step each.
    let mut two = launch.clone();
    let canvas = json!({
        "nodes": [
            { "id": "fastqc_1", "spec": "fastqc", "version": "0.1.0" },
            { "id": "fastqc_2", "spec": "fastqc", "version": "0.1.0" }
        ],
        "edges": []
    });
    two["pipeline_version_id"] = json!(save_pipeline(&state, canvas).await);
    two["inputs"]["fastqc_2__reads"] = launch["inputs"]["fastqc_1__reads"].clone();
    let newer = launch_run(&state, two).await.json()["run_id"].clone();
    // Both launched in the same instant at test speed; make the order certain.
    sqlx::query("UPDATE runs SET created_at = now() - interval '1 minute' WHERE id = $1")
        .bind(older.as_str().unwrap().parse::<Uuid>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    // The agent takes run A's job: its two steps are running.
    let lease = queue::acquire(&pool, &agent.agent, "0.1.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(json!(lease.run.run_id), older);

    let reply = call(&state, "GET", "/api/runs", Some(DEV_TOKEN), None).await;

    assert_eq!(reply.status, StatusCode::OK);
    let runs = reply.json()["runs"].clone();
    assert_eq!(runs.as_array().unwrap().len(), 2);
    assert_eq!(runs[0]["run_id"], newer, "newest first");
    assert_eq!(runs[0]["pipeline_name"], "QC");
    assert_eq!(runs[0]["pipeline_version"], 2);
    assert_eq!(runs[0]["compute_env"], ENV);
    assert_eq!(
        runs[0]["steps"],
        json!({ "total": 2, "succeeded": 0, "running": 0, "failed": 0 })
    );
    let dataset = &launch["inputs"]["fastqc_1__reads"];
    assert_eq!(
        runs[0]["datasets"],
        json!([
            { "input": "fastqc_1__reads", "dataset_id": dataset, "name": "ggal reads" },
            { "input": "fastqc_2__reads", "dataset_id": dataset, "name": "ggal reads" }
        ])
    );
    assert_eq!(runs[1]["run_id"], older);
    assert_eq!(runs[1]["pipeline_version"], 1);
    assert_eq!(
        runs[1]["steps"],
        json!({ "total": 2, "succeeded": 0, "running": 2, "failed": 0 })
    );

    // Filtered by state.
    let reply = call(
        &state,
        "GET",
        "/api/runs?state=running",
        Some(DEV_TOKEN),
        None,
    )
    .await;
    assert_eq!(reply.json()["runs"].as_array().unwrap().len(), 2);
    let reply = call(
        &state,
        "GET",
        "/api/runs?state=failed",
        Some(DEV_TOKEN),
        None,
    )
    .await;
    assert_eq!(reply.json()["runs"], json!([]));
    let reply = call(&state, "GET", "/api/runs?state=done", Some(DEV_TOKEN), None).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.json()["error"]["code"], "invalid_request");
}

#[sqlx::test(migrations = "./migrations")]
async fn a_run_without_a_pipeline_is_listed_too(pool: PgPool) {
    // The queue's own tests make runs with no pipeline version.
    let state = ui_state(&pool).await;
    setup(&pool).await;
    let run_id = launch_fastqc_multiqc(&pool).await;

    let reply = call(&state, "GET", "/api/runs", Some(DEV_TOKEN), None).await;

    let run = &reply.json()["runs"][0];
    assert_eq!(run["run_id"], json!(run_id));
    assert_eq!(run["pipeline_name"], Value::Null);
    assert_eq!(run["datasets"], json!([]));
    assert_eq!(run["steps"]["total"], 2);
}

/// A Reference step with one genome, and a step that indexes its
/// transcriptome, published beside the repo's library.
fn reference_nodes() -> Vec<compiler::library::LibraryNode> {
    let file = |name: &str| {
        json!({ "url": format!("https://example.org/{name}"),
                "digest": format!("sha256:{}", "ab".repeat(32)), "size": 3 })
    };
    let reference = json!({
        "id": "genome_ref", "version": "0.1.0",
        "execution": { "class": "reference", "genomes": {
            "test": { "label": "Test genome", "files": {
                "transcriptome": file("test.fa"), "annotation": file("test.gtf") } } } },
        "inputs": [],
        "outputs": [
            { "name": "transcriptome", "type": { "format": "transcriptome" }, "cardinality": "per_dataset" },
            { "name": "annotation", "type": { "format": "annotation" }, "cardinality": "per_dataset" },
        ],
        "params": [{ "name": "genome", "label": "Genome", "help": "Which genome.",
            "type": "choice", "default": "test", "choices": ["test"],
            "labels": { "test": "Test genome (yeast)" } }],
    });
    let index = json!({
        "id": "index", "version": "0.1.0",
        "execution": { "class": "batch", "module": { "process": "INDEX", "file": "main.nf" } },
        "inputs": [{ "name": "transcriptome", "type": { "format": "transcriptome" }, "cardinality": "per_dataset" }],
        "outputs": [{ "name": "index", "type": { "format": "salmon_index" }, "cardinality": "per_dataset" }],
    });
    vec![
        compiler::library::LibraryNode {
            spec: serde_json::from_value(reference).unwrap(),
            dir: "genome_ref/0.1.0".into(),
            module_source: None,
        },
        compiler::library::LibraryNode {
            spec: serde_json::from_value(index).unwrap(),
            dir: "index/0.1.0".into(),
            module_source: Some("process INDEX {\n    container \"x@sha256:00\"\n}\n".to_string()),
        },
    ]
}

#[sqlx::test(migrations = "./migrations")]
async fn a_reference_steps_files_are_downloads_in_the_lease(pool: PgPool) {
    let state = ui_state_with(&pool, reference_nodes()).await;
    let agent = setup(&pool).await;
    let version = save_pipeline(
        &state,
        json!({
            "nodes": [
                { "id": "ref_1", "spec": "genome_ref", "version": "0.1.0" },
                { "id": "index_1", "spec": "index", "version": "0.1.0" },
            ],
            "edges": [{ "from": { "node": "ref_1", "port": "transcriptome" },
                        "to": { "node": "index_1", "port": "transcriptome" } }],
        }),
    )
    .await;

    // The pipeline asks for no dataset: the reference isn't a run input
    // anyone has to supply.
    let reply = call(
        &state,
        "GET",
        &format!("/api/pipeline-versions/{version}"),
        Some(DEV_TOKEN),
        None,
    )
    .await;
    assert_eq!(reply.json()["run_inputs"], json!([]), "{:?}", reply.json());

    let reply = launch_run(
        &state,
        json!({ "pipeline_version_id": version, "compute_env": ENV, "inputs": {} }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.json());

    // Any agent may take it (nothing pins it), and its lease carries the
    // file's URL and digest for the agent to download and check.
    let lease = queue::acquire(&pool, &agent.agent, "0.1.0")
        .await
        .unwrap()
        .expect("the job is queued");
    let input = &lease.inputs["ref_1__transcriptome"];
    assert_eq!(input.files.len(), 1);
    assert_eq!(input.files[0].uri, "https://example.org/test.fa");
    assert_eq!(input.files[0].sample, None);
    assert_eq!(input.files[0].digest.hex(), "ab".repeat(32));
    let pinned: Option<Uuid> = sqlx::query_scalar("SELECT pinned_agent FROM jobs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(pinned, None);
}

/// A dataset on `agent` with one file per sample.
async fn single_end_reads(state: &AppState, agent: &TestAgent) -> Value {
    let file = |name: &str| json!({ "uri": format!("/data/se/{name}"), "digest": digest_of(name), "size": 1 });
    let body = json!({
        "name": "single-end reads",
        "location": { "agent_id": agent.agent.id },
        "samples": [
            { "sample": "a", "files": [file("a.fq")] },
            { "sample": "b", "files": [file("b.fq")] },
        ]
    });
    let reply = call(state, "POST", "/api/datasets", Some(DEV_TOKEN), Some(body)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.json());
    reply.json()["dataset_id"].clone()
}

/// The reads input type each job of the run was given (job.json's
/// interface), by input name.
async fn read_types(pool: &PgPool, run_id: &str) -> Vec<(String, Value)> {
    let interfaces: Vec<Value> =
        sqlx::query_scalar("SELECT interface FROM jobs WHERE run_id = $1 ORDER BY job_index")
            .bind(Uuid::parse_str(run_id).unwrap())
            .fetch_all(pool)
            .await
            .unwrap();
    interfaces
        .iter()
        .flat_map(|interface| {
            let ports = interface["inputs"].as_array().unwrap().iter();
            ports.chain(interface["outputs"].as_array().unwrap().iter())
        })
        .filter(|port| port["type"]["format"] == "fastq")
        .map(|port| {
            (
                port["name"].as_str().unwrap().to_string(),
                port["type"].clone(),
            )
        })
        .collect()
}

#[sqlx::test(migrations = "./migrations")]
async fn a_step_that_takes_either_is_settled_by_its_dataset(pool: PgPool) {
    let Ready {
        state,
        agent,
        mut launch,
    } = ready(&pool).await;
    // fastp 0.2.0 → FastQC 0.3.0: both take paired or single-end reads.
    let canvas = json!({
        "nodes": [
            { "id": "fastp_1", "spec": "fastp", "version": "0.2.0" },
            { "id": "fastqc_1", "spec": "fastqc", "version": "0.3.0" },
        ],
        "edges": [{ "from": { "node": "fastp_1", "port": "reads" }, "to": { "node": "fastqc_1", "port": "reads" } }],
    });
    launch["pipeline_version_id"] = json!(save_pipeline(&state, canvas).await);
    let paired = launch["inputs"]["fastqc_1__reads"].clone();

    for (dataset, is_paired) in [
        (single_end_reads(&state, &agent).await, false),
        (paired, true),
    ] {
        launch["inputs"] = json!({ "fastp_1__reads": dataset });
        let reply = launch_run(&state, launch.clone()).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.json());

        // Every reads port in the job is settled: no "either" reaches an agent.
        let run_id = reply.json()["run_id"].as_str().unwrap().to_string();
        let types = read_types(&pool, &run_id).await;
        assert_eq!(types.len(), 2, "{types:?}"); // the run input and fastp's output
        for (name, ty) in types {
            assert_eq!(
                ty,
                json!({ "format": "fastq", "paired": is_paired }),
                "{name}"
            );
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn single_end_reads_cannot_reach_a_step_that_takes_pairs(pool: PgPool) {
    let Ready {
        state,
        agent,
        mut launch,
    } = ready(&pool).await;
    // fastp 0.2.0 passes on what it gets; FastQC 0.2.0 only takes pairs.
    let canvas = json!({
        "nodes": [
            { "id": "fastp_1", "spec": "fastp", "version": "0.2.0" },
            { "id": "fastqc_1", "spec": "fastqc", "version": "0.2.0" },
        ],
        "edges": [{ "from": { "node": "fastp_1", "port": "reads" }, "to": { "node": "fastqc_1", "port": "reads" } }],
    });
    // Saving is fine: with paired reads it would run.
    launch["pipeline_version_id"] = json!(save_pipeline(&state, canvas).await);
    launch["inputs"] = json!({ "fastp_1__reads": single_end_reads(&state, &agent).await });

    let reply = launch_run(&state, launch).await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let details = &reply.json()["error"]["details"];
    assert_eq!(details.as_array().unwrap().len(), 1, "{details}");
    assert_eq!(details[0]["code"], "reads_dont_fit");
    assert_eq!(details[0]["from"], "fastp_1.reads");
    assert_eq!(details[0]["to"], "fastqc_1.reads");
    assert_eq!(details[0]["given"], "single-end");
    assert_eq!(details[0]["needed"], "paired");
}
