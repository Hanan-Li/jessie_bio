# Jessie's Bioinformatics Platform — Design Document

**Status:** Draft v3 · **Date:** 2026-11-11, last updated 2026-12-09, split into component docs (v2: 2026-09-27, v1: 2026-09-14) · **Author:** David (with design assistance from Claude)

**Implementation:** P0a (compiler) and P0b (agent, local mode) are built and merged; P0c (control plane) is built: the protocol, the API skeleton, the queue with the agent endpoints, the UI endpoints with launch, `agent serve`, and the end-to-end test in CI (design/api.md, build order). See §10.

**Design documents.** This file is the overview. Each component has its own design in `docs/design/`, and each fact lives in one place:

- [design/compiler.md](design/compiler.md): the type system, the compiler and node specifications
- [design/agent.md](design/agent.md): the runner agent: local mode, the serve loop, its job directory, installing it
- [design/protocol.md](design/protocol.md): the agent protocol: leases, messages, project files by digest, outputs, versioning
- [design/control-plane.md](design/control-plane.md): the job queue and dispatch, the data model, authentication and roles
- [design/api.md](design/api.md): the control-plane API
- [UX.md](UX.md): the web UI and the frontend architecture; [AI_ASSISTANT.md](AI_ASSISTANT.md): the AI assistant

Section numbers below are kept from before the split (2026-12-09), so older references still land: a moved section is a heading with a link.

---

## 1. Vision

A **no-code, scientist-focused bioinformatics platform**: bench scientists visually compose analysis pipelines from curated, typed building blocks, run them on managed cloud or institutional hardware, and get interactive, provenance-tracked figures and tables — without writing code, editing config files, or knowing what a BAM index is.

The contrast with existing tools is deliberate:

- **Seqera Platform** is powerful but developer-focused — it assumes you can write or at least read Nextflow. We target the scientist who cannot and shouldn't have to.
- **Galaxy** proved visual workflows in bioinformatics but sits at tool-level granularity, so building a workflow still requires bioinformatician-level knowledge. We compose at the level scientists think in.

Three product pillars:

1. **Visual pipeline builder** — drag-drop canvas of typed nodes; invalid pipelines are impossible to construct.
2. **Data platform** — projects, datasets, samples, files, and figures as first-class objects with end-to-end provenance.
3. **Hybrid execution** — one hosted control plane; pipelines run on managed cloud compute or on institutional hardware via a lightweight agent, chosen per-run.

**Target users:** institutions and core facilities — facility bioinformaticians (who curate), bench scientists (who run), PIs (who oversee), and external collaborators (who view).

**Strategic wedge:** the platform turns an institution's bioinformatics core from a ticket queue into a *node/template publisher* serving its bench scientists.

---

## 2. Personas

| Persona | Needs | Platform role |
|---|---|---|
| Bench scientist | Run standard analyses on their data, get figures, no code | Project Editor |
| PI | Oversight, membership control, provenance for papers | Project Maintainer |
| Facility bioinformatician | Cross-project support, curate nodes/templates, manage compute | Workspace Admin |
| External collaborator | View one project's results, nothing else | Member + Viewer on one project |
| IT / facility director | Member management, compute environments, audit | Workspace Admin/Owner |

---

## 3. Product Surface

### 3.1 Pipeline Builder (the canvas)

A React Flow canvas where users drag **nodes** from a palette, connect typed ports, and configure parameters via generated forms.

**Node granularity — three levels:**

- **Tool-level (the P1 palette):** one node = one tool (FastQC, fastp, Salmon, DESeq2). Each batch node is one vendored nf-core module, the only granularity one person can build and test well. *Decided 2026-12-09 (P1 review), replacing the original plan of a stage-level default palette with tool-level deferred.*
- **Pipeline-level presets = templates:** a template is a pre-wired canvas of nodes (e.g. "Standard RNA-seq") that the user opens and may modify. Templates solve cold-start, teach composition by example, and give scientists the stage-level view they think in ("QC, quantify, differential expression") without a separate kind of node.
- **Stage-level (later, maybe):** one node = one coherent scientific step ("Align & quantify (RNA-seq)"), roughly an nf-core subworkflow. Only if templates turn out not to be enough.

**Execution semantics:** canvases are **static DAGs** in v1. No conditionals, no loops. Per-sample scatter/gather is expressed through the type system (below), not control flow.

### 3.2 Type system

Moved to [design/compiler.md](design/compiler.md) §1.

### 3.3 The compiler

Moved to [design/compiler.md](design/compiler.md) §2.

### 3.4 Node specification

Moved to [design/compiler.md](design/compiler.md) §3.

### 3.5 Samplesheet builder

Mapping uploaded files to samples/conditions/replicates is the most error-prone step in real genomics, so it gets a dedicated, opinionated UI (arguably the most valuable screen in the product):

- Guided flow: upload/point at files → automatic R1/R2 pair detection → filename-pattern extraction of sample names → editable grid for conditions/replicates/covariates
- Validation before launch: missing pairs, duplicate samples, conditions with n=1, inconsistent lanes
- Output is a first-class `SampleSheet` object bound to a Dataset, reusable across runs

### 3.6 Runs & monitoring

- Launch = pick pipeline version + input dataset(s) + parameter overrides + compute environment
- Run monitor: DAG view with per-node state, logs, and resource metrics streamed from the agent
- Pre-launch cache preview: "this change re-executes 2 of 14 nodes" (§5.2). A time estimate is added only for nodes that have run before, from their last recorded task durations, which job results already carry (decided 2026-12-09)

### 3.7 Results experience — reports are first-class

Scientists want figures and tables, not a file browser. Visualization nodes emit **structured report artifacts: a Vega-Lite plot spec + underlying data**, not just a PNG. The platform renders them natively — interactive volcano plots, sortable DE tables, embedded MultiQC — attached to the run and surfaced in the project.

Every figure is traceable to the exact run, parameters, node versions, and input samples that produced it. *"Click any figure from your lab and see exactly how it was made"* is the provenance story, and it falls out of the data model (design/control-plane.md §2) rather than a bolted-on lineage system. PNG/SVG export for papers comes free with Vega-Lite. (P1 shows nf-core's own plots instead, see below.)

*Decided 2026-12-09 (P1 review):*

- **Everything is a report:** plots (Vega-Lite spec + data), tables (e.g. DE results, sortable and searchable), and tool HTML (MultiQC, FastQC). MultiQC comes first: it exists today and exercises the upload and the sandbox below.
- **Bytes reach the browser by upload.** After a job, the agent uploads its report-typed outputs (`HtmlReport`, `ReportArtifact`), with a size cap, to the control plane, which stores them by digest behind a storage interface (a local directory in development, S3 later). Bulk data (FASTQ, BAM) stays where it is. Long term agents can write all outputs to S3 buckets, both in the managed tier and as an option for the other tiers (§4.2); for sovereign sites, report upload becomes a per-environment setting.
- **Tool HTML is untrusted.** It is shown in a sandboxed iframe (`sandbox="allow-scripts"`, never `allow-same-origin`) with a strict CSP, so a report can't read the user's session. Vega-Lite specs are data that the platform renders itself, with loading of external URLs turned off.
- **Viewing vs. science.** Hover, zoom, sort, gene search and PNG/SVG export happen in the browser at once. Anything that changes the science (a padj threshold, the contrast) is a node parameter: changing it re-runs that node and its descendants, which the cache (§5.2) keeps cheap. The browser never re-filters a figure, so what is on screen always matches its provenance. Until analysis nodes run on the fast path (§3.8), those re-runs go through Nextflow and are slower.
- **Results live on the canvas.** The run page's graph is the results view: each step card shows a thumbnail of its report, and selecting the step opens the full report with its parameters and inputs in the side panel. A list of a run's results is a secondary index; a project-wide gallery comes with projects.
- **P1 uses nf-core's plots as they are.** The shinyngs modules emit PNG plus Plotly HTML, not Vega-Lite; P1 shows them through the sandboxed iframe. The DE results table (a TSV from DESeq2) is rendered by the platform as a sortable, searchable table. Platform-owned Vega-Lite plots can come later, if the nf-core ones look out of place.

How it is built (the upload, storage, the sandbox and signed links, the run page): [design/reports.md](design/reports.md).

### 3.8 Interactive analysis (v1 approach)

No hosted notebooks in v1. Instead, **analysis nodes** are cheap to re-run: a scientist tweaks a p-value threshold on a plot node and only the affected downstream sub-DAG re-executes (§5), targeting sub-30-second re-render. Hosted notebooks are a possible later phase; "export and analyze elsewhere" always works via export.

---

## 4. Architecture Overview

```
┌────────────────── Control Plane (hosted, cloud) ──────────────────┐
│  Web UI (Next.js + React Flow)                                    │
│  API (Rust/axum) · Auth (Clerk; SSO via WorkOS later)             │
│  Postgres: projects, samples, runs, file records, provenance,     │
│            node registry, job queue (SKIP LOCKED)                 │
│  Compiler (canvas → Nextflow DSL2) · DAG scheduler · Cache index  │
└──────────────────────────────┬────────────────────────────────────┘
                               │  outbound-only HTTPS (poll / stream)
            ┌──────────────────┼──────────────────────┐
       ┌────┴─────────┐  ┌─────┴─────────┐  ┌─────────┴──────────┐
       │ Runner agent │  │ Runner agent  │  │ Runner agent       │
       │ Managed EC2  │  │ Slurm / HPC   │  │ Customer AWS       │
       │ + platform S3│  │ + on-prem     │  │ (BYO account)      │
       │              │  │   storage     │  │ + customer S3      │
       └──────────────┘  └───────────────┘  └────────────────────┘
                    Workspace data planes (bytes live here)
```

This is the target. **As built (end of P0c):** no Web UI yet (`curl` and scripts call the UI endpoints); no Clerk, only a development token (design/api.md); no separate DAG scheduler, since each job transition happens inside the transaction that causes it (design/control-plane.md §1); no cache index yet (§5.2). Agents use Nextflow's local executor with Docker, and their data plane is their own disk: outputs stay there (design/protocol.md §5). The API server is one binary that also runs the reaper and the setup commands, with the compiler inside it as a library.

**Core principle: the control plane stores metadata only; bytes live in the workspace data plane.** This single rule resolves the tension between "seamless managed product" and "institutions won't put sensitive data on a third-party site."

### 4.1 Runner agent — one execution abstraction

Moved: the agent itself (local mode, the serve loop, its job directory, installing it) to [design/agent.md](design/agent.md); the agent protocol (leases, messages, project files by digest, outputs, versioning) to [design/protocol.md](design/protocol.md).

### 4.2 Deployment tiers (sovereignty model)

Same UI, same nodes, same everything — a workspace differs only in *where its data plane lives*:

| Tier | Data plane | Who it's for |
|---|---|---|
| **Managed** | Platform-provisioned S3 prefix + platform-operated compute, isolated per workspace | Trials, teaching, small labs, non-sensitive data. Zero-config onboarding funnel. |
| **BYO cloud** | Customer's AWS/GCP account via cross-account role; platform provisions compute + buckets there | Institutions fine with cloud but requiring data under their own agreements (most of them) |
| **Sovereign** | On-prem storage + HPC via the runner/data-gateway agent; only metadata leaves campus | Clinical/GDPR-strict environments, HPC-invested institutions |

Byte access from the browser:

- Cloud data plane → short-lived **presigned URLs**; bytes flow storage→browser directly.
- On-prem → the agent serves file ranges through its outbound connection (relay), or exposes a campus-internal endpoint so bytes never leave the network for on-campus users.

**Metadata sensitivity caveat:** sample names can be identifying in clinical contexts. The sovereign tier should eventually support a "no sample-level metadata leaves campus" mode / client-side field encryption; decided early because it constrains control-plane search. Deferred past v1, but the schema keeps sample-level metadata in clearly separable columns.

---

### 4.3 Control-plane API

Moved to [design/api.md](design/api.md).

## 5. Execution Model

### 5.1 Two execution classes

| | Batch nodes | Analysis nodes |
|---|---|---|
| Examples | Alignment, quantification, variant calling | DE test, filtering, plots, tables |
| Execution | Compiled into generated Nextflow workflow; scheduled on cluster/cloud | Agent runs container directly on a warm executor |
| Latency | Minutes–hours (progress bar) | Target < 30 s from "Apply" to new plot |

Same node spec, same cache, same provenance — a `class` field routes execution. Scientists never see the distinction.

*Decided 2026-12-09 (P1 review).* In P1, analysis nodes run as ordinary Nextflow processes, like batch nodes, so the queue, agent, reports and provenance need no second execution path. nf-core already has the modules: `deseq2/differential`, `shinyngs/staticexploratory` (PCA, boxplots, density, sample dendrogram), `shinyngs/staticdifferential` (volcano) and `gsea/gsea`, which nf-core/differentialabundance uses together. A re-run costs Nextflow's start-up (roughly 10–20 s) on top of the work. The `class` field stays, so the direct warm-container path can come later, when the latency matters.

### 5.2 Content-addressed caching

Every node execution is memoized by **cache key = hash(node id + version, resolved parameters, input artifact hashes)**. At dispatch, the scheduler skips any node whose key has a cached artifact and wires cached outputs downstream. One mechanism, three features:

1. **Durable resume** — failed runs relaunch and skip prior successes; survives across runs, machines, and users (stronger than Nextflow `-resume`).
2. **Interactive analysis** — changing a plot threshold changes only that node's and descendants' keys; the 6-hour alignment is untouched. Enables the pre-launch "what will re-run" preview.
3. **Cross-user dedup** — same data + same params in a workspace = one execution. Real cost savings at facility scale.

**Required discipline: immutability.** Node versions pinned per pipeline version; containers pinned by digest; input files content-hashed at registration. This same discipline underwrites provenance.

*Decided 2026-12-09 (P1 review).* The key also includes the container digest. Outputs live on agents' disks (design/protocol.md §5), so a cache entry records which agent holds them, and a hit counts only for a job that can run there. Cached nodes are pruned before codegen, so a segment runs only what changed. Two prerequisites: containers pinned by digest, and stub runs marked as stubs (§12), since a stub's placeholder outputs must never enter the cache. The pre-launch preview says how many nodes re-run ("2 of 14"), with a time estimate only from the last recorded durations of nodes that ran before (§3.6).

### 5.3 Reference data

- Reference-consuming nodes expose a **`Genome` dropdown** ("Human GRCh38, Ensembl 110") — never a file input.
- Behind it: a platform-curated **reference registry** — versioned, content-hashed entries (FASTA, GTF, prebuilt indexes) in a platform bucket. In the compiler they resolve to ordinary typed inputs, so provenance and caching cover them automatically; index building is itself a memoized node (first user pays, everyone else hits cache).
- Per-workspace custom references (unusual organisms/annotations) use the same registry, project-scoped. v1 ships human + mouse.
- *Decided 2026-12-09 (P1 review).* With no platform bucket yet, the P1 registry is a short curated list (Ensembl GRCh38 and GRCm39, one release) of download URLs with digests. An agent downloads an entry once, verifies its digest and keeps it; building the Salmon index is an ordinary cached node. How it is built (a Reference step whose spec holds the list, downloads into an agent-side store): [design/quantification.md](design/quantification.md) §2.

### 5.4 Multi-machine and multi-environment execution

Three distinct levels, adopted in this order:

1. **Many machines, one environment (native Nextflow).** A single Nextflow head process submits each task as its own job to Slurm / AWS Batch / Kubernetes — 24 samples ⇒ up to 24 machines. A config change (executor + shared work dir: S3 on Batch, shared filesystem on HPC), not an architectural one. MVP uses the local executor (one EC2 box); AWS Batch is the P2 upgrade.
2. **Whole-run placement across environments (burst).** The scheduler sends an entire run to whichever eligible environment has capacity ("HPC queue is 3 days deep → run in cloud"). One placement decision per run; subject to the per-environment project allowlist.
3. **Segment placement across environments.** Different segments of one run execute in different environments, with the control plane coordinating artifact transfer at boundaries. Governed by the **"data flows downhill"** rule: a boundary may cross environments only when the crossing artifacts are small derived data (e.g. a count matrix — megabytes), never raw data (FASTQ/BAM — tens to hundreds of GB), and only when sovereignty policy permits. Canonical case: align on campus HPC, analyze in cloud; only the count matrix leaves campus.

---

## 6. Job Queue & Dispatch

Moved to [design/control-plane.md](design/control-plane.md) §1.

---

## 7. Data Model (control plane, Postgres)

Moved to [design/control-plane.md](design/control-plane.md) §2.

---

## 8. AuthN / AuthZ

### 8.1–8.3 Roles, enforcement, agents are not users

Moved to [design/control-plane.md](design/control-plane.md) §3.

### 8.4 Trust and threat model

Decided 2026-11-26, in the architecture review. None of this is built; P0 runs with the trust described under "Today". Layers 1 and 4 are cheap and can come any time; layers 2 and 3 are needed before the first real on-prem install (P2).

**Today.** The agent does whatever the control plane says. The lease points at a finished project (`main.nf`, `nextflow.config`, the node modules), and the agent runs it with Docker, which for a user in the `docker` group is effectively root. Dataset paths are any absolute path the UI registered. So whoever controls the control plane (an attacker, a bug, a leaked development token) can run any code, and read any file the agent's user can read, at every site with an agent. That is acceptable for a proof of concept on David's own machines. It isn't for an institution's HPC cluster, where the agent is the one piece of ours inside their network.

The goal is that a compromised control plane can choose only *which* trusted steps run on *which* allowed data, never *what code* runs or *which files* are read. Each layer removes some of the control plane's power:

1. **Agent-side policy.** The sysadmin writes a config file on the agent's machine at install, which the control plane can't change because it never touches the machine. It lists **data roots** (e.g. `/data/sequencing`), and later resource limits. Every input path in a lease is resolved fully (`..`, symbolic links) and the job is refused as a bad lease if any path is outside a data root. These are the same data roots the inventory flow uses (design/api.md), enforced on leases as well, since in P0c a dataset can name any path. This protects the machine's files; it says nothing about the code.

2. **Signed node releases.** A node version's module pins its container by digest, and Docker checks that digest when it pulls, so trusting a module's text means trusting its container too. When a node version is published (a CI release step), the statement "`fastqc/0.1.0` has module digest `sha256:…`" is signed (minisign or Sigstore) with a key **the control plane never holds**. The control plane stores the signature and passes it along in the lease. The agent is installed with the public keys it trusts (ours, and an institution's own bioinformatics core for its nodes, P3) and refuses a project whose modules lack a valid signature. Trust moves from "the server I'm talking to" to "the people who publish nodes", as with apt packages and signed container images.

3. **The agent renders the wiring.** Layer 2 doesn't cover the generated files: a tampered `nextflow.config` could add a Docker option that mounts the whole disk. So the lease carries a **plan as data** (which node versions the job uses and how their ports connect, a slice of the `PipelineGraph`) instead of a finished `main.nf` and `nextflow.config`, and the agent renders them itself from templates compiled into its binary. Data can't carry hidden code: a plan is either valid or rejected. Codegen (templates and view structs) moves into a small crate that both the compiler and the agent depend on. The agent still never depends on validation or planning.

   Considered and rejected: compiling on both sides and comparing digests. The modules are inputs to compilation, so if the agent got them from the control plane, both sides would compile the same malicious project and agree. If the agent has trusted modules of its own, its own output is already the trusted copy and comparing adds nothing. Comparing also needs the server's and every agent's compiler to produce byte-identical output, so every compiler change would need all agents upgraded at once. The plan format is versioned like every other protocol message (design/protocol.md) instead.

   With layers 2 and 3, every file the agent runs was either signed by a publisher it trusts or written by the agent itself.

4. **Sandboxing**, for the case where the other layers fail or a tool is itself buggy or hostile. Mostly configuration in the generated `nextflow.config`, which after layer 3 the agent controls: **rootless containers** (rootless Docker or Podman, so a container escape gets the agent's unprivileged user, not root); **no network for tasks** (`--network none`; the few tools that download databases declare it in their spec and are allowed one by one); **read-only inputs**; and resource limits. Needs checking that the nf-core containers work rootless.

**The other direction: agents are not trusted either.** An on-prem agent runs on a machine we don't control, so the control plane already scopes every agent request (design/api.md). Once the cache exists (§5.2), a compromised agent could report false output digests and other users' runs would reuse the "results". Defences: an agent's results only fill cache entries for its own compute environment, and outputs are checked against their digests when read back from shared storage.

---

## 9. Technology Stack

| Layer | Choice | Rationale |
|---|---|---|
| Frontend | Next.js, React Flow, shadcn/ui + Tailwind, TanStack Query | React Flow = canvas mechanics solved |
| Plots | Vega-Lite specs rendered client-side | Interactive + paper-grade export, mature spec format |
| Backend language | **Rust 1.98** (pinned in `rust-toolchain.toml`), one Cargo workspace: `compiler`, `agent`, `protocol`, `api` (all built) | Compiler must live in the control plane; one language means no seam through it. Node science is containerized, so platform language is independent of the bioinformatics ecosystem. |
| API | axum + sqlx (runtime-checked SQL for now, compile-time checking later, design/api.md; migrations embedded in the binary); utoipa → OpenAPI → generated TS client with the frontend | Mainstream Rust web stack; typed end to end |
| Compiler | Rust crate: serde (canvas JSON), petgraph (DAG, segmentation, descendants), minijinja (DSL2 codegen), clap (`compiler` CLI) | Exhaustive `match` over the semantic type system |
| Protocol | Rust crate shared by compiler, agent and API: serde, csv, sha2. Job interfaces (`job.json`), manifests, digests and the shared hasher, job results (`result.json`), port types, the agent messages (lease, heartbeat, result), blobs and trees, format versions | Formats that cross process boundaries are defined once, so both sides agree at compile time; versioned per design/protocol.md §4 |
| DB | Managed Postgres (Neon or RDS) | Single stateful system: app data + queue + provenance |
| Queue | Postgres SKIP LOCKED (design/control-plane.md §1), workers as tokio tasks | No broker to operate |
| Auth | Clerk (or Cognito); WorkOS for SSO when demanded | Buy, don't build |
| Agent | Rust binary: tokio (process supervision), nix (signals), sha2 (hashing), clap, reqwest with rustls (the HTTP client, so no OpenSSL); containers via Docker; JVM + Nextflow on batch hosts (design/agent.md §5). Depends on `protocol`, never on `compiler` | Drop-in install on HPC head nodes; shares protocol types with the API |
| Testing / CI | Built: cargo test (unit + CLI integration tests), expected-output files for codegen, `nextflow lint` on the node library and on a generated project, and `scripts/stub-run.sh` (compile → lint → `agent run --stub`) in GitHub Actions, with Rust and Nextflow versions pinned. The api tests run against real Postgres with `#[sqlx::test]` (a fresh database per test), on a Postgres service container in CI. Last P0c step: an E2E run with stub runs (design/api.md) | |
| Workflow engine | Nextflow DSL2 (generated) | Ecosystem, executor portability, nf-core modules |
| MVP compute | One EC2 instance: agent + Nextflow local executor + Docker | Exercises the full architecture with near-zero infra; AWS Batch is a config upgrade later |
| Object storage | S3, per-workspace prefixes, presigned URLs | |

Guiding principle: **buy everything that isn't the product.** The product is the canvas-compiler, node library, samplesheet UX, and results experience.

---

## 10. Roadmap

**P0 — walking skeleton, built inside-out.** Goal: a hardcoded 2-node canvas runs end-to-end through the real spine (API → queue → agent lease → Nextflow → hash registration → viewable result; outputs stay on the agent's disk in P0, and artifact upload comes later, design/protocol.md §5). Ordered so the Rust learning curve rises gradually (easiest crate first):

- **P0a — compiler core. Done.** Pure Rust, no async/DB: canvas JSON → validated `PipelineGraph` → `ExecutionPlan` (convex segments) → job interfaces → Nextflow projects, plus the `compiler` CLI and the node library. Expected-output tests; generated code linted and stub-run by Nextflow in CI.
- **P0b — agent, local mode. Done for batch jobs.** `agent check` / `stage` / `run`: preflight, staging, supervised Nextflow run with clean stopping, trace parsing, SHA-256 output hashes, output manifests and `result.json`. Verified with a real Docker run on the nextflow-io/rnaseq-nf test reads. A plain Linux process that runs a compiled segment with Nextflow's **local executor** + Docker, parses the trace file, hashes and stores outputs. No server. Kubernetes is deliberately not used here: where tasks run is a Nextflow executor setting (§5.4 level 1), so `k8s`, like Slurm and AWS Batch, is a later config option, not part of the agent's architecture.
- **P0c — control plane. Done** (all six PRs of the build order in design/api.md). The agent protocol (leases, messages, project files by digest, local outputs, versioning) is in design/protocol.md, the queue (job and run states, transitions, retries, placement, why Postgres) in design/control-plane.md §1, and the control-plane API in design/api.md. axum + sqlx + SKIP LOCKED queue; `agent serve` leases jobs over HTTPS. A GitHub Actions end-to-end test (`scripts/e2e.sh`) runs a Postgres service container, the API and `agent serve`, using stub runs (real Docker runs stay a local check).

**P1 — MVP: RNA-seq vertical slice on one agent you run.** Reviewed 2026-12-09: the target is an agent on the user's own machine or an EC2 box, with data on its disk, which is what P0 built. The earlier "managed tier only" wording assumed browser uploads to platform S3, which is not designed; browser upload comes with S3 storage, later.

- Tool-level palette of ~12 nodes (§3.1): FastQC, fastp, Salmon quant, MultiQC (batch); DESeq2, filter, PCA, volcano, heatmap, results table, GSEA (analysis)
- "Standard RNA-seq" template
- Samplesheet builder with the agent-side inventory flow (§3.5, design/api.md). Sample conditions and covariates belong to the dataset, and the compiler passes them to modules in `meta` (design/compiler.md §5)
- Parameters with forms in the inspector (design/compiler.md §4)
- Content-addressed cache with pre-launch re-run preview (§5.2)
- Reference registry, minimal: a curated download list (§5.3)
- Export-as-Nextflow (a zip of the compiled project) and logs (a failed run uploads its Nextflow log, like a report)
- Reports as decided in §3.7: uploaded report outputs, shown on the run graph, with provenance links
- Accounts: projects and members, fixed roles per §8, audit log. The development token stays a supported mode for local use; the auth vendor is chosen when this is designed
- Not in P1 (decided 2026-12-09): retention and cleanup (§12); the goal is a working prototype

*Milestones* (decided 2026-12-09). Each one runs end to end on a developer's machine, and plans are expected to be refined while building and testing:

1. **M1 Reports plumbing:** agents upload report outputs; FastQC and MultiQC shown on the run graph in the sandboxed iframe; failed runs upload their Nextflow log. Designed in design/reports.md, built in the order of its §6. Done 2026-12-14 (#53–#57).
2. **M2 Parameters:** typed parameters in specs, `ext.args` codegen, inspector forms; export-as-Nextflow. Done 2026-12-15 (#59–#63; design/compiler.md §4).
3. **M3 Quantification:** references (§5.3), fastp, Salmon index and quant, `single_end` in `meta`, containers pinned by digest; the first half of the "Standard RNA-seq" template. Designed in design/quantification.md, built in the order of its §8.
4. **M4 Samplesheet builder:** the inventory flow with agent data roots, sample metadata columns, the grid; replaces `register-dataset.sh`.
5. **M5 Differential expression:** DESeq2, shinyngs, GSEA, the DE table, the full template. The RNA-seq vertical slice is done here.
6. **The AI assistant** (`docs/AI_ASSISTANT.md`) comes next, ahead of M6 and M7: it needs a real library and a template, not accounts (one budget on the development token until then).
7. **M6 Cache:** stub runs marked first, then cache keys, pruning and the re-run preview (§5.2).
8. **M7 Accounts:** projects, members, roles, audit log; the auth vendor is chosen here.

**AI assistant (inside P1, after M5).** A chatbox on the builder where the assistant builds or changes the pipeline with the same canvas operations a person uses, streamed onto the canvas as it works, reviewed and undone as one step. Designed in `docs/AI_ASSISTANT.md`.

**P2 — hybrid & sovereignty.** Installable agent packaging, BYO-cloud provisioning, sovereign-tier data gateway, AWS Batch/Slurm executors (multi-machine level 1), whole-run placement across environments (level 2), SSO (WorkOS), metadata-sensitivity mode design. Segment placement across environments (level 3, "data flows downhill") at the end of P2 or in P3.

**P3 — ecosystem.** Node-authoring tooling + registry for institutional cores, second domain (variant calling — proves the type system generalizes), template sharing.

**Explicitly deferred:** conditionals/loops, hosted notebooks, public share links, custom roles, per-dataset ACLs, quotas/billing/cost controls, node-authoring UI.

---

## 11. Risks

| Risk | Mitigation |
|---|---|
| Learning Rust from zero while building solo | Inside-out P0 (compiler first: pure logic, no async/DB); clone freely, owned types, `anyhow`, avoid lifetimes/generics early; Rust Book ch. 1–10 before starting |
| Node library is a grind for a solo builder (containers, schemas, scientist-grade help text, validation on real data) | 12 excellent nodes > 40 mediocre; one domain first; lean on nf-core modules |
| Compiler correctness (canvas → DSL2 edge cases) | Static DAGs only; golden-file tests compiling canvases to expected DSL2; export feature doubles as inspection |
| Cache poisoning / staleness | Strict immutability (digests, content hashes); cache keyed on everything that affects output |
| Bioinformaticians reject a no-code tool | Export-as-Nextflow escape hatch; make them node authors, not gatekeepers |
| Sovereignty promises vs. metadata leakage | Metadata-only control plane rule enforced in schema; sample-metadata sensitivity mode on P2 roadmap |
| Interactive latency misses the <30 s bar | Analysis class bypasses Nextflow entirely; warm executor pool; small data artifacts |
| Large container images slow first runs (FastQC 1.1 GB, MultiQC 1.8 GB; most of a first run's minute was the pull) | Pin by digest so cached images stay valid; pre-pull library images on agents; consider slimmer images per node |

---

## 12. Open Questions (parked)

- Cost controls / quotas / billing model
- Hosted notebooks (post-P3 candidate)
- Metadata field-level encryption design for sovereign tier
- Multi-cloud (GCP) support order
- Node marketplace / cross-workspace template sharing
- The frontend API design after P0c: read endpoints for the UI, an OpenAPI description and a generated TypeScript client (design/api.md). The initial UX (`docs/UX.md`, 2026-11-28) lists the endpoints its screens need (UX §6) and the decisions behind it (UX §7; D1, node positions stored as a separate `layout`, decided 2026-11-28).
- The inventory flow and samplesheet builder back end (P1, designed in design/api.md).
- Upload of outputs to workspace storage (customer storage or S3), which lifts the rule that dependent jobs run where their inputs are.
- Building the trust layers (§8.4): agent-side data roots, signed node releases, agent-rendered wiring, sandboxing. Needed before the first real on-prem install.
- Serving reports from a separate origin (e.g. `reports.<domain>`, or a second port in development), so tool HTML gets real storage of its own instead of the in-memory shim the API injects today (design/reports.md §4). Decided 2026-12-14: keep the shim for M1 and do this with hosting.
- Hosting the control plane. A suggestion from the review: one container image of `api` with `nodes/` copied in, on a small VM or a platform such as Fly.io, managed Postgres (§9), and a reverse proxy such as Caddy in front for TLS (the API listens on plain HTTP on 127.0.0.1, which is right behind a proxy). Migrations at startup are fine at this size.
- Packaging and installing the agent (design/agent.md §5, *Installing an agent*): config file, systemd unit, release builds, registration tokens, the container engine as a setting.
- (Decided 2026-11-13: protocol versioning, now in design/protocol.md §6.)

**Known gaps** (from the 2026-11-11 review of P0a/P0b and from building P0c):

- Analysis jobs: planned and segmented, but neither compiled nor executed yet.
- Directory outputs (e.g. `multiqc_data/`) aren't collected; no current port is a directory. Designed for M3 (design/quantification.md §3).
- Per-sample `meta` carries only `id`; nf-core modules such as fastp and Salmon also need `single_end`, which the compiler knows from `Fastq { paired }`. Needed before those P1 nodes; designed for M3 (design/quantification.md §5).
- The library loader doesn't check that process and port names are valid identifiers, or that a node's input and output port names differ (a shared name would give two pieces of data one name). Needed before third-party nodes (P3).
- Staging treats every manifest path as a local path, so `s3://` URIs would be mangled. Needed with S3 storage.
- When a run is stopped, the agent reports it about a second before Docker has removed the task container (design/agent.md).
- A job pinned to an agent that is gone for good stays `queued` forever; it should fail after a while (design/control-plane.md §1, Placement).
- Datasets carry no semantic type, so launch can't check that a dataset fits the input it feeds beyond the file count of FASTQ inputs. FileRecords with types come with the inventory flow (P1).
- At launch a dataset's samples are ordered by name, not in the order they were registered.
- If the agent is killed with SIGKILL or crashes mid-job, Nextflow (in its own process group) keeps running as an orphan while the job is reaped and retried, so it can run twice on the same machine. Running the agent under systemd fixes it (design/agent.md §5, *Installing an agent*).
- `agent serve`: a job that never ran (a bad lease, missing input files) is reported `failed` with no tasks, so its failure reason reads "Nextflow exited abnormally and no task failed"; the real reason is in the result's warnings. A typed status for it needs a `format_version` bump. Heartbeats don't report progress yet; polling has no jitter, so many agents restarted together poll in step; a shutdown while a lease request is in flight abandons it, and that lease expires and is retried (costing an attempt).
- From the 2026-11-26 architecture review:
  - `--stub` isn't recorded: a stub agent's placeholder outputs are reported as `succeeded` with digests, indistinguishable from real results, and the cache (§5.2) would reuse them. Fix: an additive `stub` field in `JobResult`, and a per-environment setting that allows stub runs.
  - Preflight checks the agent's built-in Nextflow version (26.10.5), while `agent serve` runs the version the lease names. An environment pinned to another version would fail preflight on a host that is fine.
  - Posting a result gives up after about 5 minutes; if the control plane is down longer, the job is reaped and rerun although its `result.json` is on disk. Fix: re-send unreported results at startup.
  - An agent runs one job at a time. Fine with the local executor; with Slurm one agent could supervise many runs, so `serve` will want a concurrency limit.
  - A `JobResult` lists every task in one body. The result route now accepts 64 MiB (it had axum's 2 MB default, so a run of roughly 10,000 tasks got `413`, was retried, reaped, and failed after 3 attempts). For much larger runs, tasks should be reported incrementally; the agent's 15 s request timeout also bounds how large a result a slow link can upload.
  - Logging is `println!`: no `tracing`, request ids or metrics (leases, results by status, reaper takes, lease-lost 409s).
  - No request timeouts on handlers; a slow query holds one of the pool's 10 connections (`tower_http::timeout`).
  - Nothing is ever deleted: `jobs` (with full task lists in `result`) and `blobs` only grow, and agents never clean up `jobs/<id>/<attempt>/` directories. Needs a retention decision (archive finished jobs, delete attempts that lost); foreign keys have no `ON DELETE` until then. Deferred past P1 (2026-12-09): the goal is a working prototype.
  - Container images are pulled when a run first needs them; a "warm the library's images" step on agents would make first runs predictable.
- The control plane polls: no `LISTEN/NOTIFY` long polling yet (design/protocol.md). Agents' `last_seen_at` is recorded on each lease poll but nothing reads it yet (a "which agents are alive" view belongs to the UI).
