# Agent design

The runner agent: what it does, local mode, the serve loop, its job directory, and how it is installed. Code: `crates/agent`. The messages it exchanges with the control plane are in [protocol.md](protocol.md).

Part of the design; the overview, and the rules every part follows, are in [`docs/DESIGN.md`](../DESIGN.md). Moved here from DESIGN.md on 2026-12-09 without changes to the text, apart from section references.

## 1. Overview

Every compute backend is an **agent** that registers with the control plane and **polls outbound-only over HTTPS** (no inbound firewall holes into institutional networks — the politically viable option for on-prem). A managed cloud environment is simply an agent the platform operates itself; an on-prem environment is the same agent binary installed by a sysadmin. GitLab-Runner-shaped.

Agent responsibilities:

- Lease jobs for its compute environment (lease + heartbeat + expiry semantics, control-plane.md §1)
- **Batch jobs:** materialize the generated Nextflow project, execute (local Docker executor in v1; Slurm/AWS Batch via Nextflow config later), stream task state transitions, logs, and metrics back
- **Analysis jobs:** run the node's container directly — no Nextflow session, no queue — for the fast interactive path
- Upload output artifacts + content hashes to the workspace data plane; register FileRecords via the API
- **Data gateway (sovereign tier):** broker byte access for UI previews when storage is on-prem

Agents authenticate with compute-environment-scoped tokens against a separate `/api/agent/*` surface (control-plane.md §3.3). The agent is a **Rust static binary** sharing a protocol-types crate with the API. The binary itself has no dependencies (today it is an ordinary glibc build; the static musl build comes with agent packaging in P2), but hosts running batch nodes also need a JVM + Nextflow (Nextflow is Groovy/Java, Java 17+). The agent either uses the site install (e.g. `module load nextflow` on HPC) or bootstraps and caches a pinned JRE + Nextflow version on first run — pinning the version per compute environment also serves reproducibility. Analysis-class nodes never touch the JVM.

## 2. Local mode

**Local mode (P0b).** Before it talks to any server, the agent runs one compiled job from disk: `agent run <project> --input <name>=<manifest> ... --run-dir <dir>`. P0c replaces only where jobs come from (a lease over HTTPS) and where results go (the API); the middle stays the same.

1. **Preflight**: Java 17+, Nextflow at the pinned version (enforced with `NXF_VER`), Docker reachable without `sudo` (skipped for stub runs).
2. **Stage**: read `job.json`; check every input has exactly one manifest of the right shape and every file it lists exists; write normalized copies (absolute paths) into the run directory. The project directory is never modified, so one compiled project can be run many times.
3. **Run**: `nextflow run` as a child process, in its own process group, from the run directory, both output streams drained concurrently into log files. A stop (Ctrl-C, a time limit, or SIGTERM to the agent itself) sends SIGTERM to Nextflow, which stops its containers; after a grace period, or at a second Ctrl-C/SIGTERM, the whole process group gets SIGKILL. SIGTERM to the agent (systemd, a sysadmin) is handled like any other stop, so Nextflow doesn't outlive a stop the agent can see and `result.json` is written; the job's status is then `interrupted`, meaning "retry it", distinct from `cancelled`. A stop the agent can't see is different: if the agent is killed with SIGKILL or crashes, Nextflow, in its own process group, keeps running as an orphan while the job is reaped and retried (DESIGN.md §12).
4. **Parse** `trace.tsv` into typed task records.
5. **Collect**: walk `results/<name>/<sample>/`, hash every file, write one output manifest per job output.
6. **Report**: `result.json` (a `protocol` type): status (`succeeded`, `failed`, `timed_out`, `cancelled`, `interrupted`), tasks, outputs with hashes and sizes, and warnings (e.g. an unparseable trace, which no longer prevents the report). In `agent serve` it is the body of the result call (`POST /api/agent/jobs/{id}/result`).

Run directory: `inputs/` (staged manifests), `work/` (Nextflow work dir), `results/`, `logs/`, `trace.tsv`, `outputs/` (output manifests), `result.json`.

- The trace is written with `raw = true` (times in milliseconds) and parsed by column name, never position.
- Outputs are collected only when the job succeeded, so a partial result is never mistaken for a full one. A failed job still records every task, which separates "a task failed on its data" (a failed task, with the tool's own error in its log) from "Nextflow or the pipeline failed" (no failed task).
- Output manifests use the same CSV format as input manifests, so one job's outputs feed the next job directly.
- A directory output (a Salmon index or quantification) is collected as one entry whose digest is its tree's digest, and its size is the sum of its files (quantification.md §3). A symlink inside it is refused. A report port that yields a directory is skipped with a warning: only files are uploaded.

Generated configs run task containers as the calling user (`docker.runOptions = '-u $(id -u):$(id -g)'`); with Docker's default of root, every file in `work/` belongs to root and the agent's user can't clean up.

Known issue: when a run is stopped, Nextflow exits about a second before Docker has removed the task container it was stopping, so the agent reports "stopped" slightly early. Fix by labelling each run's containers (e.g. `--label` in the run's Docker options) and waiting until none with that label remain; untagged `docker ps` filtering would also catch other jobs' containers on a shared host.

Failures are typed, because each kind gets a different response: the environment is wrong (fix the host), the inputs are wrong (fix the run request), a task failed (tell the scientist), the run was cancelled or timed out, or the agent itself broke (alert us).

Hashes are **self-describing**: `sha256:<hex>`, like container digests. The algorithm is an enum with one variant today; adding another (e.g. BLAKE3 for very large files) leaves old records readable.

## 3. The serve loop

*The serve loop, as built* (PR 5, part 3, `serve.rs`): `agent serve --server <url> --work-dir <dir> [--stub]`, with the token in `JESSIE_AGENT_TOKEN`. Preflight runs once at startup. The loop asks for work, sleeping 1 s after a 204 or an error and doubling to 30 s, back to 1 s after a job. For each lease:

1. A heartbeat task starts at once (a separate tokio task, every `heartbeat_every_secs`) and keeps going until the result is accepted, so the lease holds while the project downloads, while Nextflow shuts down after a cancel, and while a slow network delays the report. A failed heartbeat is only logged; a 409 ends it.
2. Prepare (`job_dir`), stage and run with the unchanged local-mode code; `NXF_VER` comes from the lease's settings, as do the hash algorithm and time limit.
3. `supervise` gets a `stop` future with four branches: the time limit, "cancel" from a heartbeat, "lease lost" from a heartbeat, and Ctrl-C/SIGTERM to the agent. A second signal kills Nextflow at once.
4. Reports, and for a failed or timed-out job its logs, are uploaded (`uploads.rs`, P1; reports.md §1-2): 3 tries per file, a refusal (4xx) not retried, and anything that doesn't upload becomes a warning in the result rather than a failure.
5. The result is posted, retried with backoff up to 12 times (about five minutes); results are idempotent, so a retry after a lost reply is harmless. A 409 means a newer attempt holds the job and the result is dropped.

What each ending reports, following control-plane.md §1's rule of retrying only what the infrastructure broke: a lease that contradicts itself or inputs missing from this machine are `failed` (they fail the same way everywhere), with the reasons as warnings; a failed download or write, or any other error in the agent itself, is `interrupted` (retried); a shutdown is `interrupted`; a cancel is `cancelled`; a lost lease reports nothing (the result would be refused) and the work is discarded, though `result.json` stays on disk. Ctrl-C and SIGTERM both mean "shut down" in `serve`, since for a service they ask the same thing.

## 4. The job directory

The agent writes all of this to disk in the layout local mode reads today (`jobs/<job_id>/<attempt>/`), then runs the unchanged stage → run → collect code. Local mode becomes the special case where the lease came from a directory.

As built (PR 5, part 1, `job_dir.rs`): `jobs/<job_id>/<attempt>/` holds `lease.json` (the lease as received, for debugging), `project/` (the tree's files), `manifests/<name>.csv` (each resolved input, per-sample files grouped by sample in the order they arrive, so R1 stays before R2) and `run/`, the empty run directory that staging fills. Before writing anything the agent checks the lease against itself and reports every problem: each interface input has files of the right cardinality, per-sample files name a sample and per-dataset files don't, there are no extra inputs, and the job id and input names are safe as directory and file names. After fetching the tree it checks that the project's `job.json` equals the lease's `interface`, since staging reads the former and the inputs were checked against the latter. Problems are of two kinds, because `agent serve` answers them differently: a **bad lease** fails the same way on every agent, so retrying is pointless; a failed download or write might succeed next time. An attempt directory that already exists is refused rather than reused. Dataset files (inputs under the data roots) must still have the size and digest they were added with, checked through the agent's digest cache so an unchanged file isn't read again (samplesheets.md §6); a changed one is a bad lease. Earlier jobs' outputs are only checked to exist (in staging). Trees carry no file modes, so a module's helper scripts (nf-core's `bin/`) would arrive without the executable bit; none of today's modules has one. A lease input whose URI is an `https://` URL (a Reference step's file, quantification.md §2) is downloaded while the job is prepared: streamed to a temporary file while hashed, checked against its size and digest, then renamed into the reference store (`~/.cache/jessie-agent/references/<alg>/<2 hex>/<rest>/<file name>`, `--references-dir`), where later jobs find it. The manifests get the local path. Wrong content is a bad lease; a network error is retried.

## 5. Installing an agent

*Installing an agent* (designed 2026-11-26 in the architecture review; packaging is P2). Today the agent is built from source and run in a terminal by a developer: `agent serve` with the token in `JESSIE_AGENT_TOKEN`, as a user in the `docker` group, with Java and Nextflow already installed. A real install on a lab's Linux server:

1. **A release**: one static binary (the musl build), with a checksum and a signature, built by CI for each tag.
2. **A dedicated system user**, `jessie-agent`, not a person's account, with the work directory and blob cache under `/var/lib/jessie-agent`.
3. **A config file**, `/etc/jessie-agent/config.toml`: the control plane's URL, the work directory, the data roots (DESIGN.md §8.4, layer 1) and resource limits. The token lives in its own file, readable only by that user (mode 0600), rather than in an environment variable.
4. **Registration** (P2): an admin creates a short-lived **one-time registration token**, and `agent register` exchanges it for the agent token, which never leaves the machine, as GitLab Runner does. Until then, `api create-agent` prints the token for someone to copy.
5. **A systemd service.** It also closes the orphan gap (DESIGN.md §12): systemd runs the agent and everything it starts in one cgroup and cleans up the whole group, so even after a SIGKILL or a crash Nextflow can't outlive it. The settings matter: `KillMode=mixed` sends SIGTERM only to the agent, so the graceful stop (agent → Nextflow → containers) runs as designed, and only what is left at the end is killed; `TimeoutStopSec=90`, longer than the agent's 60 s grace period; `Restart=on-failure`.
6. `agent check`, then `systemctl enable --now jessie-agent`.

**HPC clusters are different.** They almost never allow Docker (it is root-equivalent) and use **Apptainer** (formerly Singularity) instead. Nextflow supports it and nf-core modules name Apptainer images, but the generated `nextflow.config` hard-codes Docker, so the container engine must become a per-compute-environment setting carried in the lease's `settings`, like the Nextflow version, before the first HPC user. The agent runs on a login node without root, so instead of a system service it runs under `systemd --user` with lingering enabled, or the site's admins run it. With the Slurm executor tasks run on other nodes, so the work directory must be on the shared filesystem, and Nextflow usually comes from `module load nextflow`.

**Managed cloud**: the same binary, in a container image with Java and Nextflow, on an instance we operate.

**What a sysadmin must allow**: outbound HTTPS to the control plane, to the container registry (quay.io or a local mirror) and to Nextflow's download site, unless the install bundles Nextflow. Air-gapped sites mirror the last two.

**Upgrades**: restarting an agent is already safe (the running job becomes `interrupted` and is retried) but throws away its progress. A **drain** mode (stop leasing, finish the current job, exit) makes upgrades free. `format_version` already protects an old agent from messages it can't read.
