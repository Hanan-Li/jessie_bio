# Reports design

How report outputs and failure logs get from an agent's disk to the scientist's browser: what the agent uploads, how the control plane stores it, and how the browser shows untrusted tool HTML safely. Code: `crates/protocol`, `crates/agent/src/serve.rs`, `crates/api` (storage, agent upload, run files), `web/app/(app)/runs/`.

Part of the design; the overview, and the rules every part follows, are in [`docs/DESIGN.md`](../DESIGN.md). What a report *is* and why it is shown this way was decided in the P1 review (DESIGN.md §3.7); this doc is how it is built. Designed 2026-12-14 for P1 milestone M1 (DESIGN.md §10).

## 1. What gets uploaded

Two kinds of **run file**, the only bytes besides project files that cross from an agent to the control plane (protocol.md §5 keeps every other output on the agent's disk):

- **Reports:** every file of a job output whose type is report-typed: `HtmlReport` (FastQC, MultiQC) and `ReportArtifact` (Vega-Lite, later). One function, `SemanticType::is_report()` in `protocol`, decides this for both sides, so the agent and the control plane never disagree about what is a report. Outputs are collected only when a job succeeds (agent.md §2), so only succeeded jobs have reports.
- **Logs:** when a job ends `failed` or `timed_out`, the agent uploads Nextflow's console output (`logs/stdout.log`, which holds Nextflow's "Error executing process" summary with the failing command's stderr) and `.nextflow.log` (the full debug log). A job that never started Nextflow (a bad lease) has no logs; its reasons are already in `warnings`.

**Size caps**, so one runaway file can't fill the control plane's disk: a report larger than 64 MiB (the same limit as a result body) isn't uploaded, and the result gets a warning saying so; the report then shows as "too large to upload" and stays on the agent's disk. A log larger than 8 MiB uploads only its last 8 MiB, since the end of a log is where the error is. A FastQC report is under 1 MB and a MultiQC report a few MB.

## 2. The upload, then the result

```
agent                                               control plane
  │  job ends                                          │
  │  PUT /api/agent/jobs/{id}/files/{digest}?attempt=N │  lease check, hash the body,
  │  (raw bytes, one call per file) ─────────────────► │  store by digest, record the upload
  │  ◄──────────────────────────────────── 204 ─────── │
  │  POST /api/agent/jobs/{id}/result ───────────────► │  link uploads to outputs and logs
```

1. **Upload first, then report.** The result is the agent's last word on a job, and once it is accepted the lease is gone, so nothing can be sent after it. Uploading first also lets the control plane check the result against what arrived, in the result's own transaction.
2. **Scoped to the lease**, like heartbeats and results (api.md): the call is accepted only from the agent holding the job's current lease, for the current `attempt` (in the query string, since the body is the file). The control plane hashes the body and refuses it (`422`) if the digest doesn't match: a truncated or corrupted upload is never stored. Bodies over 64 MiB are refused before they are read.
3. **Idempotent.** Storing a digest that is already stored is a no-op, so a retried upload (a timeout after the bytes arrived) is harmless, and two samples with identical reports are stored once. Each upload is recorded in `job_uploads (job_id, attempt, digest, size)`.
4. **The result links them.** `JobResult` gains `logs: [{ name, size, digest }]` (`#[serde(default)]`, so older agents and older control planes keep working, protocol.md §6). When the result is accepted, each file of a report output (which outputs are reports, and their steps, comes from the job's interface written at launch, not from the agent's claims) and each log whose digest was uploaded *for this job and attempt* becomes a row in `run_files`. A digest that wasn't uploaded is skipped, not refused: a report that failed to upload must not fail a run whose science succeeded, and the agent has already added a warning. Requiring the upload to belong to the same attempt means an agent can never attach another project's stored file to its run by naming its digest.
5. **Heartbeats continue** during uploads, as they already do until the result is accepted (agent.md §3), so a slow upload never loses the lease.

Upload failures are retried a few times with backoff, then given up with a warning; the result is posted either way. A control plane too old to know the endpoint answers `404`, which the agent treats the same way.

## 3. Storage

A small interface in `crates/api` (`files.rs`), so the backend can change without touching the endpoints: `FileStore` with `put(digest, bytes)` and `get(digest)`. It is an enum with one variant per backend rather than a trait: the list of backends is short and closed, adding S3 makes the compiler point at every `match` that must handle it, and Rust can't yet put async trait methods behind a `dyn` pointer without a helper crate.

- **Local directory** (development and single-machine installs): `JESSIE_FILES_DIR`, laid out like the agent's blob cache (`sha256/<2 hex>/<rest>`): write to a temporary file in the store's own `tmp/`, then rename into place, so a half-written file is never visible. `scripts/dev.sh` and `scripts/e2e.sh` set it.
- **S3** later, behind the same trait; `get` can then become a presigned redirect. Long term agents write outputs to S3 themselves (DESIGN.md §3.7), and this store is where those reports will be read from.
- Not Postgres: project files are a few KB of text and live in the `blobs` table, but reports are MBs, and keeping them out of the database keeps backups and the eventual move to S3 simple.

Files are held in memory while hashed and stored (at most 64 MiB); streaming can come with S3. Nothing is deleted in P1 (no retention work, DESIGN.md §10): uploads from an attempt that was later retried stay stored but unlinked.

**`run_files`**, one row per report or log of a run: `id`, `run_id`, `job_id`, `attempt`, `kind` (`report` or `log`), `node` and `output` (the step and port, for reports; a log belongs to the whole job, which may run several steps), `sample` (for per-sample reports), `name` (the file name, e.g. `gut_1_fastqc.html`, or `nextflow.log`), `media_type`, `digest`, `size`. The media type comes from the file name (`.html` is `text/html`, logs are `text/plain`, anything else `application/octet-stream`).

## 4. Showing reports in the browser

Tool HTML is untrusted (DESIGN.md §3.7, §8.4): MultiQC and FastQC are well-behaved, but a report is whatever the module wrote, and modules will one day come from other authors. The defence is that a report never runs with our origin's privileges.

- **The sandbox comes from the response, not only the page.** `GET /api/run-files/{id}/content` sends `Content-Security-Policy: sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:`, plus `X-Content-Type-Options: nosniff`. The `sandbox` directive gives the document an opaque origin wherever it is opened: in our iframe (which also has `sandbox="allow-scripts"`, never `allow-same-origin`), and equally when someone opens the report in its own tab. It can run its own scripts (MultiQC's plots need them) but can't read our cookies or storage or call our API as the user, and `default-src 'none'` stops it fetching anything from the network.
- **A storage shim.** A sandboxed document's opaque origin makes the browser throw on any use of `localStorage`, `sessionStorage` or `document.cookie`, and MultiQC keeps its settings there: checked in Chromium on 2026-12-14, a real MultiQC 1.35 report stopped at the first throw, stuck on "Loading report". So HTML is served with a small inline script inserted after its `<head>` tag (never before `<!doctype>`, which would switch the page to quirks mode) that gives it in-memory storage and an empty cookie. Its settings work, are forgotten when it closes, and never leave the sandbox. Only the served bytes change; the stored file and its digest don't. With the shim, MultiQC's Plotly plots and a FastQC report render fully.
- **How the iframe authenticates.** An iframe's `src` can't carry our bearer token (the development token lives in sessionStorage, UX.md §10). So the content endpoint also accepts a **signed URL**: `?expires=<unix time>&sig=<HMAC-SHA256 of file id and expiry>`, keyed by a secret the API holds (`JESSIE_URL_SIGNING_KEY`, or a random key at startup, which only means links die on restart). The UI asks for one when a report is opened (`POST /api/run-files/{id}/link`, bearer-authenticated, returns a URL valid for 10 minutes), so no token ever appears in a URL, and the link stays usable for "Open in new tab". The same mechanism works unchanged when accounts replace the development token (M7).
- **Rejected alternatives.** Fetching the HTML with the token and putting it in `srcdoc`: works in the iframe, but "open in new tab" would need a `blob:` URL, which runs with *our* origin, so a report could read the session. Serving reports from a separate origin (`reports.example.com`) is the strongest isolation and what large sites do; it can come with hosting, and the CSP sandbox gives most of the same protection without a second domain in development.
- **Logs** are plain text: the UI fetches them with the bearer token and renders them as text (never as HTML), so they need no signed URL. They're served with the same headers anyway.

The run endpoint (`GET /api/runs/{id}`) lists each job's run files (id, kind, node, output, sample, name, size), so the run page needs no extra request to know which steps have reports.

## 5. On the run page

Following DESIGN.md §3.7 (results live on the canvas) and UX.md §4.3:

- A step with reports gets a **report badge** on its card. Thumbnails are left for later: a thumbnail of tool HTML needs a headless browser to render it, which isn't worth it until there are plots (M5, PNG and Vega-Lite).
- Selecting the step lists its **reports** in the side panel (one per sample for FastQC, one for MultiQC). Opening one shows it in a wide overlay with the sandboxed iframe, the step and sample it came from (provenance), and "Open in new tab". The side panel is too narrow for MultiQC.
- A **failed** step shows the end of its console log in the side panel, under the failure reason, with the full logs one click away.

## 6. Build order (M1)

1. This design doc.
2. API: the file store, `job_uploads` and `run_files`, the agent upload endpoint, linking in the result; `protocol` gains `is_report()` and `JobResult.logs`.
3. Agent: `agent serve` uploads reports and failure logs before the result; `scripts/e2e.sh` checks that the stub run's reports arrive.
4. API for the UI: run files in `GET /api/runs/{id}`, signed links, the sandboxed content endpoint; OpenAPI and TypeScript types regenerated.
5. Web: report badges, the reports list and overlay, failure logs on the run page; checked in a browser with real FastQC and MultiQC reports.
