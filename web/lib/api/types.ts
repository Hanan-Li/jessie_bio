/**
 * The API's request and response shapes, by the names the app uses.
 *
 * Every type here comes from `schema.d.ts`, which `npm run generate`
 * writes from the API's OpenAPI description (`crates/api/openapi.json`,
 * itself derived from the Rust structs). Nothing is typed by hand: when a
 * Rust struct changes, the description changes, the generated file
 * changes, and `npm run typecheck` points at every use that no longer
 * fits. Field names match the JSON exactly, so they stay snake_case.
 */
import type { components } from "./schema";

type Schemas = components["schemas"];

// ---------------------------------------------------------------------------
// Pipelines and the builder (crates/api/src/node_specs.rs, pipelines.rs)

/** `GET /api/pipelines`: a row of the list. */
export type PipelineSummary = Schemas["PipelineSummary"];
export type PipelineList = Schemas["PipelineList"];

/** What a port carries: a `format` and its qualifiers (`paired`, …). */
export type SemanticType = Schemas["SemanticType"];
export type Cardinality = Schemas["Cardinality"];

/** A spec's port: name, type and cardinality. */
export type Port = Schemas["SpecPort"];
/** One input port of one spec version. */
export type SpecPortRef = Schemas["SpecPortRef"];
/** An output port, with every input in the library it can feed. */
export type OutputPort = Schemas["SpecOutputPort"];
/** One of a spec's settings: a union on `type` (integer, number, boolean, choice, text). */
export type SpecParam = Schemas["SpecParam"];

/** `GET /api/node-specs`: a palette entry. */
export type NodeSpec = Schemas["SpecView"];
export type NodeSpecList = Schemas["SpecList"];

/** A port on the canvas: a node id and one of its spec's port names. */
export type PortRef = Schemas["CanvasPortRef"];

/** The compiler's input (`compiler::canvas::Canvas`): no positions. */
export type Canvas = Schemas["Canvas"];

export type Position = Schemas["Position"];
/** Where each node is drawn, kept beside the canvas (docs/UX.md §7 D1). */
export type Layout = Record<string, Position>;

/** `GET /api/pipelines/{id}`. Versions newest first. */
export type PipelineView = Schemas["PipelineView"];

/** `GET /api/pipeline-versions/{id}`. */
export type PipelineVersionView = Schemas["PipelineVersionView"];
/** What a launch must supply for one unconnected input port. */
export type RunInput = Schemas["RunInputView"];

/** `GET /api/templates`: pipelines to start from (docs/design/quantification.md §7). */
export type Template = Schemas["Template"];
export type TemplateList = Schemas["TemplateList"];

/** `POST /api/pipelines`. */
export type CreatePipeline = Schemas["CreatePipeline"];
export type PipelineCreated = Schemas["PipelineCreated"];

/** One entry of a `422 invalid_pipeline`'s `details`: the problem and a `message`. */
export type ValidationProblem = Schemas["ValidationError"] & { message: string };

// ---------------------------------------------------------------------------
// Datasets and compute (crates/api/src/datasets.rs, compute.rs)

/** Where a dataset's files are: an agent's disk, in one environment. */
export type DatasetLocation = Schemas["LocationView"];
/** `GET /api/datasets`: a row of the list. */
export type DatasetSummary = Schemas["DatasetSummary"];
export type DatasetList = Schemas["DatasetList"];

/** A file of a sample, as registered: where it is on the agent's disk. */
export type DatasetFile = Schemas["DatasetFileView"];
/** A run that used the dataset, and as which run input. */
export type DatasetRunUse = Schemas["RunUse"];
/** `GET /api/datasets/{id}`. Runs newest first. */
export type DatasetView = Schemas["DatasetView"];

/** `POST /api/datasets` and `POST /api/datasets/check`. */
export type NewDataset = Schemas["NewDataset"];
export type NewSample = Schemas["NewSample"];
export type DatasetCreated = Schemas["DatasetCreated"];
/** `POST /api/datasets/check`: errors stop create; warnings don't. */
export type DatasetCheck = Schemas["DatasetCheck"];

// ---------------------------------------------------------------------------
// Inventory requests (crates/api/src/inventory.rs, docs/design/samplesheets.md §3)

export type InventoryKind = Schemas["InventoryKind"];
export type InventoryState = Schemas["InventoryState"];
/** `POST /api/inventories`. */
export type NewInventory = Schemas["NewInventory"];
export type InventoryCreated = Schemas["InventoryCreated"];
/** `GET /api/inventories/{id}`: a browse's `listing` or a scan's `scan` once done. */
export type InventoryView = Schemas["InventoryView"];
export type Listing = Schemas["ListingView"];
/** A FileRecord a scan found: what a dataset made in the builder points at. */
export type ScannedFile = Schemas["ScannedFileView"];
/** Samples suggested from file names, where the grid starts. */
export type ProposedSamples = Schemas["ProposedView"];

/** `online`: polled in the last minute or running a job (decided by the server). */
export type AgentStatus = Schemas["AgentStatus"];
export type AgentView = Schemas["AgentView"];
/** `GET /api/compute-envs`: an environment and its agents. */
export type ComputeEnvView = Schemas["ComputeEnvView"];
export type ComputeEnvList = Schemas["ComputeEnvList"];

// ---------------------------------------------------------------------------
// Runs (crates/api/src/runs.rs, runs/list.rs)

/** `POST /api/runs`. `inputs`: run input name → dataset id. */
export type LaunchRequest = Schemas["LaunchRequest"];
export type Launched = Schemas["Launched"];
/** One entry of a `422 invalid_launch`'s `details`: the problem and a `message`. */
export type LaunchProblemDetail = Schemas["LaunchProblem"] & { message: string };

export type RunState = Schemas["RunState"];
export type JobState = Schemas["JobState"];
/** Nextflow's final status for a task; `other` for anything newer. */
export type TaskStatus = Schemas["TaskStatus"];

/** Steps by state, summed from the jobs that run them. */
export type StepCounts = Schemas["StepCounts"];
/** `GET /api/runs`: a row of the runs list. */
export type RunSummary = Schemas["RunSummary"];
export type RunList = Schemas["RunList"];

export type TaskView = Schemas["TaskView"];
export type OutputView = Schemas["OutputView"];
export type JobView = Schemas["JobView"];
/** A report or log a job's agent uploaded (docs/design/reports.md). */
export type RunFileView = Schemas["RunFileView"];
/** `POST /api/run-files/{id}/link`: a short-lived link that needs no token. */
export type RunFileLink = Schemas["Link"];
/** `GET /api/runs/{id}`. */
export type RunView = Schemas["RunView"];

/** Every error response: `{ error: { code, message, details } }`. */
export type ErrorBody = Schemas["ErrorBody"];
