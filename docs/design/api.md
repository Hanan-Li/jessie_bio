# Control-plane API design

The `api` server's endpoints and the decisions behind them. The exact request and response shapes are in `crates/api/openapi.json`, generated from the code. Code: `crates/api`.

Part of the design; the overview, and the rules every part follows, are in [`docs/DESIGN.md`](../DESIGN.md). Moved here from DESIGN.md on 2026-12-09 without changes to the text, apart from section references.

Designed 2026-11-16 for P0c; built, including the end-to-end test (the build order is at the end of this section). The `api` crate is where everything meets: it calls the `compiler` crate as an in-process library (validation, planning, code generation), uses the `protocol` types for agent messages, and owns Postgres. The compiler stays pure; the agent still never depends on it.

**Three kinds of caller, kept apart** (control-plane.md §3.3, "agents are not users"):

| Caller | Credential | Endpoints |
|---|---|---|
| The UI (a scientist's browser) | A user token: in P0c one **development token**; Clerk sessions from P1 | `/api/*` except `/api/agent/*` |
| An agent | An **agent token**, scoped to one compute environment | `/api/agent/*` only |
| Setup and operations | Server-side commands | None: agent tokens are created by a setup command (later an admin screen); the node library is loaded when the API starts |

Neither credential works on the other's endpoints. Agent calls are also scoped per request: a heartbeat or result is accepted only for a job leased to *that* agent with the current `attempt`, and `GET /api/agent/blobs/{digest}` serves only blobs referenced by jobs in that agent's compute environment, so a valid token can't read other projects' code by guessing digests. This matters most for on-prem agents, which run on machines we don't control.

**P0c endpoints.** The minimum for an end-to-end run, shaped for the frontend so they need no redesign later. In P0c the UI endpoints are called by `curl`, scripts and the end-to-end test.

| Endpoint | Caller | Purpose |
|---|---|---|
| `POST /api/validate { canvas }` | UI | Validate without storing: autosave and live error highlighting |
| `POST /api/pipelines { name, canvas, layout? }` | UI | Validate and store an **immutable** pipeline version; `layout` (node positions, UX.md control-plane.md §2 D1) is stored beside the canvas, never inside it |
| `POST /api/datasets` | UI | Register samples and their files (below) |
| `POST /api/runs { pipeline_version_id, compute_env, inputs }` | UI | Launch a run; `inputs` maps each run input (`fastqc_1__reads`) to a dataset |
| `GET /api/runs/{id}` | UI | Run state, jobs, task summaries, outputs with digests |
| `POST /api/runs/{id}/cancel` | UI | Cancel (control-plane.md §1) |
| `POST /api/agent/lease` | Agent | Poll for work (protocol.md) |
| `GET /api/agent/blobs/{digest}` | Agent | Fetch a project file it doesn't have cached |
| `POST /api/agent/jobs/{id}/heartbeat` | Agent | Renew the lease; the reply may say "cancel" |
| `POST /api/agent/jobs/{id}/result` | Agent | Report the `JobResult` |

The UI also needs read endpoints the walking skeleton doesn't. They are listed in `docs/UX.md` control-plane.md §1 and built in the order of its DESIGN.md §8. Built so far (step 1, for the builder): the node palette (`GET /api/node-specs`, where each output port lists the inputs it can connect to, computed with `can_connect`), the pipelines list (`GET /api/pipelines`), a pipeline with its versions (`GET /api/pipelines/{id}`), and one version with its canvas, layout and typed run inputs (`GET /api/pipeline-versions/{id}`). Step 5, for the launch dialog: datasets with counts and location (`GET /api/datasets`), one dataset with its files and the runs that used it (`GET /api/datasets/{id}`), and compute environments with their agents' status and current jobs (`GET /api/compute-envs`; an agent is online if it polled in the last minute or holds a live lease, decided with the database's clock). Step 7, for the runs list and run page: `GET /api/runs?state=` (newest 100, with pipeline, datasets and step counts by state), and `GET /api/runs/{id}` now gives each job's canvas nodes and times and the run's pipeline name and version; the nodes are recorded at launch in `jobs.nodes`, since recomputing them from the canvas would change silently if segmentation changed. The UI endpoints are described in OpenAPI (utoipa; `GET /api/openapi.json`, checked in as `crates/api/openapi.json` with a test that fails when it is stale), and the frontend's TypeScript types are generated from that file. P1 M1, reports (designed in reports.md): `GET /api/runs/{id}` lists each job's uploaded reports and logs (`files`), `POST /api/run-files/{id}/link` signs a short-lived link, and `GET /api/run-files/{id}/content` serves the file under a CSP sandbox, with the development token or a valid link. P1 M2, parameters (compiler.md §4): `GET /api/node-specs` lists each spec's settings (`params`), and `GET /api/pipeline-versions/{id}/export` returns the version's compiled Nextflow projects and a README as a zip. P1 M3, quantification (quantification.md): `GET /api/templates` lists the pipelines to start from, read from `templates/` at startup. Still to come: result downloads.

**Errors** use one JSON shape everywhere: `{ "error": { "code", "message", "details" } }`. Validation failures are `422` with every `ValidationError` in `details`, typed so the frontend can mark each broken node (`ValidationError` gains `Serialize`).

As built (PR 4), each entry of `details` is the error's own fields with its kind in `code` and a readable `message` beside them: `{ "code": "unknown_spec", "node": "fastqc_1", "spec": "fastqc", "version": "9.9.9", "message": "…" }`. Serde calls this an *internally tagged* enum; it needs every variant to have named fields, so `Cycle(String)` and the other one-value variants became `Cycle { node }`. Launch problems (an unknown compute environment, a missing input, a dataset on the wrong agent) use the same shape under `invalid_launch`. A body that doesn't parse (a misspelled canvas field) is `invalid_request` before validation starts.

**Launching a run** (`POST /api/runs`):

1. Load the pipeline version's canvas (immutable) and the specs it uses.
2. Validate (`validate(&canvas, &registry)`); on failure respond `422` with every error.
3. Plan (`ExecutionPlan::build`); refuse the launch if the plan contains an analysis job (control-plane.md §1).
4. For each job, generate its project (`nextflow_project`), store each file as a blob unless already stored (module blobs usually are), and store the tree (protocol.md §4).
5. Resolve the first jobs' inputs: each `from: run` input maps to the dataset named in the request, giving file URIs, digests and `pinned_agent` from where the files live.
6. In one transaction: insert the run, all its jobs and their dependencies, and the resolved inputs; jobs without dependencies are `queued`, the rest `blocked`.
7. Respond `201 { run_id }`; an agent picks the run up on its next poll.

Compilation happens synchronously inside the request: the compiler takes milliseconds and does no I/O, and it keeps development simple. It can move to a background step if pipelines ever grow large enough to matter.

**The node library at startup.** The API loads `nodes/` (`load_library`) and writes each spec into `node_specs` and each module into `blobs`, in one transaction. Immutability is enforced here, not just by convention: each row records the digest of the spec as the API serializes it (so reformatting `spec.json` isn't a change) and of its module, and if `fastqc/0.1.0` already exists with different content, startup fails ("published versions never change, so publish the change as a new version") and nothing is written. The transaction first takes a Postgres advisory lock (`pg_advisory_xact_lock`), so API replicas starting together publish one at a time: the second waits for the first to commit, then finds every node already published.

**Datasets and input digests.** A digest can only be computed by something that reads the bytes, and the control plane never does (DESIGN.md §4).

- **P0c (a stand-in):** a script computes digests with `sha256sum` and calls `POST /api/datasets` with the development token, naming the agent whose disk holds the files. It exercises the same tables and launch path as the real flow.

  ```
  POST /api/datasets { name, location: { agent_id }, samples: [
    { sample: "gut", files: [ { uri: "/data/ggal/ggal_gut_1.fq", digest: "sha256:…", size: 691873 }, … ] } ] }
  ```

- **P1, with the samplesheet builder (DESIGN.md §3.5): the inventory flow.** A browser can't read a lab server's disk, so the agent there does the reading:
  1. The scientist picks a compute environment and a folder on it.
  2. The API creates an **inventory request**, a second kind of agent work next to running jobs, delivered through the same lease (so a scan whose agent dies is retried like a job).
  3. The agent lists the folder, hashes each file with the same code it uses for outputs, reports progress in its heartbeats ("hashing 14 of 48 files"), and returns `{path, size, digest}` for each.
  4. The API stores each file as a FileRecord (control-plane.md §2) with its digest and the agent that holds it.
  5. The samplesheet builder shows the files: R1/R2 pairs detected, sample names extracted, an editable grid for conditions and replicates, and warnings (a missing mate, a condition with one replicate).
  6. "Create dataset" sends samples that point to **FileRecord IDs, never raw paths**: every file in a dataset was found and hashed by an agent, so paths can't be mistyped and digests can't be wrong.

  Safeguards: agents list only **data roots** configured by the sysadmin at install (e.g. `/data/sequencing`), with paths fully resolved before the check, so `..` or a symbolic link can't escape; without this, any UI user could browse the server through the agent. Hashing costs roughly 30–60 s per 30 GB file per core, so the agent hashes in parallel and remembers digests per (path, size, modification time, inode), like git's index or Bazel's file digest cache, re-checking a file's digest when a run actually uses it.

- **Managed tier: uploads.** A lab without a server uploads from the browser straight to the workspace's S3 bucket through short-lived upload URLs, so the bytes still bypass the API; an agent hashes each file on first use.

**As built (PR 4).** Decisions made while building the UI endpoints:

- *The development token* comes from `JESSIE_DEV_TOKEN` (or `--dev-token`) at startup, at least 16 characters. The API keeps only its SHA-256 and compares digests, so the time a comparison takes says nothing about how much of a guessed token was right. Without one, the UI endpoints refuse everyone and the server serves only agents. Agent tokens don't open UI endpoints and the development token doesn't open agent endpoints: each has its own extractor (`users::User`, `agents::Agent`), and a handler names the one it needs.
- *The compiler's registry is read back from the database* at startup (`node_library::load_registry`), right after the node library is published, rather than built from `nodes/` directly: a run always compiles against exactly what was published.
- *Pipelines are named*; saving a canvas under a name that exists adds the next version (1, 2, 3, …). Names are unique per project (`NULLS NOT DISTINCT`, so the single NULL project of P0c counts as one). Only valid canvases are stored. `POST /api/pipelines` answers `201 { pipeline_id, pipeline_version_id, version }`.
- *Datasets* are checked as a whole, every problem reported: a name, at least one sample, each with files, absolute paths (P0c files are on an agent's disk), an existing agent. Sample names are limited to letters, digits, `_`, `-` and `.`, starting with a letter or digit, because they become directory names on the agent's machine (`results/<output>/<sample>/`): `../../x` must never get that far. `scripts/register-dataset.sh` is the stand-in client.
- *Launch checks more than the design listed*, all before anything is written, and reports every problem at once: the compute environment exists; every run input has a dataset and nothing else does; each dataset exists and is on an agent of that compute environment; paired reads have two files per sample and single-end reads one (found at launch it is the request that is wrong, found on the agent it would be a failed job); and a job's datasets are on one agent, which becomes its `pinned_agent`. Storing the projects' blobs is part of the launch transaction, so a refused or failed launch leaves no orphaned rows. Which dataset fed which input is recorded in `run_inputs`, for provenance.
- *Run status* (`GET /api/runs/{id}`) returns the run's state and times, its pipeline version, compute environment and inputs, and per job: state, attempt, agent, `cancel_requested` (the job is stopping), progress, failure reason, tasks (name, status, exit code, duration), warnings, and output files with digests and the agent holding them. Timestamps are RFC 3339 in UTC, formatted by Postgres.
- *Cancel* answers `200 { run_id, state: "cancelled" }`: the run is cancelled at once, while running jobs stop through their next heartbeat. A run that already finished is `409 run_finished`; an unknown run `404`.

**Kept out of P0c on purpose:** user accounts, projects and roles (P1; tables carry `project_id` from the start so adding them later reshapes nothing), the UI read endpoints and OpenAPI client (frontend API design), the inventory flow and samplesheet builder (P1).

**End-to-end test in CI:** GitHub Actions starts Postgres as a service, the `api`, and an agent serving in a loop; the test launches the test canvas through the API, waits for `succeeded`, and checks the output digests. It uses **stub runs**: pulling the 1–3 GB images on every CI run would be slow. Real Docker runs remain a local check before merging.

**Build order** (one PR each, against `main`):

1. **Built.** `protocol`: lease, heartbeat and result messages (`lease.rs`); blob and tree types (`blob.rs`) with the hasher moved into `protocol` so the API and agent share it; the versioning rules (`version.rs`), with `format_version` on `job.json` and `result.json`.
2. **Built.** The `api` crate skeleton: axum, sqlx, migrations (embedded in the binary), configuration from flags or environment variables, `GET /healthz` (which also checks the database), graceful shutdown on Ctrl-C or SIGTERM, and loading the node library into Postgres with immutability enforced. Queries are runtime-checked (`sqlx::query`) for now: sqlx's compile-time checking (`query!`) needs a database or saved query metadata at build time, which can be added once there are enough queries to justify it. sqlx 0.9 accepts only `&'static str` SQL unless explicitly marked reviewed, so queries can't be assembled from runtime strings.
3. **Built.** The queue module (`queue.rs`: `enqueue_run`, `acquire`, `heartbeat`, `complete`, `reap`, `cancel_run`), the four agent endpoints (`agent_api.rs`), agent tokens (`agents.rs`), and the reaper, a tokio task every 10 s. Tested against real Postgres (`#[sqlx::test]`), including 30 agents racing for 20 jobs and two results arriving at once. Agent tokens: `api create-compute-env` and `api create-agent` (which prints the token once); the database stores only the token's SHA-256, and tokens start with `jat_` so a leaked one is easy to spot. Launch isn't built yet, so `enqueue_run` is called only by tests until PR 4.
4. **Built**, as four smaller PRs: (1) the development token (`users.rs`) and validate; (2) pipelines (`pipelines.rs`) and datasets (`datasets.rs`); (3) launch (`runs.rs`); (4) run status and cancel. Decisions made while building are above ("As built (PR 4)"). Tested against real Postgres, including launch → lease → result → status through `queue::acquire` and `queue::complete`; against a running server with `curl`, the project an agent fetches by digest was byte-identical to what the `compiler` CLI writes.
5. **Built**, as three PRs: (1) the blob cache (`blobs.rs`) and writing a lease to disk (`job_dir.rs`), tested with blobs in memory and the unchanged staging; (2) the HTTP client (`client.rs`, reqwest with rustls and the system proxy settings), tested against a fake control plane in axum; (3) the serve loop (`serve.rs`): polling with backoff, the heartbeat task, cancel and lease-lost as stop branches, posting results. Tested against the fake control plane with a fake `nextflow`, and end to end against the real API: a launched fastqc → multiqc run, stub-run by `agent serve` with real Nextflow 26.10.5, reached `succeeded` with both tasks and every output digest recorded.
6. **Built.** The end-to-end test, `scripts/e2e.sh`, run by the `e2e` job in CI. A shell script rather than a Rust test, because what it tests is the binaries as shipped, talking over real HTTP: it builds `api` and `agent`, starts the API, creates a compute environment and agent with a random suffix (so it also runs against a development database that holds data), saves the test canvas, registers two samples with `register-dataset.sh`, launches, starts `agent serve --stub`, and polls `GET /api/runs/{id}` until the run leaves `running`. It then checks 3 completed tasks, the 5 expected outputs, and each output's digest and size against `sha256sum` of the file on disk. Breaking the agent's hasher makes it fail. A limit worth knowing: stub outputs are empty files, so all five digests are the same (the SHA-256 of nothing), and the digest check catches a broken hasher or a wrong path, not outputs mixed up between samples; the per-sample names and paths are checked separately.
