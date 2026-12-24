# Quantification design

How a pipeline gets from reads to per-sample transcript abundances: reference genomes, trimming with fastp, Salmon's index and quantification, and what the compiler, protocol and agent need for them (directory outputs, steps fed by several others, `single_end`). Code: `nodes/`, `crates/compiler`, `crates/protocol`, `crates/agent`, `crates/api`, `web/`.

Part of the design; the overview, and the rules every part follows, are in [`docs/DESIGN.md`](../DESIGN.md). The reference registry follows DESIGN.md §5.3 as decided in the P1 review; this doc is how it is built. Designed 2026-12-19 for P1 milestone M3 (DESIGN.md §10).

## 1. The pipeline M3 makes possible

The first half of the "Standard RNA-seq" template:

```
reads ──► fastp ──► Salmon quant ──► (M5: tximport, DESeq2, …)
            │            ▲    │
            │   Reference ──► Salmon index
            │                 │
            └──► MultiQC ◄────┘   (fastp's JSON and Salmon's QC files)
```

Four new steps, each one vendored nf-core module (DESIGN.md §3.1), plus a new version of MultiQC:

| Step | Inputs | Outputs | Parameters |
|---|---|---|---|
| `reference_genome` 0.1.0 | (none) | `transcriptome`, `annotation` | `genome` (a choice, §2) |
| `fastp` 0.1.0 | `reads` (FASTQ, paired) | `reads` (FASTQ, paired), `json` (QC report), `html` (HTML report) | minimum length, minimum base quality, poly-G trimming |
| `salmon_index` 0.1.0 | `transcriptome` | `index` (a directory) | k-mer length |
| `salmon_quant` 0.1.0 | `reads`, `index` | `quant` (a directory per sample), `qc` (QC report) | library type (default `A`, automatic) |
| `multiqc` 0.3.0 | `multiqc_files`, now fed by any number of steps (§4) | `report` | as 0.2.0 |

New semantic types (compiler.md §1): `transcriptome` (transcript FASTA), `annotation` (GTF), `salmon_index` and `salmon_quant`. The existing `genome` type is the genome FASTA, unused until a step needs it (STAR, Salmon decoys). FASTQ stays as it is.

Local changes to the vendored modules, each recorded in the node's `UPSTREAM.md`:

- **One port per process input.** nf-core's Salmon modules take several files in one tuple (`tuple val(meta2), path(index), path(gtf), path(transcript_fasta)`); our convention is one `tuple val(meta), path(...)` per port (compiler.md §3), so the tuples are split and unused parts removed.
- **No decoys.** `salmon_index` indexes the transcriptome only. A decoy-aware index (the whole genome as decoys, as nf-core/rnaseq does) is more accurate but needs about 18 GB of memory for human, too much for a developer's machine; it can come later as a parameter or a new version.
- **No `--geneMap`.** `salmon_quant` reports transcripts only. Gene-level counts come in M5 from tximport with the GTF, the way nf-core/rnaseq builds its gene matrices, so `salmon_quant` needs no annotation input.
- **fastp's extra inputs fixed.** The module's adapter FASTA and three `val` switches (discard trimmed reads, save failed reads, merge pairs) are not ports; adapters are detected automatically and the switches are off.
- **fastp takes plain and gzipped reads** (from 0.3.0). The module links each input to a fixed name, and upstream's always ends in `.gz`, which makes fastp fail on uncompressed reads; ours keeps the ending true to the file. Stub runs can't catch this kind of fault, only a real run does.
- **A QC output for MultiQC.** MultiQC finds Salmon's QC by file name (`meta_info.json`, `lib_format_counts.json`), inside the quantification directory. `salmon_quant` copies those files into a small `qc` output, typed as a QC report, so MultiQC reads them without the quantification itself being a QC report. Checked against real MultiQC when the node is built.
- Containers pinned by digest, as for FastQC and MultiQC (§6).

## 2. References

A **Reference** step on the canvas, with a **Genome** dropdown in its settings ("Human GRCh38, Ensembl 113"). It has no inputs; its outputs are the reference files, which feed Salmon index (and, in M5, tximport) like any other output. The scientist picks a genome, never a file (DESIGN.md §5.3).

*Why a step of its own, rather than a Genome dropdown on Salmon itself:* the index is built once per genome by an ordinary step, which the cache (M6) will keep, and the index and the annotation that M5 needs must come from the same genome. With one Reference step feeding both, that holds by construction and is visible on the canvas. The template wires it, so a scientist starting from the template never draws it.

**The registry is the step's spec.** P1's registry is "a short curated list of download URLs with digests" (DESIGN.md §5.3). It lives in `nodes/reference_genome/<version>/spec.json`:

```json
"execution": {
  "class": "reference",
  "genomes": {
    "ensembl_grch38_113": {
      "label": "Human GRCh38 (Ensembl 113)",
      "files": {
        "transcriptome": { "url": "https://ftp.ensembl.org/pub/release-113/fasta/homo_sapiens/cdna/Homo_sapiens.GRCh38.cdna.all.fa.gz",
                           "digest": "sha256:…", "size": 0 },
        "annotation":    { "url": "https://ftp.ensembl.org/pub/release-113/gtf/homo_sapiens/Homo_sapiens.GRCh38.113.gtf.gz",
                           "digest": "sha256:…", "size": 0 }
      }
    }
  }
},
"params": [{ "name": "genome", "type": "choice", "choices": ["ensembl_grch38_113", "…"], … }]
```

- Version directories never change (compiler.md §3), so an entry's URLs and digests can't move under a saved pipeline, and the API already refuses a published spec whose digest changed. A new Ensembl release is a new version of the step.
- Entries in 0.1.0: Human GRCh38 and Mouse GRCm39 from one Ensembl release (cDNA FASTA and GTF), and a **test** entry: the small yeast transcriptome and GTF from nf-core/test-datasets, pinned by commit, which matches reads there and lets development, `stub-run.sh` and the end-to-end test run without gigabytes of downloads.
- The library loader checks it: every `genome` choice has an entry, every entry has a file for every output port, URLs are `https://`, digests parse. Choice parameters gain optional `labels` (value → text), so the dropdown shows "Human GRCh38 (Ensembl 113)" rather than the value; any choice can use them.

**In the compiler,** a reference step is not a process. Its outputs become job inputs like a dataset's: per-dataset, named `<node>__<port>` (`reference_1__transcriptome`), with source `run` (`InputSource::Run { node: "reference_1", port: "transcriptome" }`). `job.json` and the lease keep their shape, so no `format_version` bump. The generated code reads them like any per-dataset input, from a manifest.

**At launch,** the API resolves these inputs itself instead of asking for a dataset: the step's `genome` value picks the entry, and each file becomes an `InputFile` whose `uri` is the entry's `https://` URL, with its digest and size. The launch dialog doesn't list them. They don't pin a job to an agent (any agent can download), so a job's placement still follows its datasets.

**On the agent,** staging handles an `https://` input by downloading it into a reference store, `~/.cache/jessie-agent/references/sha256/<2 hex>/<rest>/<file name>`, the same "fetch by digest, verify, cache" pattern as project blobs (protocol.md §4): stream to a temporary file in the store's `tmp/` while hashing, refuse a size or digest mismatch, rename into place. Later jobs find it there and download nothing; the file name is kept because tools look at extensions (`.fa.gz`). Heartbeats continue during a download, which for human takes minutes. Only `https://` URIs are fetched, and only into the store. An older agent would treat the URL as a path and fail the job at staging with a clear error; with one agent per developer, upgrading together is enough, so this doesn't take a `format_version` bump.

Digests are SHA-256 whatever the environment's hash algorithm: a `Digest` names its own algorithm.

## 3. Directory outputs

Salmon's index is a directory (about 20 files), and so is each sample's quantification (`quant.sf`, `aux_info/`, `libParams/`, …). Today the agent refuses a directory where it expects files (agent.md §2).

- **What a directory's digest is.** Its tree: the same `Tree` as a project (protocol.md §4), relative path → `{digest, size}` for every file inside, and the directory's digest is the tree blob's digest. Two directories with the same files have the same digest, whatever their timestamps; the size reported is the sum of the files. One rule, so every place that hashes a directory computes the same thing.
- **Collecting.** In `results/<name>/` (or `results/<name>/<sample>/`), each entry is either a file, hashed as now, or a directory, hashed as a tree. A manifest row's `path` is the directory itself. Symbolic links inside are refused (publishing copies, so there should be none).
- **Staging** checks that each input path exists, as now (it doesn't re-hash local inputs; downloaded references are the exception, §2), and a directory passes. Nextflow stages a directory like a file, as a link. The tree rule is what a later re-hash check, and the cache (M6), will use.
- **No protocol change.** `OutputFile` and `InputFile` already carry a path, a digest and a size; "the digest of a directory is its tree's digest" is a rule added to protocol.md §5. Hashing a human index (about 1–3 GB) takes seconds.
- Reports stay files: a directory output is never uploaded, even if typed as a report.

## 4. Steps fed by several others

MultiQC aggregates QC from every tool before it: FastQC, fastp and Salmon. Today an input is fed at most once (compiler.md §2), so MultiQC could show only one of them.

- A port in a spec may say `"many": true`: it accepts any number of edges (at least one, or none and it becomes a run input as now), each of whose types can connect. Every other port stays at most one edge.
- **Codegen** mixes the channels in a fixed order (by producer node id, then port), then gathers as today: `A.out.json.mix(B.out.qc).map { _meta, files -> files }.collect().map { … }`. Each feeding output keeps its own data name, so job interfaces and manifests don't change. Per-sample and per-dataset feeds can be mixed; each is reduced to its files first.
- `multiqc` 0.3.0 has `"many": true` on `multiqc_files`; the module is unchanged. On the canvas, the port accepts a new edge while it already has one.

## 5. `single_end`

nf-core's fastp and Salmon modules read `meta.single_end` to decide between one file and a pair. The compiler builds each sample's `meta` when it reads a per-sample manifest, and it knows the type there, so `meta` becomes `[id: sample, single_end: false]` for paired FASTQ and `single_end: true` for single-end (compiler.md §5). Inside a job, `meta` travels with the data from step to step, so fastp's trimmed reads reach Salmon with it. Across a job boundary, `meta` is rebuilt from the manifest, and the compiler adds `single_end` again for FASTQ inputs; other data (QC reports, quantifications) gets only `id`, which is all their consumers read.

Single-end data on the canvas needs single-end ports, and every M3 step takes paired reads, like FastQC. Steps that take either (a FASTQ port with no `paired` qualifier, whose outputs follow the input) come with the samplesheet builder (M4), when single-end datasets can be registered from the UI.

## 6. Containers pinned by digest

Every module's `container` is already pinned by digest (`image@sha256:…`). M3 makes it a rule: the library loader refuses a batch node whose module's `container` line has no `@sha256:` digest. The cache (M6) and provenance depend on it (DESIGN.md §5.2).

## 7. The template

A **template** is a pipeline to start from (DESIGN.md §3.1): a canvas and its layout, checked into `templates/<id>.json` with a name and a description. `GET /api/templates` lists them, and "New pipeline" offers *Blank* or a template, creating an ordinary pipeline from its canvas. M3 ships "Standard RNA-seq (quantification)": Reference (test genome), fastp, FastQC on the trimmed reads, Salmon index and quant, MultiQC. M5 completes it with differential expression.

## 8. Build order (M3)

One pull request each, opened one at a time against `main`. Built as planned, except that references and the web part were each split in two, which made eight PRs:

1. This design doc (#65).
2. Compiler: `many` ports with `mix` codegen, `single_end` in `meta`, the new semantic types, the container-digest check (#66).
3. Agent: directory outputs, hashed as trees (#67).
4. References in the compiler and API: the `reference` execution class and its spec checks, reference steps compiled to run inputs, launch resolving them to download URLs, optional `arg` and choice `labels` (#68).
5. Agent: the reference store, which downloads and checks each file (#69).
6. Nodes: `fastp`, `salmon_index`, `salmon_quant`, `reference_genome` 0.1.0 and `multiqc` 0.3.0. Checked with `nextflow lint`, a stub run and a real Docker run on the test genome and reads. The e2e test runs the quantification canvas (#70).
7. Web builder: several edges into a `many` port, choice labels, the Reference step in the palette and inspector, and reference steps on the run page.
8. Templates: `templates/*.json`, `GET /api/templates`, and "Start from a template" on the Pipelines page.
