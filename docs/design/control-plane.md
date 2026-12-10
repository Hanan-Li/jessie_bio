# Control-plane design

The job queue and dispatch, the data model in Postgres, and authentication and roles. Code: `crates/api` (queue, migrations).

Part of the design; the overview, and the rules every part follows, are in [`docs/DESIGN.md`](../DESIGN.md). Moved here from DESIGN.md on 2026-12-09 without changes to the text, apart from section references.

## 1. Job queue & dispatch

**Postgres-backed queue** in the control-plane database — no Redis, no Celery, no separate broker. A `jobs` table claimed with `SELECT … FOR UPDATE SKIP LOCKED`, plus lease/heartbeat/expiry columns, retry-with-backoff via `run_at`, a reaper for expired leases, and optional `LISTEN/NOTIFY` for low-latency pickup. Lease semantics (fencing by `attempt`, the database clock, at-least-once delivery) are in protocol.md, *Agent protocol*. The three core statements:

```sql
-- acquire: claim one queued job atomically; concurrent agents skip locked rows
UPDATE jobs SET state = 'leased', agent_id = $1, attempt = attempt + 1,
                lease_expires_at = now() + interval '60 seconds'
WHERE id = (SELECT id FROM jobs WHERE state = 'queued' AND compute_env = $2
            ORDER BY created_at FOR UPDATE SKIP LOCKED LIMIT 1)
RETURNING id, attempt;

-- heartbeat: renew only if this agent still holds this attempt (0 rows: lease lost)
UPDATE jobs SET lease_expires_at = now() + interval '60 seconds'
WHERE id = $1 AND attempt = $2 AND state = 'leased';

-- reaper: expired leases go back to the queue (or fail after the last attempt)
UPDATE jobs SET state = 'queued' WHERE state = 'leased' AND lease_expires_at < now();
```

The acquire query also filters on `run_at <= now()` (retry backoff) and on placement (below).

Why:

- **One fewer stateful system** for a solo operator; rides Postgres backups/HA.
- **Transactional enqueue:** creating a Run and its dispatch job commit atomically; marking a Task done and enqueuing downstream nodes is atomic. Eliminates the dual-write bug class entirely — significant correctness-for-free in a DAG scheduler.
- **Queryable:** the queue is SQL, joinable against runs/tasks for dashboards and debugging.
- **Scale headroom:** see *Why Postgres, and when to revisit* below.

Two consumer types:

- **Control-plane workers** (tokio tasks in the API process) consume directly: DAG scheduling steps, cache-key resolution, notifications, cleanup.
- **Runner agents never touch Postgres.** They call `POST /api/agent/lease`; that endpoint's implementation is the SKIP LOCKED query filtered to the agent's compute environment. Table lease semantics map 1:1 onto the agent protocol.

Rules: never hold a queue transaction open during work (claim → commit → work → update); a long Nextflow execution is **not** a held job — the job is *dispatch & monitor*; the agent owns the hours-long run and reports state transitions.

Implementation: hand-rolled with sqlx (~200 lines), so the queue and the agent API share one model and one set of types. Lease semantics are load-bearing enough that owning this code beats adopting a job-queue crate. All queue SQL lives in one module of the API crate (`acquire`, `heartbeat`, `complete`, `reap`, `cancel`); nothing else writes the `jobs` table.

**Job states** (decided 2026-11-16; built in P0c PR 3). A job is one entry of an `ExecutionPlan`: a segment or an analysis node.

| State | Meaning | Leaves by |
|---|---|---|
| `blocked` | Waiting for the jobs it depends on | → `queued` when they have all succeeded; → `skipped` if one failed |
| `queued` | Ready: inputs resolved, waiting for an agent | → `leased` when an agent acquires it; → `cancelled` |
| `leased` | An agent holds the lease and is running it | → a final state when its result arrives; → `queued` when the lease expires or the result is `interrupted` (attempts left); → `failed` (no attempts left) |
| `succeeded`, `failed`, `cancelled`, `skipped` | Final | — |

Every transition is a conditional update (`UPDATE … WHERE id = $1 AND state = 'leased' AND attempt = $2`): zero rows means another actor (an agent, the reaper, a cancel) moved the job first. Compare-and-set, the same idea as fencing, on every change.

**Who moves jobs.** There is no separate scheduler process: each transition happens inside the transaction that causes it.

1. **Launch** (one transaction): insert the run and all its jobs; jobs without dependencies start `queued` with inputs resolved from the dataset, the rest `blocked`.
2. **Acquire and heartbeat**: the agent protocol (protocol.md).
3. **A result** (one transaction): record the job's final state and its outputs; for each dependent job whose dependencies have now all succeeded, resolve its inputs from the stored outputs and move it to `queued`. Either all of it happens or none, so "job done but nothing downstream started" can't occur.
4. **The reaper**: a tokio task in the API process, every ~10 s, handling expired leases. Safe with several API replicas, because it claims rows with `SKIP LOCKED` too.
5. **Cancel** (the scientist): `blocked` and `queued` jobs → `cancelled` at once; `leased` jobs get `cancel_requested`, the next heartbeat reply says "cancel", and the agent's result moves the job to `cancelled`. If that agent is dead, the reaper sees the flag on the expired lease and cancels rather than requeues.

Inputs are resolved when a job becomes `queued`, not when it is leased: the lease response is then a plain read, identical across retries. A blocked job's `resolved_inputs` already holds its run inputs (from launch); queueing adds its `from: job` inputs, read from `job_outputs` in the order the agent reported them (R1 before R2).

**One run, one writer at a time** (found while building PR 3). Every transaction that changes a run's jobs (a result, the reaper, cancel) first locks the run's row (`SELECT … FOR UPDATE`), always run before job, so they can't deadlock. Without it, when the last two jobs of a run finish at the same moment, each transaction sees the other job as unfinished (neither has committed yet), so neither queues the job that needs both, and neither marks the run succeeded: the run hangs. Postgres's default isolation, READ COMMITTED, gives each statement a fresh snapshot, so once the lock is held, the next statement sees what the previous holder committed. A test runs this race and fails if the lock is removed. Acquire and heartbeat change one job each and don't take the run lock, so the hot path never waits for it.

**Retry policy.** Retry what the infrastructure broke; never retry what will fail the same way again.

| Outcome | Retry? |
|---|---|
| Lease expired (agent crashed, network partition) | Yes, after a backoff |
| `interrupted` (agent shut down) | Yes, immediately |
| `failed` with a failed task (the tool rejected its input) | No: show the scientist the tool's error |
| `failed` with no failed task (Nextflow or the pipeline errored) | No, for now: retrying could hide pipeline bugs |
| `timed_out` | No: the limit was a decision |

At most 3 attempts (`max_attempts`); `interrupted` counts as an attempt, so an agent that is restarted over and over can't hold a job forever. Backoff via `run_at` (+30 s, then +2 min). After the last attempt the job is `failed` ("the agent was lost 3 times"), so a job that crashes agents can't take them all down in turn. An agent runs preflight before it leases anything, so a broken host never takes leases it can only fail.

**Run state** is stored on the run and updated in the same transaction as the job change behind it, not computed from jobs on every read (run lists are the most-viewed screen): `running` while any job is unfinished; `succeeded` when all jobs succeeded; `failed` as soon as one job fails, with every job downstream of it, directly or not, `skipped` while unrelated branches keep running; `cancelled` when the scientist cancels.

**Placement.** While outputs stay on agents' disks (protocol.md §5), resolving a job's inputs also fixes where it can run: if any input lives on agent A, the job gets `pinned_agent = A`, and acquire adds `AND (pinned_agent IS NULL OR pinned_agent = $agent_id)`. If A is gone for good, its outputs went with it: a pinned job left `queued` too long fails ("the agent holding this job's inputs is gone"), and only rerunning the upstream job helps (not built yet: DESIGN.md §12). If a job's inputs are on two different agents, no agent can run it, so it fails when it would be queued. Uploading outputs to shared storage removes both limits.

**Analysis jobs** are rejected when a run is launched ("analysis jobs aren't supported yet"), as parameters are rejected at validation, rather than queued forever with no agent able to run them.

**Tables** (as built in `migrations/0002_queue.sql`; this is the outline):

```
runs             (id, project_id, pipeline_version_id, state, created_at, finished_at)
jobs             (id, run_id, job_index, kind,
                  state, attempt, max_attempts, run_at,           -- queue
                  agent_id, lease_expires_at, cancel_requested,   -- lease
                  compute_env, pinned_agent,                      -- placement
                  project_tree, interface, resolved_inputs,       -- what the lease response sends
                  result, failure_reason)                         -- outcome
job_dependencies (job_id, depends_on_job_id)
job_outputs      (job_id, name, position, sample, uri, digest, size, agent_id)   -- becomes FileRecords (§2)
compute_envs     (id, nextflow_version, hash_algorithm, time_limit_secs)  -- the lease's settings
agents           (id, name, compute_env, token_digest, agent_version, last_seen_at)
tree_entries     (tree_digest, path, blob_digest)                       -- which blobs a project uses
```

Constraints make some bad states impossible to write: a `leased` job always has an agent and an expiry, and no other job has an expiry; an output file can be recorded only once (`job_outputs`' primary key is `(job_id, name, position)`); a compute environment can only name a hash algorithm the code knows. Partial indexes cover the two queries that run constantly: queued jobs per environment, and leased jobs by expiry.

**Why Postgres, and when to revisit.** The queue stays small because a job is a whole segment, minutes to hours long; per-sample tasks are scheduled by Nextflow inside it. Even at 10,000 runs a day × 5 jobs, that is about 0.6 jobs per second; the heaviest load is heartbeats, about 500 single-row updates per second with 10,000 jobs running at once. A well-provisioned Postgres commonly sustains thousands to tens of thousands of such updates per second. Airflow runs several schedulers on this same `SKIP LOCKED` pattern, and Temporal can run on Postgres: workflow state is a database problem first.

A distributed queue (SQS, Pub/Sub, Kafka) would cost more than it gains: enqueueing would no longer be transactional with the state change (needing an outbox table, i.e. a queue in Postgres anyway); leases and fencing would still live in Postgres (SQS's visibility timeout has no fencing token; Pub/Sub's ack deadline caps at 10 minutes, against jobs of hours); Kafka is a log, not a work queue; and it is one more system to run.

Scaling steps, in order:

1. **Tuning**: a partial index on `state = 'queued'`; cheaper heartbeats (every Postgres `UPDATE` writes a new row version for vacuum to clean up, so: one heartbeat per agent covering all its jobs, longer intervals for long-running jobs, lease columns in a narrow table of their own); long polling; moving finished jobs out (time partitions or an archive table).
2. **Bigger hardware and read replicas** for dashboards and run lists.
3. **Sharding** by workspace or compute environment, a boundary the design already has (a sovereign institution may run its own control plane).
4. **A dedicated queue system**, only on these signals: thousands of state changes per second sustained, a control plane active in several regions at once, or lock waits on the queue table in profiles. Keeping all queue SQL in one module keeps that replacement contained.


## 2. Data model (Postgres)

```
Workspace ─┬─ Members (identity, workspace role)
           ├─ ComputeEnvironments (runner registrations, data-plane config, agent tokens)
           ├─ NodeRegistry (NodeSpec versions: ports, param schema, container digest, class)
           ├─ ReferenceRegistry (genomes, annotations, prebuilt indexes)
           └─ Projects
                ├─ ProjectMembers (user, project role)
                ├─ Datasets ── Samples ── FileRecords (uri, size, digest, semantic type)
                ├─ SampleSheets
                ├─ Pipelines ── PipelineVersions (canvas graph JSON; immutable once run)
                └─ Runs
                     ├─ binding: PipelineVersion + Dataset(s) + param overrides + ComputeEnv
                     ├─ Tasks (per node execution: state, logs ptr, metrics, cache key)
                     └─ Artifacts (output FileRecords + ReportArtifacts: Vega-Lite spec + data)
```

- **Provenance is foreign keys:** `Artifact → Task → Run → input FileRecords → Samples`. No separate lineage system.
- **FileRecords store a URI into the workspace data plane, never bytes** — the sovereignty boundary made concrete in the schema. The digest is self-describing (`sha256:<hex>`, agent.md), computed by the agent, the only component that touches bytes.
- Audit events: append-only table (who launched/deleted/changed membership, when).


## 3. AuthN / AuthZ

### 3.1 Roles — two levels, fixed

**Workspace roles:** Owner (everything incl. workspace deletion) · Admin (members, compute environments, node registry; sees all projects) · Member (sees only projects they're added to).

**Project roles:** Maintainer (membership, deletion, everything) · Editor (upload, build, launch) · Viewer (read-only, incl. reports & provenance).

Persona mapping: facility staff → Admin; PI → Maintainer; bench scientist → Editor; external collaborator → Member + Viewer on one project.

Decisions:

- **The project is the sole authorization boundary for data.** Everything inside inherits its ACL; no per-dataset/per-file permissions ("more sensitive" ⇒ its own project). This single rule avoids the per-object-ACL rabbit hole.
- **Any Member can create projects** (creator becomes Maintainer) — self-serve, noob-friendly by default. A workspace setting can restrict creation to Admins for facilities wanting gated intake.
- **No public share links in v1.**
- Pipelines are project-scoped; a workspace-level **published-templates shelf** (Admin-curated) is how facility bioinformaticians distribute validated pipelines — the adoption wedge, concretely.
- Fixed roles only; no custom role builder. Teams/IdP-group mapping deferred to SSO phase.

### 3.2 Enforcement — deliberately simple

No policy engine. (1) A static permission matrix in code (`{"run.launch": {Editor, Maintainer}, …}`) — unit-testable, greppable, self-documenting. (2) An axum extractor / `require(project_id, permission)` guard resolving effective role (Admin/Owner short-circuit). (3) **List endpoints always filter via membership joins** — object-level checks on by-id GETs *and* joins on lists; IDOR via guessed run IDs is the classic bug class here.

**Presigned URLs** are bearer tokens: authorize at minting, ~5-minute TTL, never logged.

### 3.3 Agents are not users

Compute-environment-scoped tokens; separate `/api/agent/*` surface limited to: lease jobs for own environment, report task state, upload artifacts for assigned runs. Agents can never browse project data — essential once agents run on-prem outside the trust boundary. Schema includes an optional per-environment project allowlist ("clinical projects only run on-prem"); UI for it deferred. Concrete per-request scoping (heartbeats and results only for the agent's own lease and attempt, blobs only for its environment's jobs) is in api.md.
