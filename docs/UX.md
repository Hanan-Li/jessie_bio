# Jessie's Bioinformatics Platform — Initial UX

**Status:** Draft v1, being built (§8 steps 1-8 done, see §11) · **Date:** 2026-11-28 · **Author:** David (with design assistance from Claude)

The first web UI: what a scientist sees, built on the endpoints P0c already has (docs/design/api.md) plus the read endpoints listed in §6 below. Implementation follows the end-to-end CI test (P0c PR 6). Product intent (canvas, samplesheet builder, run monitor, reports) is in DESIGN.md §3; this document turns the parts that exist today into screens, and names what the API still lacks.

---

## 1. Scope

**In the first UI ("v0"):** sign in with the development token, build and save a pipeline on a canvas, launch it against a registered dataset, watch the run, see its outputs, and see which compute environments and agents exist.

**Not yet**, because the platform underneath doesn't do it yet:

| Missing | Why | What v0 shows instead |
|---|---|---|
| Parameter forms | Built in P1 M2 (docs/design/compiler.md §4) | The inspector shows a form for each setting of the step's version |
| Opening a report or downloading a file | Outputs stay on the agent's disk (§4.1) | Each output with its size, digest and where it lives (agent, path), with a copy button |
| Creating a dataset from the browser | Digests need the bytes; the inventory flow is P1 (§4.3) | Built in P1 M4: the New dataset page (§4.6) |
| Logs | The agent doesn't upload them | Failure reason, failed task and exit code, warnings |
| Projects, users, roles | P1 (§8) | One implicit project; one signed-in "developer" |
| Cache preview, analysis nodes, reports | §5.2, §3.7, §3.8 | Nothing |

Each gap gets an honest empty state that says what will be there and when, never a disabled control with no explanation.

## 2. Principles

1. **The scientist's words, not the system's.** A canvas node is a **step**; a run input is an **input** ("Reads for FastQC"); a segment/job is never shown by default. Nextflow, segments, leases, attempts and digests live behind a "Details" disclosure for the bioinformatician.
2. **Invalid pipelines can't be drawn** (§3.2). While a wire is being dragged, only compatible input ports light up. Server validation is the backstop, not the main feedback.
3. **State at a glance.** Every run, step and agent has one state shown in the same pill, with the same colours everywhere (§5).
4. **Every number points somewhere.** An output links to the step and run that made it; a run shows the pipeline version and dataset it used. Provenance is visible from day one, even before reports exist.
5. **Honest about the walking skeleton.** A stub run is labelled as one (once the agent reports it, §12 known gaps). An agent that hasn't been seen is "Offline", not silently waiting.

## 3. Information architecture

A left sidebar with four places, plus the signed-in identity at the bottom:

```
Runs        (home)   list → run page
Pipelines            list → builder (one pipeline, its versions) → launch
Datasets             list → dataset page
Compute              environments and their agents
```

Runs is home because the most frequent visit is "is my run done?" (Pipelines is home until the run page is built, §8). Launching starts from a pipeline (pipeline first, then data), matching `POST /api/runs { pipeline_version_id, ... }`; a "Run with this dataset" shortcut on a dataset page opens the same launch dialog with the dataset pre-filled.

URLs: `/runs`, `/runs/{id}`, `/pipelines`, `/pipelines/{id}?version=3`, `/pipelines/new`, `/datasets/{id}`, `/compute`.

## 4. Screens

Mockups of each: a [clickable prototype](https://claude.ai/artifact/UNANZrDNizzpXsLypRy5rM) (private to David), using the real test pipeline (FastQC → MultiQC) and the ggal test data.

### 4.1 Sign in

One field: "Development token", stored for the browser session only (`sessionStorage`), sent as `Authorization: Bearer …`. A `401` anywhere returns here with "The token was refused. Check `JESSIE_DEV_TOKEN` on the server." Replaced by Clerk in P1 with no change to the rest of the UI.

### 4.2 Runs list

A table, newest first: state pill, pipeline name and version, dataset(s), compute environment, started, duration (live while running). Filters: state (All, Running, Failed, Succeeded, Cancelled). A running row shows step progress as "3 of 5 steps done". Empty state: "No runs yet. Open a pipeline and press Run."

### 4.3 Run page (the run monitor)

The most important screen. Three regions:

- **Header:** run state pill, pipeline name and version (link), dataset (link), compute environment, started and finished times, duration. **Cancel run** while running, behind an inline confirm ("Stop this run? Steps already finished keep their outputs."); while jobs stop, the pill reads "Stopping".
- **Graph:** the pipeline's canvas, read-only, each step coloured by its state (§5). A per-sample step shows a small "3/4 samples" counter from its tasks. Clicking a step selects it.
- **Side panel for the selected step:** state and why (waiting for which step, failed because, skipped because which step failed), its tasks (sample, status, exit code, duration), its outputs (name, sample, size, digest shortened with copy, location "on agent `lab-server-1` at `…/results/fastqc_1__zip/gut/gut_1_fastqc.zip`"), and a **Details** disclosure: job index, attempt "2 of 3", agent, lease state, warnings.

A failed run opens with the failed step selected and its failure reason at the top of the panel. A run that is `running` while every unfinished job is `queued` and no agent of its environment is online shows a banner: "Waiting for an agent in `lab-server`. No agent has checked in for 12 minutes." This is the commonest confusing state on a fresh install, and the queue alone can't tell it apart from a busy agent.

Updates: poll `GET /api/runs/{id}` every 2 s while the run is unfinished, stop when it is final (TanStack Query `refetchInterval`). Server-sent events can replace polling later without changing the screen.

### 4.4 Pipeline builder

- **Palette (left):** steps grouped by what they do (Quality control, Alignment, …; grouping comes from a spec field to add, falling back to "Other"), each with a one-line description and its input and output types as chips. Search box. Drag onto the canvas, or double-click to add.
- **Canvas (centre, React Flow):** steps as cards with typed ports. Port colour comes from the semantic type (FASTQ, QC report, HTML report, …), and the port's shape from cardinality: a circle for per-sample, a square for per-dataset, so a gather edge (circle → square) is visible. Dragging from an output dims every incompatible input. An unconnected input is drawn as an **input slot** under its port, inside the card ("Run input: FASTQ, paired, one per sample"), since it becomes a run input at launch. (First drawn outside the card, at the canvas edge; it was clipped at the screen edge and could sit on a neighbouring step.)
- **Inspector (right):** the selected step: name and version (a version picker when several exist), description, ports with their types in words, and a form for its settings (P1 M2).
- **Toolbar:** pipeline name, version picker ("v3, saved 28 Nov"), **Save as new version**, **Run**, and a validity indicator ("Ready to run" / "2 problems").

Validation: every change is sent to `POST /api/validate` after 500 ms of quiet. Each error is drawn on the node or edge it names, and listed in a problems drawer (§5.2). Save and Run are disabled with the reason shown while there are problems.

Versions are immutable (§4.3), so editing a saved version edits a **draft** that becomes the next version on save. An invalid draft can't be saved to the server today, so v0 keeps drafts in the browser (`localStorage`, per pipeline) and says so: "Draft kept in this browser." (D2, decided.)

### 4.5 Launch dialog

Opened from **Run** in the builder (or from a dataset). Three short steps in one dialog:

1. **Where:** pick a compute environment. Each option shows its agents' status ("1 online"). Choosing one with no agent online is allowed with a warning: the run will wait.
2. **Inputs:** one row per input slot ("Reads for FastQC: FASTQ, paired, per sample"), each with a dataset picker. The picker lists only datasets on agents of the chosen environment; others are listed greyed with why ("on `cloud-1`, not in this environment"). Next to the choice: "4 samples, 8 files".
3. **Review and launch:** pipeline and version, environment, inputs. **Launch** calls `POST /api/runs` and navigates to the new run page.

Errors from the server's launch checks (`invalid_launch`, §4.3) are shown on the row they concern (a missing input, a dataset on the wrong agent, single-end files for a paired input), since each detail names its input.

### 4.6 Datasets

List: name, samples, files, total size, where it is (agent and environment), registered. Dataset page: samples with their files (path, size, digest), the runs that used it (provenance from `run_inputs`), and **Run with this dataset**. "Add dataset" opens a panel explaining that datasets are registered from the machine that holds the files, with the `scripts/register-dataset.sh` command filled in for the chosen agent. The samplesheet builder (§3.5) replaces this panel in P1.

As built in P1 M4 (design/samplesheets.md): **New dataset** (`/datasets/new`) picks the agent and, when it has several, the data folder; browses folders (breadcrumb, FASTQ files with sizes); **Scan this folder** shows the agent's progress ("hashing 12 of 40 files"), or the failure with **Try again**; then a grid of the proposed samples: an include checkbox, the name, R1/R2 pickers (one File column for single-end), and metadata columns (`condition` and `replicate` to start; rename, remove, add). Files left out are listed, and a Problems panel shows the API's `POST /api/datasets/check` answer 400 ms after the last edit. **Create** opens the new dataset, whose page shows the metadata columns. The command-line dialog stays behind a small **From the command line** button. Pure grid logic is in `web/lib/datasets/grid.ts`.

### 4.7 Compute

Environments as sections: Nextflow version, time limit, and its agents. Each agent: name, state (§5.1), agent version, last seen, current job (link to its run). "Add agent" shows the `api create-agent` command, since tokens are created by a setup command (§4.3).

## 5. State vocabulary

### 5.1 One pill per state

| Object | Stored state | Label | Colour |
|---|---|---|---|
| Run | `running` | Running (or Stopping, Waiting for an agent: §4.3) | blue |
| Run | `succeeded` / `failed` / `cancelled` | Succeeded / Failed / Cancelled | green / red / grey |
| Step (from its job) | `blocked` | Waiting for *previous step* | grey outline |
| Step | `queued` | Queued | grey |
| Step | `leased` | Running; Stopping if `cancel_requested`; "Retry 2 of 3" beside it when `attempt > 1` | blue |
| Step | `succeeded` | Done | green |
| Step | `failed` | Failed | red |
| Step | `skipped` | Skipped: *upstream step* failed | grey, struck |
| Step | `cancelled` | Cancelled | grey |
| Task | `completed` / `cached` / `failed` / `aborted` / other | Done / Reused / Failed / Stopped / Other | green / green outline / red / grey / grey |
| Agent | lease poll within 1 min, or holds a live lease | Online (Busy with a job) | green |
| Agent | otherwise, or never seen | Offline (last seen 2 h ago) / Never connected | grey |

A step's state is its job's state: steps in one segment share a job, so FastQC and MultiQC run "together" when they are one segment. Within a running job, a step is shown Done once every task of its process has completed, so the graph still moves step by step. Task names carry the process alias (`FASTQC_fastqc_1 (gut)`), which maps a task to its step.

Colour is never the only signal: each pill has its label, and Failed and Skipped have icons.

### 5.2 Validation errors in plain words

| `code` | Shown on | Message |
|---|---|---|
| `type_mismatch` | the edge | "FastQC's HTML report can't feed MultiQC: it needs QC reports." |
| `input_connected_twice` | the input port | "This input already has a connection. Remove one." |
| `cycle` | the nodes | "These steps form a loop. Pipelines run in one direction." |
| `unknown_spec` | the node | "This step (fastqc 9.9.9) is no longer in the library. Choose another version." |
| `unknown_node`, `unknown_input_port`, `unknown_output_port` | the edge | "This connection points to a step or port that doesn't exist." (should only follow an old draft) |
| `duplicate_node_id`, `invalid_node_id` | the node | Fixed by the UI, which generates ids (`fastqc_1`); shown only for a hand-edited canvas |
| `unknown_param` | the node | "fastqc_1 has a setting called dpi, which this step doesn't have." |
| `invalid_param` | the node | "fastqc_1's kmers setting must be at most 10." |

## 6. What the API needs

The UI needs these before or alongside each screen (they are the "frontend API design" item in DESIGN.md §12). All are reads except layout, and none changes the queue.

| Need | Endpoint or change | For |
|---|---|---|
| Palette | `GET /api/node-specs`: every published spec with ports and types (built). A description and group per spec (new optional spec fields) come with the palette UI, step 3: adding them to an already-published spec version changes it, which the library sync refuses, so they need a new spec version or a sync rule for display-only fields | Builder |
| Compatible ports | In the same response, each output port lists the inputs it can connect to, computed by the compiler's `can_connect`, so the browser never re-implements type rules | Builder |
| Pipelines | `GET /api/pipelines` (name, latest version, updated); `GET /api/pipelines/{id}` (its versions); `GET /api/pipeline-versions/{id}` (canvas, layout, run inputs with types); `GET /api/pipeline-versions/{id}/export` (zip of Nextflow projects, the builder's Export button) | Builder, launch |
| Layout | `layout` saved with a version, outside the canvas (D1, decided) | Builder, run page |
| Datasets | `GET /api/datasets` (counts, size, agent and environment), `GET /api/datasets/{id}` (samples, files, agent, runs that used it) (built, step 5) | Datasets, launch |
| Runs | `GET /api/runs?state=` with pipeline name and version, dataset names, step counts (built, step 7) | Runs list |
| Run page | `RunView` gains, per job, the canvas nodes it runs and `created_at`/`finished_at`; and the pipeline name and version number (built, step 7: the nodes are recorded at launch in `jobs.nodes`) | Run page |
| Compute | `GET /api/compute-envs` with agents, `last_seen_at`, current leases and a `status` (`online` / `offline` / `never_connected`, §5.1) the server decides with the database's clock (built, step 5) | Compute, launch |
| Browser access | Same-origin: the Next.js dev server proxies `/api/*` to the API (rewrites), so no CORS layer is needed; in production one proxy serves both | All |

Then OpenAPI (utoipa) and a generated TypeScript client, as §9 planned, so the frontend's types come from the Rust structs.

## 7. Decisions for David

- **D1. Where node positions live. Decided 2026-11-28: a separate layout.** `POST /api/pipelines { name, canvas, layout }`, where `layout` maps node ids to positions (`{ "fastqc_1": { "x": 230, "y": 50 } }`), optional (`#[serde(default)]`) and stored in a nullable `layout JSONB` column on `pipeline_versions`, as immutable as the canvas. The compiler never sees it, so the canvas stays exactly what the compiler reads (and what cache keys will hash), and moving a box can never change a run; `Canvas` keeps `deny_unknown_fields`. The UI ignores positions for nodes that no longer exist and auto-places nodes without one (§10), so the server never rejects a pipeline over its layout. Rejected: positions inside each canvas node (mixes presentation into the compiler's input and the cache key), and auto-layout only (loses the author's arrangement as pipelines grow). David chose it although it adds a little to P0, for the better experience.
- **D2. Drafts. Decided 2026-11-28: in the browser for v0.** Unsaved work lives in `localStorage` (per pipeline, canvas plus layout), since the server stores only valid, immutable versions; the builder says "Draft kept in this browser", so nobody expects it on another machine. A draft is lost if browser data is cleared, and saving it as a version is how work is kept. David judged server-side drafts unnecessary for now; a `pipeline_drafts` table (any canvas, mutable, one per pipeline and user) can come with user accounts in P1 if needed.
- **D3. "Step" or "node" in the UI. Decided 2026-11-28: "step".** Scientists see "step" everywhere in the UI (palette, canvas, run page); the docs, code and API keep "node", the bioinformatician's and the compiler's word.
- **D4. Build order. Decided 2026-11-28: builder first** (§8), so the core no-code experience (build a pipeline, launch it) is available first. Considered: the run page first (only read endpoints, testable against script-launched runs, but the UI only watches for a while), and a thin slice (run page, launch, then builder). Accepted costs: more API work before the first screen appears (specs with compatible ports, pipelines read back, `layout`), and until the run page lands a launch ends on a confirmation with the run id rather than a live view.

## 8. Build order

Small PRs, one at a time against `main`, after P0c PR 6. Builder first (D4):

1. *(Done.)* API for the builder: `GET /api/node-specs` with compatible inputs per output port, `GET /api/pipelines`, `GET /api/pipelines/{id}`, `GET /api/pipeline-versions/{id}`, and the optional `layout` on save (D1), tested with `#[sqlx::test]`.
2. *(Done.)* `web/` skeleton: Next.js, shadcn/ui, TanStack Query, the `/api` proxy, sign-in, sidebar, pipelines list (home until the runs list exists).
3. *(Done.)* Builder, part 1: palette, canvas with typed ports and compatible-port highlighting, input slots, browser drafts (D2), layout.
4. *(Done.)* Builder, part 2: live validation with errors on steps and edges, the problems drawer, save as a new version, the version picker.
5. *(Done.)* API for launch: `GET /api/datasets`, `GET /api/datasets/{id}`, `GET /api/compute-envs` with agents.
6. *(Done.)* Launch dialog, ending on a confirmation with the run id until the run page exists.
7. *(Done.)* API for runs: `GET /api/runs`, and `RunView` gains each job's nodes, job times and the pipeline name and version.
8. *(Done.)* Runs list and run page: the read-only graph from the saved layout, polling, cancel. Runs becomes home.
9. *(Done.)* Datasets and compute pages.
10. OpenAPI and the generated client, replacing hand-written types, *(Done)* in two PRs: the API describes itself (utoipa, `crates/api/openapi.json`, `GET /api/openapi.json`), and the web's types are generated from it.

Frontend tests: component tests for the state vocabulary and error mapping (pure functions), and one Playwright test in the end-to-end CI job: launch from the UI, watch the stub run reach Succeeded.

## 9. Later

- **P1:** samplesheet builder in Datasets (§3.5), parameter forms in the inspector, reports on the run page (§3.7), cache preview in the launch dialog (§5.2), logs, projects and members.
- Live updates over server-sent events, if polling ever costs too much.

## 10. Frontend architecture

Decided 2026-11-28 before any UI code: David reviewed the plan and approved it. The aim is a thin, well-tested browser layer in which the Rust API stays the single source of truth.

**Shape.** `web/` at the repo root: Next.js (App Router) with TypeScript, used as a client-rendered app. Next never fetches data on its own server, so the Rust API is the only backend; its one server-side job is the `/api/*` proxy (§6), so no CORS layer is needed. Routes: `/sign-in`, `/pipelines`, `/pipelines/new`, `/pipelines/[id]` (the builder, `?version=` picks a version), later `/runs`, `/runs/[id]`, `/datasets`, `/compute`. Components come from shadcn/ui (Radix plus Tailwind, copied into the repo), the canvas is React Flow, and a small layered layout places steps that have no saved position (as built, step 3).

**Layers, bottom up.**

1. **API client** (`web/lib/api/`): one typed `fetch` wrapper that adds the bearer token and turns the `{ error: { code, message, details } }` envelope into an `ApiError`. Hand-written types until step 10 generates them from the Rust structs (utoipa plus openapi-typescript).
2. **Server data:** TanStack Query, with one query key per resource and polling for runs (`refetchInterval`). Components never call `fetch` directly.
3. **Builder state:** a small Zustand store holding the draft canvas and layout in exactly the API's shapes. React Flow only displays it. Pure functions translate between canvas plus layout and React Flow's nodes and edges; that is where bugs would hide, so they get the most tests. The draft is written to `localStorage` per pipeline (D2), debounced.
4. **Rules stay on the server:** compatible-port highlighting reads `connects_to` from `GET /api/node-specs`, and live validation calls `POST /api/validate` (debounced, §4.4). A pure function maps each error in `details` to the step or edge it names. The browser never re-implements type rules.
5. **Pure domain modules:** the state-to-pill vocabulary (§5.1), plain-words errors (§5.2), auto-layout. No React in them, so they are easy to test.

**Sign-in** as §4.1: the development token in `sessionStorage`. The form checks the token (`GET /api/pipelines`) before keeping it, so a typo fails next to the field. A `401` from any query signs out with a reason the sign-in page shows. Real accounts (P1) change only the API client and the sign-in page.

**Testing and CI.** Vitest for the pure modules plus a few component tests (Testing Library); a `web` CI job runs `npm ci`, ESLint, `tsc --noEmit`, Vitest and `next build`; one Playwright test joins the e2e job (§8). Node 22 LTS pinned with `.nvmrc`; npm.

**As built (step 2).**
- Next 16 with Cache Components (its default): pages render a static frame and their Client Components fetch in the browser. Navigating away keeps a route mounted but hidden (React `<Activity>`), so its state survives Back; dialogs and the builder must allow for that.
- `web/components/ui/` comes from the shadcn CLI (`npx shadcn@4.22.2 add <name>`, style "radix-nova", base colour neutral, `web/components.json`), then `npm run format`. The skeleton first had hand-written stand-ins because the cloud session's network blocked ui.shadcn.com; David allowed the host and the CLI's versions replaced them. shadcn's dark mode keys off a `.dark` class; here it follows the operating system (`prefers-color-scheme`) instead, so no theme switcher is needed.
- The Geist font (the "nova" preset's) through `next/font`: downloaded once at build time and served by the app, so browsers never contact Google.
- Places that aren't built yet (Runs, Datasets, Compute) are in the sidebar with an honest empty state saying what will be there and what to do meanwhile (§1).
- Prettier formats `web/` (`npm run format`), like `cargo fmt` for Rust.

**As built (step 3, the builder's first part).**
- Every edit is a typed **canvas operation** (`web/lib/builder/operations.ts`: `add_step`, `remove_step`, `connect`, `disconnect`, `set_param`), applied by a pure function, the same set the AI assistant will use (docs/AI_ASSISTANT.md §1). Step ids are `<spec>_<n>`, the smallest free number.
- **Undo is by snapshot** (David's decision, AI_ASSISTANT.md §4): the Zustand store copies canvas and layout at the start of a change and undo restores the copy. One history: a group of operations is one entry, a drag is one entry (`beginChange` at drag start, `endChange` at drag stop, nothing recorded if nothing moved), and an assistant turn will be one entry. Ctrl/Cmd+Z and Ctrl/Cmd+Shift+Z.
- **Positions:** steps without one go one column right of the steps that feed them, in the first free row (`web/lib/builder/layout.ts`), instead of elkjs: pipelines are a handful of steps, and this is a few lines with no dependency. elkjs can replace it if wiring gets dense.
- **Compatible ports:** while a wire is dragged, every port it can't attach to fades; `isValidConnection` refuses the drop. The rules are the server's `connects_to`, plus structure the UI can check alone: not the same step, input not already fed, no loop.
- **Drafts:** one per pipeline in `localStorage` (`jessie.draft.<pipeline id>`, `jessie.draft.new` for an unsaved one), written 300 ms after a change and removed when the draft matches the saved version again. A pipeline with a draft opens on the draft (and its base version), so unsaved work is never hidden; otherwise `?version=N`, else the latest.
- **React Flow 12.12**, not 13: 13 was a two-week-old major release when this was built.
- The pipeline's name is editable only while it is new: saving under another name would start another pipeline.

**As built (step 4, the builder's second part).**
- **Live validation:** the canvas is sent to `POST /api/validate` 500 ms after the last edit (TanStack Query, keyed by the canvas, so an undo back to a checked canvas answers at once). The previous verdict stays on screen while the next one is checked, so problems don't flicker. A `422 invalid_pipeline` is a verdict, not an error; anything else shows "Couldn't check".
- **Problems in plain words** (`web/lib/builder/problems.ts`, §5.2): each `details` entry becomes a message plus the steps and edge it names. A step with problems gets a red border and a count, a bad wire turns red, and the problems drawer under the canvas lists them all; clicking one selects the step and zooms to it.
- **Inspector** (right panel): the selected step's version, problems, inputs and outputs in words, and its settings: one field per setting the spec declares (`step-settings.tsx`). Typed fields commit on blur or Enter, so each change is one undo entry; values are checked in the browser with the server's rules (`lib/builder/params.ts`) and again by the server. Cards say how many settings a step changed. With nothing selected: a summary and the run inputs, the ports that get a dataset at launch.
- **Save** is "Save as new version" once a pipeline exists: versions are immutable, so a save adds vN+1 and the builder reopens on it. Save is never disabled silently: the reason sits next to it ("Fix the 2 problems first", "No changes since v3", "That name is taken" with a link to that pipeline). A new pipeline can't reuse an existing name, because the API would add a version to that pipeline instead. After saving, the page waits for the pipeline's version list to refresh before opening vN+1; without it, the page fell back to the old version and kept the edits as a draft (caught in the browser check).
- **Version picker:** a select in the toolbar. With unsaved edits it asks first ("Discard your draft?", focus on Keep editing), because a draft belongs to one base version.
- Because Next keeps a page mounted after you leave it (step 2), saving a new pipeline resets the "New pipeline" builder, or it would reopen on what was just saved.
- Auto-placement rows are 220 px apart: a step card with a run-input slot is about 170 px tall, and at 170 px rows the cards touched.

**As built (step 6, the launch dialog).**
- **Run** sits next to Save in the builder and runs the version on screen. It only shows when there are no unsaved changes, because a run uses a saved, immutable version: with edits, Save comes first. With nothing to save, Save steps back to an outline button so Run is the main action.
- The dialog keeps its steps inside the dialog's content, which unmounts on close, so every opening starts fresh at "Where". It preselects an environment with an online agent. Changing the environment unpicks datasets that aren't usable there.
- Dataset pickers list every dataset: usable ones first with "2 samples, 4 files, 2.7 MB", the rest greyed with where they are ("On dev in cluster, not in this environment").
- The browser doesn't know how many files each sample has, so a paired input given single-end files is caught by the server's launch check; its `wrong_file_count` detail is shown in words on the input's row ("Sample pilot has 1 file, but this input takes 2 files per sample"). The rules for which detail goes on which row are a pure function, `web/lib/launch/launch.ts`.
- The compute list refreshes every 15 s while the dialog is open, so "1 online" stays true.
- It ends on "Run launched" with the run id, until the run page exists (step 8).

**As built (step 8, runs).**
- **Runs is home**: `/` and sign-in go to `/runs`. The list filters by state, shows each run's pill, "1 of 2 steps done" (with failures in red), its datasets, where it ran and when, and polls every 3 s while any run on it is running.
- **The vocabulary of §5.1 is one pure module**, `web/lib/runs/states.ts`, tested: a running run with no step running is "Waiting for an agent" (outlined), a cancelled run whose jobs haven't stopped is "Stopping", a step's pill is its job's, failures and skips carry an icon so colour isn't the only signal. Finished runs say "took 5 s"; cancelled ones say "stopped after", because a cancelled run didn't take that long.
- **Run page**: the saved graph read-only (React Flow without dragging or connecting, positions from the saved layout), each step showing its job's pill and wires animated into running steps; then one card per job (steps in one job run together), with its tasks and outputs. Outputs show the file name, with the full path and digest on hover. A job shows when it finished rather than how long it took, because a job's `created_at` is the launch, so any duration would include its time in the queue.
- **Polling** uses TanStack Query's `refetchInterval` as a function, so it stops by itself once nothing on screen can change; a cancelled run keeps polling while its jobs are still stopping.
- **Cancel** asks first ("Cancel this run?", focus on Keep running), since it can't be undone.
- **Launch** now opens the new run's page instead of showing its id.
- Checked in Chromium with a real `agent serve --stub`: the run page went from Waiting for an agent to Running to Succeeded on its own, with tasks and outputs; a second run cancelled from its page; the list and its filters; light and dark. Dark mode showed the run graph's zoom buttons as blank white boxes until it got React Flow's `colorMode="system"`, as the builder already had.

**As built (step 9, datasets and compute).**
- **Datasets list** (`/datasets`): name, samples, files, size, which agent and environment hold it, when it was registered; newest first. **Dataset page** (`/datasets/{id}`): each sample with its files (name, size, a shortened digest; full path and digest on hover), and the runs that used it, one row per run listing the inputs it filled, linking to the run page.
- **Add dataset** is a dialog that explains, in two sentences, that files stay on the machine that holds them, then fills in the `scripts/register-dataset.sh` command for a name and an agent picked from a list (the first online agent preselected) with a copy button. **Add agent**, per environment on the Compute page, does the same for `api create-agent` and `agent serve`. Both commands are built by `web/lib/setup-commands.ts`, which quotes names for the shell (`'Jo'\''s reads'`) and has tests.
- **Compute** (`/compute`): one section per environment with its Nextflow version, time limit ("runs stopped after 1 h") and "1 online", and a table of agents: the §5.1 pill, what each is running (links to the runs), version, last seen. Environments with an agent online come first, then those with agents, then empty ones (`envsByReadiness`), so the place a person can run in is at the top even when a development database holds many `e2e-…` environments. The agents' tables have fixed column widths so the sections line up.
- **Agent pill** (`agentPill` in `web/lib/runs/states.ts`): Busy (green) when online and holding a job, Online (green outline: idle, waiting for work, like the other outlined pills), Offline (grey), Never connected (grey outline).
- The "coming soon" placeholder is gone, since every sidebar page now exists.
- Checked in Chromium against the API with a launched run leased by a real agent token: the agent Busy with links to its runs, offline and never-connected e2e agents, both dialogs with a quoted name, the dataset page with its runs, a missing dataset's message; light and dark. The first look had the busy environment last (alphabetically after the `e2e-…` ones) and each section's columns at different widths, which led to the readiness order and fixed columns.

**As built (step 10, part 1: the API describes itself).**
- `#[derive(ToSchema)]` on every UI request and response struct and `#[utoipa::path]` on every UI handler; each module collects its handlers in a `Docs` struct, since handlers are private to their module, and `crates/api/src/openapi.rs` merges them. The agent endpoints are left out: the agent shares the `protocol` crate's types directly.
- Types from other crates (`Canvas`, `SemanticType`, `Cardinality`, `TaskStatus`, `ValidationError`, `Digest`) derive their schemas behind an `openapi` feature of `compiler` and `protocol`, which only the API turns on, so the agent doesn't build utoipa.
- States that were strings in the responses are Rust enums now (`RunState`, `JobState`, `AgentStatus`), read from their text columns with `#[sqlx(try_from = "String")]`, so the description lists their values and the generated TypeScript gets the same unions the hand-written types had.
- Every field of a response is marked required (present, maybe `null`), since the API always writes them all; utoipa's default would make each `Option` field `field?: T | null` in TypeScript. Request bodies keep optional fields optional.
- The description is checked in as `crates/api/openapi.json` and a test fails when it is stale (`UPDATE_EXPECTED=1 cargo test -p api` rewrites it, like the compiler's golden files), so a response change shows up in review. It's also served at `GET /api/openapi.json`, without a token.

**As built (step 10, part 2: generated types).**
- `npm run generate` runs openapi-typescript on `crates/api/openapi.json` and writes `web/lib/api/schema.d.ts` (checked in). `web/lib/api/types.ts` only gives the generated schemas the names the app uses (`RunView`, `NodeSpec`, …), so no shape is typed by hand any more. CI regenerates the file and fails if it differs.
- The chain, end to end: rename a Rust field and the API's description test fails; regenerate both and `npm run typecheck` lists every web file that used the old name. Tried with `DatasetSummary.total_size`: four errors, in the datasets list, the launch rules and their tests.
- The generated types are stricter than the hand-written ones were, which caught real mistakes: a port type is now a union with one shape per format (`paired` exists only on FASTQ), so `typeInWords` checks the format first; a launch problem's fields depend on its `code`, so `problemInWords` reads them after a `switch` narrows the type, without string lookups; and a test's `dataset_elsewhere` problem lacked the `dataset` field the server always sends. A node spec's `class` became an enum in the API for the same reason.

**Considered.** `useReducer` instead of Zustand for the builder: one less dependency, but the palette, canvas and inspector would share state through props or a hand-made context; React Flow's own examples use Zustand. A plain Vite single-page app instead of Next.js: simpler, since almost none of Next's server features are used, but Next gives the proxy and file-based routes built in and keeps server rendering available.

## 11. Implementation progress (where to pick up)

Written 2026-11-29, when David paused the build after step 6, so that it can be picked up later without the original conversation. Resumed 2026-12-03 with step 7.

**Done.** All on `main`, one PR per step, each checked in Chromium against a running API:

| Step | What | PRs |
|---|---|---|
| 1 | API for the builder: node specs with `connects_to`, pipelines list, pipeline, version with layout | #34 |
| 2 | `web/` skeleton: Next.js 16, shadcn/ui from the CLI, TanStack Query, sign-in, sidebar, pipelines list | #36, #37 |
| 3 | Builder part 1: palette, canvas, typed canvas operations, snapshot undo, drafts in `localStorage`, auto-layout | #38 |
| 4 | Builder part 2: live validation, problems on steps, wires and in a drawer, inspector, save as new version, version picker | #39 |
| 5 | API for launch: `GET /api/datasets`, `GET /api/datasets/{id}`, `GET /api/compute-envs` (agent status decided by the server) | #40 |
| 6 | Launch dialog: Run in the builder, where / inputs / review, server problems on the row they concern, ends on the run id | #41 |
| 7 | API for runs: `jobs.nodes` recorded at launch (migration `0006`, backfilled), `RunView` with each job's steps and times and the pipeline, `GET /api/runs?state=` with step counts | #43 |
| 8 | Runs list (home) and run page: state pills (§5.1), polling, read-only graph from the saved layout, tasks, outputs, cancel; launch opens the run page | #44 |
| 9 | Datasets list and dataset page (samples, files, runs that used it), Compute page (environments, agents with §5.1 pills, current runs), Add dataset and Add agent dialogs with the setup command filled in | #45 |
| 10 | OpenAPI: the API describes its UI endpoints (utoipa, checked in and tested), and the web's types are generated from it (openapi-typescript) | #47, this PR |

What each step built, and why, is under "As built" in §10.

**§8 is done.** Next is up to David: the known rough edges below, the Playwright test in CI, or the next slice of the product (run logs and result downloads, docs/design/api.md).

**P1 M1, reports on the run page** (docs/design/reports.md §5): a step with reports shows "2 reports" on its graph card, and clicking a step scrolls to its job's card. The card lists reports by step (FastQC by sample, MultiQC by file name); one opens in a wide dialog with the sandboxed iframe and "Open in new tab". A failed job's card shows its logs, the console output first, its last 60 lines with "Show all". The run page still has step cards below the graph rather than §4.3's side panel; reports fit there for now.

**After that:** not yet done from §8's testing line: the one Playwright test in the e2e CI job (launch from the UI, watch the stub run succeed). Component tests are few; the logic lives in pure modules with unit tests instead (`web/lib/builder/*`, `web/lib/launch/launch.ts`).

**Known rough edges, for later:**
- Every `scripts/e2e.sh` run against a development database leaves a compute environment, agent and dataset named `e2e-…`, so the launch dialog lists many "No agent online" environments there. The Compute page lists environments with an agent online first (step 9); a cleanup flag on the script, and the same order in the launch dialog, would help further.
- The dataset page has no **Run with this dataset** (§4.6): the launch dialog starts from a pipeline version, so it needs a pipeline picker first.
- The datasets list has no per-sample file counts, so the dialog can't warn about single-end files for a paired input before launch; the server refuses it and the dialog shows why on the row. Adding counts to `GET /api/datasets` would allow an earlier warning.
- An agent's `last_seen_at` only moves on lease polls; a busy agent counts as online because it holds a live lease (§5.1), which `GET /api/compute-envs` checks.

**How to check UI work** (CLAUDE.md has the full list; `scripts/dev.sh` starts the database, API, agent and web UI in one go): in `web/`, `npm run format`, `lint`, `typecheck`, `test`, `build`; then run the API (`DATABASE_URL=… JESSIE_DEV_TOKEN=… target/debug/api`, port 8470; in a resumed cloud session start Postgres first with `pg_ctlcluster 16 main start`) and `npx next start` (port 3000), and drive it with Playwright. Next keeps pages you left mounted but hidden (React `<Activity>`, §10 step 2), so browser scripts must pick visible elements (`.filter({ visible: true })` or role queries). An agent shows as online for a minute after one `POST /api/agent/lease` with its token, which is enough to try the launch dialog without running `agent serve`.
