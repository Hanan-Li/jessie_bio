# Agent protocol design

How agents and the control plane talk: leases, the three calls, the lease response, project files by digest, where outputs live, and the versioning rules for every format that crosses a process boundary. Code: `crates/protocol`, with `crates/api/src/agent_api.rs` and `crates/agent/src/client.rs` on either side.

Part of the design; the overview, and the rules every part follows, are in [`docs/DESIGN.md`](../DESIGN.md). Moved here from DESIGN.md on 2026-12-09 without changes to the text, apart from section references.

## 1. Leases

**Agent protocol (P0c).** Designed 2026-11-13. The messages are built (`protocol`, PR 1) and so is the control plane's side (`api`, PR 3); the agent's side, `agent serve`, is PR 5 (built in three parts; see the end of this section).

*Leases.* An agent doesn't own a job; it holds a **lease**: a time-limited claim ("mine until T") that it renews with heartbeats. A lease isn't the job's run time but how long the agent may go silent, so a 6-hour alignment simply keeps renewing. If heartbeats stop (crash, `kill -9`, lost power, network partition), the lease expires and the reaper returns the job to the queue (control-plane.md §1). This is the only way to tell a dead agent from a slow one. Same idea as Pub/Sub ack deadlines or SQS visibility timeouts.

- **Fencing.** Every lease carries an `attempt` number, incremented on each acquire. Heartbeats and results must echo it, and the control plane accepts only the current one: an agent cut off by a partition, whose lease was reassigned, gets `409 Conflict`, stops its run, and discards its work.
- **At-least-once.** A job can therefore run twice (the cut-off agent and its replacement). That must be harmless: outputs are content-addressed, and each attempt works in its own directory.
- **One clock.** Expiry times come from Postgres's `now()`, never from an agent's clock.
- **An expired lease that hasn't been reaped yet can still be renewed** (decided while building PR 3): the attempt is the fence, not the clock. Nobody else can hold the job until the reaper has moved it, and after that the attempt check fails. Refusing it would only turn a late heartbeat into lost work.
- **Results are idempotent.** If the agent's first `result` call got through but the reply was lost, sending it again returns 200 and changes nothing; only a different agent or attempt gets `409`.
- **Starting values:** lease 60 s, heartbeat every 20 s (two heartbeats can fail and the lease still holds), 3 attempts before a job is marked failed instead of retried, so a job that crashes agents can't take them all down in turn.
- **Commands ride on heartbeats.** Agents only call out (no inbound connections), so "cancel" is the reply to the next heartbeat. In `supervise`, "cancel" and "lease lost" become two more branches of the stop future, alongside Ctrl-C, SIGTERM and the time limit.


## 2. Messages

*Messages.* Three calls on the `/api/agent/*` surface:

```
POST /api/agent/lease                  → a lease response, or 204 No Content (poll again)
POST /api/agent/jobs/{id}/heartbeat    { attempt, progress }  → { action: continue | cancel }, or 409 (lease lost)
POST /api/agent/jobs/{id}/result       { attempt, result: JobResult }  → 200, or 409 (stale attempt)
```

The result call accepts bodies up to 64 MiB, since a `JobResult` lists every task (about 200 bytes each, so some 300,000 tasks); every other route keeps axum's 2 MB default.

Short polling with backoff first; long polling (the server holds the request until a job is queued, via `LISTEN/NOTIFY`) later.

As built (PR 5, part 2, `client.rs`): each call returns what the agent must act on as an enum, so "no work" (204), "lease lost" (409 on a heartbeat) and "stale" (409 on a result) are outcomes the caller has to `match`, not errors; errors are for an unreachable server, a refused token (401, with a hint to create a new one) or an unexpected status, described with the API's own error message. Every request has a 15 s timeout, so a hung connection can't hold a heartbeat past the 60 s lease. A blob download stops as soon as the body exceeds the size its reference promised, before the extra bytes are held in memory. The HTTP library honours `HTTPS_PROXY`/`NO_PROXY`, since on-prem networks often allow outbound traffic only through a proxy.

## 3. The lease response

*The lease response* is the agent's whole job description. It carries metadata only, never data bytes:

| Field | Contents |
|---|---|
| `format_version` | The message format version (see versioning below) |
| `lease` | `job_id`, `attempt` (the fencing token), `expires_at`, `heartbeat_every_secs` (server-tunable without upgrading agents) |
| `run` | `run_id` and the job's index in its plan, for logs and the agent's directories |
| `settings` | Nextflow version, hash algorithm, time limit: decided per compute environment by the control plane, no longer agent constants or CLI flags |
| `project` | The project's tree as `{digest, size}` (below). The agent fetches the tree like any blob, so everything it acts on was checked against a hash; an inline listing would have raised the question of whether it matched its digest. |
| `interface` | The `JobInterface` (`job.json`) |
| `inputs` | Each job input, **already resolved** by the scheduler (`from: run` → the dataset's files; `from: job` → the files recorded in that earlier job's result), as `{sample, uri, digest}` records. Digests let the agent verify inputs against what was registered; when to pay for that hashing is a policy for later. The agent writes the CSV manifests for Nextflow itself. |


## 4. Project files by digest

*Project files by digest, like Bazel's content-addressable store.* Each project file is a **blob** stored under its own digest, so a module shared by many projects (FastQC 0.1.0) is stored and downloaded once. A project is a **tree** listing path → `{digest, size}`; the tree is itself a blob, and its digest is the project's digest (a Merkle tree, like git trees, OCI manifests and Bazel's `Directory` messages). The lease carries the tree's reference; the agent fetches the tree and then only the blobs it lacks (`GET /api/agent/blobs/{digest}`). Tree paths are checked on both sides (relative, `/`-separated, no empty, `.` or `..` parts), because the agent writes files at those paths: a tree can never make it write outside its directory.

- Blobs never change, so they can be cached forever (HTTP `Cache-Control: private, max-age=31536000, immutable`, the digest as ETag). `private`, not `public`: a blob is served only to agents of environments whose jobs use it, so a shared proxy mustn't hand it to anyone else. Which blobs a tree lists is stored in `tree_entries`, so that check is one query.
- The agent hashes every blob it receives and rejects a mismatch; the size catches truncation early and lets it refuse oversized blobs.
- Agent cache: `~/.cache/jessie-agent/blobs/sha256/<2 hex>/<rest>`. Write to a temporary file, then rename into place, so a partial download is never visible; only verified bytes enter the cache. As built (`blobs.rs`): temporary files live in the cache's own `tmp/`, so the rename never crosses filesystems; a cached blob is verified again when read (cheap at these sizes) and fetched again if corrupt; a reference larger than 16 MiB is refused before downloading. The source is a trait (`BlobSource`), so tests use blobs in memory and `agent serve` the HTTP client.
- Storage: a Postgres `blobs` table in P0c (a project is a few KB of text); S3 later behind the same endpoint, which can redirect.
- The same "fetch by digest from a source, verify, cache" component will later serve input data (local disk now; S3 via presigned URLs, campus file servers) and reference genomes, where the real savings are: a reference index used by a thousand jobs on one agent is downloaded once. Data still never passes through the control plane.
- Batch lookups ("which of these do I lack?") can come later, like Bazel's `FindMissingBlobs` / `BatchReadBlobs`; one GET per blob is enough to start.
- `protocol` gains the blob and tree types and a shared "hash these bytes" function (so it depends on `sha2`); the API builds trees from the compiler's `NextflowProject`, the agent verifies them.

## 5. Outputs

*Outputs stay on the agent's machine in P0c.* (P1 adds one exception: report outputs and failure logs are uploaded to the control plane, DESIGN.md §3.7; the upload is in reports.md §2.) `result.json` records where each file is, including which agent or machine holds it; uploading to the workspace's storage (customer storage or S3) comes later. Until then, a job that reads another job's outputs must run where those outputs are: the scheduler places it on the same agent, or the same machine when agents share a filesystem. With one agent this happens by itself, but it is an explicit rule, so a second agent can never lease a job whose inputs it can't reach. The same "move work to data" idea as DESIGN.md §5.4.

An output may be a directory (Salmon's index, from M3): its digest is the digest of its tree, the same `Tree` as a project (§4), and its size the sum of its files (quantification.md §3).


## 6. Versioning

*Versioning.* Agents and the control plane are upgraded at different times, so an old agent will read messages from a newer control plane, and the reverse. For messages between separately deployed programs (`job.json`, the lease, heartbeat and result messages, `result.json`):

1. Readers **ignore unknown fields**.
2. Fields are only ever **added, each with a default** (`#[serde(default)]`).
3. Fields are **never renamed or removed**, and their meaning never changes; to change one, add a new field and retire the old.
4. **`format_version`** is an integer, bumped only for breaking changes; a reader that gets a newer version than it understands refuses the message with a clear "upgrade the agent" error instead of misreading it.
5. **New enum variants** break old readers even when unknown fields are ignored. Per enum: an `Unknown` fallback (`#[serde(other)]`) where a value is informational, such as task statuses; a `format_version` bump where the reader must act on it (job statuses, heartbeat actions, hash algorithms, cardinalities, input sources).

   Semantic types get a fallback too (`SemanticType::Unknown`): formats are added whenever a node with a new kind of data arrives, and making each one a breaking change would force an agent upgrade for every new node. `Unknown` only ever comes from reading a newer document: the node library rejects it in specs, and `can_connect` never connects it.

The canvas and node specs stay strict (`deny_unknown_fields`): the canvas is untrusted input, specs are curated in this repo, and a typo in either should fail loudly. Implemented in `protocol` (P0c PR 1): `FormatVersion` refuses a newer version during deserialization, so every reader gets the check without calling anything; a missing field means version 1, not "current", so old files keep reading as what they are. `job.json` and `result.json` carry `format_version`.
