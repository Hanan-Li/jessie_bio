# Compiler design

The type system, the compiler (canvas → validated graph → segments → Nextflow projects) and node specifications. Code: `crates/compiler`, `nodes/`.

Part of the design; the overview, and the rules every part follows, are in [`docs/DESIGN.md`](../DESIGN.md). Moved here from DESIGN.md on 2026-12-09 without changes to the text, apart from section references.

## 1. Type system

Every node port carries a **semantic type**, not "file":

- Format + qualifiers: `FASTQ(paired)`, `BAM(sorted, indexed)`, `VCF`, `QcReport` (raw per-tool QC output that MultiQC aggregates), `HtmlReport` (a tool's standalone HTML report), `CountMatrix`, `SampleSheet`, `Genome` (a genome FASTA), `Transcriptome` (a transcript FASTA), `Annotation` (GTF), `SalmonIndex` and `SalmonQuant` (directories), `ReportArtifact`.
- **Cardinality:** `per-sample` vs `per-dataset`. This encodes Nextflow's scatter/gather without exposing channel operators: a per-sample → per-dataset edge is a gather (compiler emits `.collect()`), e.g. MultiQC collecting all samples' QC.

Consequences:

- The canvas **refuses incompatible connections** — scientists cannot build an invalid pipeline. Errors happen at design time, not four hours into a run.
- Nodes may declare **implicit adapters** (unsorted BAM → node needing sorted BAM: the compiler inserts a sort, or the UI offers it).
- The visual graph is a dataflow graph over typed collections — which is exactly Nextflow's channel model, making compilation natural.


## 2. The compiler

The canvas is never executed directly. It **compiles to real Nextflow DSL2**: generated workflow code importing curated modules, wired per the canvas, with pinned node versions and container digests.

- **Export-as-Nextflow** is a first-class feature: inspectable, runnable-elsewhere code. This is the trust-building escape hatch for institutional bioinformaticians.
- Compilation validates the full graph before any compute is touched: every spec and port exists, connected types are compatible, each input is fed at most once (unless its port accepts many, quantification.md §4), node ids are valid identifiers, and there are no cycles. All errors are reported at once. Unconnected inputs are allowed: they become run inputs. Parameters are rejected until specs can declare them (§3).
- Generated code targets Nextflow's **strict syntax**, pinned to Nextflow 26.10.5, so output is linted by Nextflow itself in CI.

**Segmentation.** A canvas is not compiled into one Nextflow run, nor one run per node. The compiler partitions it into **segments** — connected groups of batch nodes — and each segment becomes one Nextflow run. Boundaries fall only where they are needed anyway: at analysis nodes (which bypass Nextflow) and at cache hits.

- Segments must be **convex**: no path may leave a segment and re-enter it. Without this, `A → B` plus `A → X(analysis) → B` would put A and B in one segment that must run both before and after X.
- Rule: each node's *analysis depth* is the largest number of analysis nodes on any path into it. Batch nodes joined by an edge share a segment only when their depths are equal. This is provably convex but conservative: it can split a segment that could safely stay whole (an independent analysis node feeding the middle of a batch chain), costing an extra barrier, never correctness.
- Within a segment, Nextflow does what it is best at: scatter/gather and per-sample pipelining (sample 1 aligns while sample 24 is still trimming).
- Across segments, the control-plane scheduler orchestrates. Every boundary is a barrier and a materialization point, so boundaries are kept to a minimum.
- **Cache pruning before codegen:** cached nodes are removed from the graph and their stored outputs are injected as ordinary segment inputs. The cache works per node while execution stays per segment.
- Every node's outputs are published and hashed, not just segment-final outputs, so the per-node cache has something to store.
- Segments are also the unit of placement for multi-environment runs (DESIGN.md §5.4).

**Code generation.** The compiler generates only the *wiring*; process code is curated.

- Each node's Nextflow `process` is a hand-curated module in the node library (§3), written once and reviewed by people. The compiler emits the `include` lines, channel construction, process calls and output publishing.
- Each segment has an **interface**: its inputs are run inputs (unconnected input ports, e.g. reads from the samplesheet) or outputs of earlier jobs; its outputs are every node's outputs (all are published and hashed, per above).
- **Every boundary crossing is a manifest file**, a CSV the generated code reads with `splitCsv`. Per-sample: columns `sample,path`, one row per file (a paired sample has two rows, R1 then R2), so the sample's `meta` survives the boundary and provenance stays intact. Per-dataset: a single `path` column. Samplesheets, job inputs and agent-produced output manifests share this one format.
- **Every piece of data in a run has one name**, `<node>__<port>` (e.g. `fastqc_1__zip`): the job output that produces it, the job input that receives it, and the Nextflow `params.<name>` pointing at its manifest. A job input's cardinality is the *producer's*; any gather happens inside the consuming job, after the manifest is read.
- The job interface and manifest types live in the shared `protocol` crate, with `SemanticType`/`Cardinality`, because the compiler, agent and API all read or write them.
- The compiler is pure: it returns a `NextflowProject` (a map of path → file text: `main.nf`, the vendored modules, `nextflow.config`, and `job.json` describing the job's interface). Callers write it out: a CLI in P0a, the control plane (stored with the run, fetched by the agent at lease time) from P0c.
- `main.nf` is rendered with minijinja templates. All decisions (aliases, wiring, `.collect()` placement, call order) are made in Rust and passed to the template as plain view structs, so Rust's exhaustive `match` covers them and templates only format.
- Outputs are published with Nextflow workflow outputs in copy mode, one directory per data name: per-sample data under `<name>/<sample>/`, per-dataset data under `<name>/`. The agent builds output manifests from that layout. `nextflow.config` also enables the trace file the agent parses.
- Tests compare generated projects byte-for-byte against expected files in the repo (regenerated with `UPDATE_EXPECTED=1`). Generated projects are also checked with `nextflow lint` and a **stub run** (`-stub-run`, Docker off): the modules' `stub:` blocks create placeholder outputs, which exercises manifests, wiring, gathers and publishing without containers or real data.
- Analysis-job code generation is deferred until the first analysis node exists.


## 3. Node specification

A node is a curated artifact comprising:

- Container image (pinned by digest)
- Wrapped nf-core module/subworkflow or custom script
- Typed port declarations (inputs/outputs with semantic types + cardinality)
- Parameter schema → auto-rendered form (defaults, ranges, scientist-grade help text): §4. Built in `crates/compiler/src/params.rs`; the inspector form comes later in M2
- Resource hints (CPU/memory/disk classes)
- **Execution class:** `batch` or `analysis` (see DESIGN.md §5)

**Node library.** The core library lives in the platform repo under `nodes/<id>/<version>/`:

```
nodes/fastqc/0.1.0/
  spec.json     NodeSpec: ports, execution class (parameters later)
  main.nf       Nextflow process (batch nodes)
  UPSTREAM.md   provenance of vendored code: repo, commit, path, license, local changes
```

- A version directory is immutable: any change (module code, container) is a new version.
- Where nf-core has a well-tested module, it is **vendored**: copied from `github.com/nf-core/modules` at a pinned commit (MIT-licensed; notice kept in `UPSTREAM.md`). Local changes are expected and recorded: containers pinned by digest instead of tag, strict-syntax fixes, unused inputs removed.
- Convention linking spec and module: input ports in declared order are the process's inputs; output port names are its `emit:` names. Every port's process input and output is a `tuple val(meta), path(...)` (the nf-core convention), per-dataset ones included.
- Node ids on a canvas must be valid Nextflow identifiers, since codegen uses them in process aliases, and may not contain `__`, which separates node from port in data names.

Specs are JSON, not YAML: `serde_yaml`, the usual Rust YAML crate, is no longer maintained, the database will store specs as JSON, and the same serde types read both. The library loader checks every node on load: the spec parses, its id and version match its directory, and a batch node's module file exists inside the node directory and declares the named process. Today's library: FastQC, MultiQC, fastp, Salmon index and Salmon quant, vendored from nf-core/modules at `9791512`, and the Reference step (quantification.md §2).

**Authorship:** v1 ships a platform-curated core library defined as spec files + containers in the platform repo. The spec format is designed from day one for third-party authorship; a node-authoring UI/registry for institutional cores is a later phase. Curation quality *is* the product — ~12 excellent nodes beat 40 mediocre ones.

## 4. Parameters

*Decided 2026-12-09 (P1 review).* An outline, refined while building M2. Each node spec declares typed parameters: a number, a choice, yes/no or text, each with a default, bounds or choices, and help text for the inspector's form. The canvas stores a value per node; the server validates values against the spec, like ports. For batch nodes the compiler passes values the way nf-core modules expect, through `ext.args` (and similar `ext` settings) in a generated config, never by editing module code. Resolved values (defaults filled in) are part of the cache key (DESIGN.md §5.2). Settings that change the science, such as a significance threshold or a contrast, are parameters, never browser-side filters (DESIGN.md §3.7).

*Details, designed 2026-12-14 for M2.*

**In the spec.** `params` is a list, in the order the inspector shows them and the arguments are written:

```json
"params": [
  { "name": "title", "label": "Report title", "help": "Shown at the top of the report.",
    "type": "text", "default": "", "max_length": 80, "arg": "--title" },
  { "name": "fullnames", "label": "Keep full sample names", "help": "…",
    "type": "boolean", "default": false, "arg": "--fullnames" }
]
```

- Types: `integer` and `number` (optional `min`, `max`), `boolean`, `choice` (`choices`, a non-empty list), `text` (`max_length`, required). `default` is required and must satisfy the parameter's own rules; `label` and `help` are what a scientist reads.
- `arg` is the tool's flag (`--title`, `-i`). Flags must be checked against the pinned tool version: FastQC 0.13, for example, no longer has `--kmers`. Every parameter goes into `ext.args`, which is what nf-core modules read; a parameter for another `ext` setting (`ext.args2`, which some modules use for a second tool) can come later as an optional field.
- The library loader checks all of it when the API starts, like the rest of the spec: names are identifiers and unique, defaults are valid, `min ≤ max`, choices and flags use safe characters.

**On the canvas** a node's `params` holds only the values someone set: a value equal to the default is still stored if set, and a missing one means the default. Spec versions never change, so a default can't move under a saved pipeline. Validation checks each value against the spec and reports every problem typed, like the other errors: `unknown_param` (no such parameter) and `invalid_param` (wrong type, out of bounds, not one of the choices, too long or a forbidden character), each naming the node and parameter so the inspector can mark the field.

**Into the project.** For each step, the compiler resolves values (defaults filled in) and writes them into the generated `nextflow.config`, keyed by the step's process alias:

```groovy
process {
    withName: 'MULTIQC_multiqc_1' { ext.args = '--title \'Gut samples\' --fullnames' }
}
```

- Numbers as `--min_length 50`; `true` as the bare flag, `false` left out; a choice as `--mode value`; text single-quoted (`--title 'Gut samples'`), and empty text left out. Every resolved value is written, defaults included, so the project (and its export) says exactly what ran without knowing the spec. Checked with Nextflow 26.10.5: `withName` on an aliased process sets that alias's `ext.args` and no other's.
- **Text is the risky type.** `ext.args` is pasted into the module's shell script, so a value like `x; rm -rf ~` would run. Numbers, booleans and choices can't carry that. Text is limited, by the compiler whatever the spec says, to letters, digits, spaces and `_ . , : + -`, and quoted. No quotes, `$`, backticks, backslashes or newlines can reach the shell or the Groovy string around it.
- Values change the project's files, so the project's digest (and later the cache key, DESIGN.md §5.2) changes with them.

**Versions.** Adding parameters changes a spec, so it is a new version: FastQC and MultiQC gain parameters as 0.2.0 (FastQC: `--nogroup`; MultiQC: `--title`, `--comment`, `--fullnames`), and pipelines saved with 0.1.0 keep running it.

**Export as Nextflow** (M2, DESIGN.md §10): `GET /api/pipeline-versions/{id}/export` returns a zip of the compiled projects (one directory per job, each with `main.nf`, `nextflow.config` with the parameters, the vendored modules and `job.json`) and a README saying how to run each with plain Nextflow. It compiles on request, the same way launch does, so it needs no run.

## 5. Sample metadata

*Decided 2026-12-09 (P1 review).* Each sample in a dataset carries metadata columns (condition, replicate, batch, …), entered in the samplesheet builder (DESIGN.md §3.5). The compiler puts them into each sample's `meta` map, together with `single_end`, which it knows from `Fastq { paired }` and which fastp and Salmon need (DESIGN.md §12; how, in quantification.md §5). Nodes that compare groups, such as DESeq2, take the comparison as a parameter chosen from the dataset's columns ("compare *condition*: treated vs control").

The columns are captured and stored with the dataset in M4 (samplesheets.md §6). Whether they reach steps in `meta` or as a sample-sheet file for the steps that compare groups is decided with DESeq2 in M5 (samplesheets.md §8).
