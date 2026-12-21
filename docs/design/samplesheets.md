# Samplesheet builder design

How a scientist turns FASTQ files on a lab machine into a dataset from the browser: the folders an agent may read (data roots), the inventory requests that browse and hash them, the files the control plane records, how reads are paired into samples, and the metadata columns each sample carries. Code: `crates/protocol`, `crates/agent`, `crates/api`, `web/app/(app)/datasets/`.

Part of the design; the overview, and the rules every part follows, are in [`docs/DESIGN.md`](../DESIGN.md). The product intent is DESIGN.md §3.5, the inventory flow was sketched in api.md (*Datasets and input digests*), and data roots are layer 1 of the trust model (DESIGN.md §8.4); this doc is how they are built. Designed 2026-12-21 for P1 milestone M4 (DESIGN.md §10).

## 1. What M4 makes possible

Today a dataset comes from `scripts/register-dataset.sh`, run on the agent's machine. After M4, **Datasets → New dataset** does it from the browser:

```
1. Where?        compute environment → agent → data root → browse folders → "Scan this folder"
2. Scanning      the agent lists and hashes the FASTQ files ("hashing 14 of 48 files")
3. Samples       a grid: one row per sample, R1/R2 paired, names suggested, all editable;
                 metadata columns (condition, replicate, batch, …); problems listed live
4. Create        name the dataset; it opens on its page, ready for "Run with this dataset"
```

The browser never reads the files and the control plane never sees their bytes: the agent on the machine that holds them does the reading (DESIGN.md §4). The grid is a full page (`/datasets/new`), not a dialog, because a real experiment has dozens of samples.

## 2. Data roots

The folders an agent may read, set by whoever runs the agent, never by the control plane. Without them, anyone who can reach the UI could browse the agent's whole disk.

- **`agent serve --data-root <dir>`**, repeatable, required: the agent refuses to start without one. Each is resolved at startup (`canonicalize`: absolute, no `..`, symbolic links followed) and must be a readable directory. A flag rather than the config file of agent.md §5, because every other setting is a flag today; the config file comes with packaging (P2) and will hold the same list.
- **Checked on every use.** A path is accepted only if, *after* resolving it fully, it lies inside a data root. Checking the text of a path is not enough: `/data/seq/link` can be a symbolic link to `/etc`. Browsing, scanning and job inputs all go through one function, `DataRoots::resolve(path) -> Result<PathBuf>`.
- **Enforced on job leases too** (DESIGN.md §8.4, layer 1). Every input file of a lease must be inside a data root, the agent's work directory (outputs of earlier jobs) or its reference store; otherwise the job fails as a bad lease, which is not retried. This also covers datasets registered with the script, which can name any path.
- **Reported to the control plane** with each inventory poll (§3), so the UI can offer them. The control plane stores them on the agent (`agents.data_roots`) for display only; the agent's own list is the one enforced.

`scripts/dev.sh` and `scripts/e2e.sh` pass the repository's test data folder.

## 3. Inventory requests

An **inventory request** asks one agent to look at one folder. Two kinds:

- **Browse:** one folder, one level: its subfolders and the FASTQ files in it, with sizes. No hashing, so it answers in about a second; the folder picker sends one per click.
- **Scan:** a folder and its subfolders (up to 3 levels down, at most 2,000 FASTQ files), every FASTQ file hashed. This is what a dataset is made from.

A FASTQ file is one named `*.fastq`, `*.fq`, `*.fastq.gz` or `*.fq.gz`; other files are ignored and hidden files and folders are skipped. A symbolic link is followed only if its target is inside a data root.

**Their own lease, not a job's.** api.md first sketched inventory requests as a second kind of work in the job lease. They get their own endpoints instead, for one reason: an agent runs one job at a time, and a job can take hours, so a browse request queued behind it would leave a scientist staring at a spinner. The agent polls for inventory work in a separate task, alongside whatever job it is running:

```
POST /api/agent/inventory/lease            InventoryLeaseRequest → InventoryLease, or 204
POST /api/agent/inventory/{id}/heartbeat   InventoryHeartbeat    → 204, or 409
POST /api/agent/inventory/{id}/result      InventoryResult       → 200, 409, or 422 (an answer that doesn't fit the request)
```

The semantics are the job lease's (protocol.md §1), reused rather than reinvented: a lease with an expiry renewed by heartbeats, fenced by `attempt`, all state changes as compare-and-set updates, and expired leases returned to the queue by the existing reaper. Differences:

- **Latency matters**, so the agent polls every 2 seconds, not with the job loop's back-off to 30 s. One indexed query per agent every 2 seconds is nothing for Postgres. Long polling (the API holding the request until work arrives) can replace it later without changing the messages.
- **Fewer retries** (2 attempts), and **a deadline to start**: a browse request not picked up within 30 seconds, or a scan within 2 minutes, fails with "the agent didn't pick this up; is it running?", so an offline agent shows up as an error, not an endless wait. The UI also shows when the agent was last seen.
- **The request is the agent's own business:** the control plane sends a data root and a path *relative to it*; the agent resolves and checks it (§2). A path that escapes is refused with an error the UI shows, the same as a folder that doesn't exist.
- New endpoints and new message types are additive: an older agent never calls them, and keeps running jobs (protocol.md §6). The UI says "this agent is too old to browse folders" when an agent has never polled for inventory work.

Messages (`protocol::inventory`), each with `format_version`:

```
InventoryLeaseRequest { agent_version, data_roots: ["/data/sequencing"] }
InventoryLease        { inventory_id, attempt, kind: browse|scan, root, path,
                        hash_algorithm, heartbeat_every_secs }
InventoryHeartbeat    { attempt, progress: "hashing 14 of 48 files" }
InventoryResult       { attempt, outcome: listed   { folders: [name], files: [{ name, size }],
                                                     truncated: bool }
                                        | scanned  { files: [{ path, size, digest, modified_secs }],
                                                     truncated: bool }
                                        | failed   { reason } }
```

`outcome` is an enum the control plane must act on, so a new variant is a `format_version` bump (protocol.md §6).

**Hashing in the agent.** A scan hashes up to 4 files at a time (on tokio's blocking pool, `hashing.rs`), roughly 30–60 s per 30 GB file per core. Re-scanning the same folder should be instant, so the agent keeps a **digest cache**: a JSON file in its cache directory mapping (path, size, modification time, inode) to a digest, like git's index. A file whose four values all match isn't read again. The digest is still re-checked when a job uses the file (§6).

## 4. Files the control plane records

A scan's files become **FileRecords** (control-plane.md §2), a new table:

```
files (id, agent_id, path, size, digest, modified_at, first_seen_at,
       UNIQUE (agent_id, path, digest))
```

Re-scanning finds the same rows. A file that changed on disk gets a new row (a new digest), and datasets keep pointing at the old one, which is what provenance needs: a run records the bytes it read. Each scan links to the rows it found (`inventory_files`), so the samples page shows exactly that scan's files.

A dataset made in the builder points at FileRecords by id, **never at raw paths** (api.md): every file was found and hashed by an agent, so a path can't be mistyped and a digest can't be wrong. `dataset_files` gains a nullable `file_id`; the script's datasets leave it empty.

## 5. Samples: pairing and names

When a scan finishes, the API proposes samples from its files. A pure function (`samplesheet.rs` in the API) with unit tests on real-world file names, so the rules live on the server like every other rule (UX.md §10), and the grid starts from its answer.

1. **Find the read number.** The last `R1`/`R2`/`1`/`2` token before the extension, after `_` or `.`, with Illumina's optional `_001` chunk: `A_S1_L001_R1_001.fastq.gz`, `A_R1.fq.gz`, `A_1.fastq`, `A.1.fq`.
2. **Pair** files whose names are equal once the token is removed, in the same folder. Two mates make a paired sample, R1 first.
3. **Name the sample** after the shared part, dropping Illumina's `_S<n>` sample number and `_L00<n>` lane when present, and replacing characters a sample name can't have (api.md: letters, digits, `_`, `-`, `.`) with `_`.
4. **Single-end** if no file has a mate: one file per sample, named after the file.

**Lanes.** A sample sequenced on several lanes has several pairs. P1's steps take one pair per sample, and merging lanes (concatenating each mate's files, as nf-core/rnaseq does) is a step of its own that comes later. Until then each lane becomes a sample (`A_L001`, `A_L002`) with a warning, so the scientist can choose to keep or drop them.

**Problems.** The proposal comes with its own warnings (lanes, files without a mate, renamed samples). The grid calls `POST /api/datasets/check`, which runs the same checks as create without writing anything, after each edit (debounced), and shows the answer beside the grid. Errors stop create; warnings don't:

| Errors | Warnings |
|---|---|
| A sample with more than two files | A condition with only one sample (no replicates) |
| Paired and single-end samples mixed (a file missing its mate) | A sample split across lanes, or a file without a mate (from the proposal) |
| Two samples with the same name, or a file used twice | A metadata column with empty cells |
| A sample name or column name that isn't allowed | Files in the scan left out of the dataset (shown by the grid) |
| A file on another agent's machine, or one no scan found | |

## 6. Datasets with metadata

A dataset gains **metadata columns**: an ordered list of names (`condition`, `replicate`, `batch`, …) and, per sample, a text value for each. The grid offers `condition` and `replicate` and lets the scientist add, rename and remove columns.

- Column names: a letter first, then letters, digits and `_`, at most 32 characters, and not `id`, `sample` or `single_end`, which `meta` already uses. Values: text, at most 200 characters, no line breaks. Typed columns (a number for a covariate) can come when a step needs one.
- **Datasets don't change once created.** A run records the dataset it read, and changing a sample's condition afterwards would rewrite what that run was. Fixing a mistake means a new dataset; "New dataset from this one" (the grid, prefilled) can come later.
- Stored as `datasets.columns TEXT[]` and a new `dataset_samples (dataset_id, sample, position, metadata JSONB)`: one row per sample, in grid order, so samples are a table of their own as control-plane.md §2 draws them.

```
POST /api/datasets { name, agent_id, columns: ["condition", "replicate"], samples: [
  { sample: "ctrl_1", files: [{ file_id }, { file_id }], metadata: { condition: "control", replicate: "1" } }, … ] }
```

The file-id form is the builder's. The raw-path form (`uri`, `digest`, `size`) stays for `scripts/register-dataset.sh`, a headless way to register data that both test scripts still use; with accounts (M7) it becomes an admin's tool. The dataset page shows the metadata columns in its samples table.

**At launch nothing new happens in M4**: no step in the library reads metadata yet. How metadata reaches a step (in each sample's `meta`, or as a sample-sheet file for the steps that compare groups) is decided with DESeq2 in M5, its first user (§8).

**Digests at use.** A FileRecord says what a file was when scanned. The agent checks each dataset file's size before a job and its digest through the digest cache (unchanged path, size, modification time and inode means unchanged bytes; otherwise it hashes again), and fails the job as a bad lease if the file has changed, naming it. Only files under the data roots are checked this way: earlier jobs' outputs and downloaded references are vouched for elsewhere (the collector, the reference store).

## 7. Single-end steps

quantification.md §5 promised these with M4, when single-end datasets can be made in the UI. Every FASTQ step today takes paired reads. A port typed `FASTQ` with no `paired` qualifier accepts either, and an output declared to *follow* an input (`"follows": "reads"`) takes that input's pairedness. In the protocol, `paired` is an `Option<bool>`, left out of the JSON when it is `None`, so older documents read and write as before.

Which reads a run gets is known only from its datasets, so the compiler settles these types twice (`compiler/src/resolve.rs`), walking the graph in topological order and checking every edge again with the settled types:

- **At validation**, with no datasets: whatever the steps alone decide, such as fastp 0.1.0's paired output feeding a step that takes either. An edge that may be right with some dataset is accepted (`can_connect` treats an open side as "maybe"), and the palette's `connects_to` lists it.
- **At launch**, with each run input's pairedness from its dataset (every sample with two files: paired; every sample with one: single-end). The API then plans again, so job interfaces and generated code only ever carry `Fastq { paired: Some(..) }`. A step that takes only pairs fed single-end reads (or the reverse) is the launch problem `reads_dont_fit`, naming both ends.

An unsettled type reaches codegen only in an export made without a dataset. There the generated code decides per sample: `single_end: files.size() == 1`.

New versions: `fastqc` 0.3.0, `fastp` 0.2.0 (its trimmed `reads` follow its input), `salmon_quant` 0.2.0, and the template moves to them. Their modules already read `meta.single_end`. Salmon's library types in the `lib_type` choices (`IU`, `ISR`, `ISF`) describe pairs, so for single-end reads the 0.2.0 module drops the leading `I` (`ISR` → `SR`, `IU` → `U`). Checked with a real run on single-end test reads: Salmon ran with `--libType U` and mapped about 79% of reads.

## 8. Open questions

- **How metadata reaches steps** (decide in M5). D2 in the P1 review said "in `meta`". Two routes, which can coexist:
  - *In `meta`*: run-input manifests gain the metadata columns, and the compiler merges them into each sample's `meta`. Natural for Nextflow, but `meta` is part of every task's inputs, so for the cache (M6) relabelling a sample's condition would re-run fastp and Salmon for nothing, and `meta` is rebuilt from manifests at each job boundary, which carry only `sample,path`.
  - *As a sample sheet*: steps that compare groups (DESeq2) take a `SampleSheet` input, a CSV of the dataset's samples and columns, which is also what nf-core's `deseq2/differential` reads. Only those steps re-run when metadata changes, and the sheet's digest is its provenance.
- **Long polling** for inventory requests, if 2-second polls ever matter (§3).
- **Merging lanes** as a step (§5).

## 9. Build order (M4)

One pull request each, opened one at a time against `main`. Built 2026-12-21 as #74–#80, with the digest check before a job (part of 4) in its own PR, #81, and this list's 8 as #82:

1. This design doc.
2. Agent: `--data-root`, `DataRoots::resolve`, job inputs checked against data roots; `dev.sh`, `e2e.sh` and the README updated.
3. Protocol and API: the inventory messages, `inventories`, `files` and `inventory_files` tables, the agent endpoints with the reaper and start deadlines, and the UI endpoints (`POST /api/inventories`, `GET /api/inventories/{id}`), with OpenAPI.
4. Agent: the inventory loop beside the job loop, browse and scan, the digest cache, dataset files checked through it before a job; the e2e test browses and scans its test data.
5. API: proposed samples (pairing and names), datasets from FileRecords with metadata columns, `POST /api/datasets/check`.
6. Web: the New dataset page (where, scan progress, the grid, problems, create), metadata on the dataset page; "Add dataset" opens it.
7. Single-end steps (§7): the compiler's "follows" outputs, new step versions, the template.
8. Docs: progress log, DESIGN.md §10 and UX.md updated.
