/**
 * The API's response shapes, hand-written from the Rust structs until
 * OpenAPI generates them (docs/UX.md §8 step 10). Field names match the
 * JSON exactly, so they stay snake_case.
 */

/** `GET /api/pipelines` (crates/api/src/pipelines.rs `PipelineSummary`). */
export type PipelineSummary = {
  id: string;
  name: string;
  latest_version: number;
  latest_version_id: string;
  /** RFC 3339, UTC: when the latest version was saved. */
  updated_at: string;
};

export type PipelineList = {
  pipelines: PipelineSummary[];
};

// ---------------------------------------------------------------------------
// The builder (crates/api/src/node_specs.rs, pipelines.rs)

/** What a port carries (`protocol::types::SemanticType`). */
export type SemanticType = {
  format: string;
  paired?: boolean;
  sorted?: boolean;
  indexed?: boolean;
};

export type Cardinality = "per_sample" | "per_dataset";

export type Port = {
  name: string;
  type: SemanticType;
  cardinality: Cardinality;
};

/** One input port of one spec version. */
export type SpecPortRef = { spec: string; version: string; port: string };

export type OutputPort = Port & {
  /** Every input in the library this output can feed (the compiler's rules). */
  connects_to: SpecPortRef[];
};

/** `GET /api/node-specs`: a palette entry. */
export type NodeSpec = {
  id: string;
  version: string;
  class: "batch" | "analysis";
  inputs: Port[];
  outputs: OutputPort[];
};

export type NodeSpecList = { specs: NodeSpec[] };

/** A port on the canvas: a node id and one of its spec's port names. */
export type PortRef = { node: string; port: string };

/** The compiler's input (`compiler::canvas::Canvas`): no positions. */
export type Canvas = {
  nodes: { id: string; spec: string; version: string; params?: Record<string, unknown> }[];
  edges: { from: PortRef; to: PortRef }[];
};

export type Position = { x: number; y: number };

/** Where each node is drawn, kept beside the canvas (docs/UX.md §7 D1). */
export type Layout = Record<string, Position>;

/** `GET /api/pipelines/{id}`. */
export type PipelineView = {
  id: string;
  name: string;
  created_at: string;
  /** Newest first. */
  versions: { id: string; version: number; created_at: string }[];
};

/** `GET /api/pipeline-versions/{id}`. */
export type PipelineVersionView = {
  id: string;
  pipeline_id: string;
  pipeline_name: string;
  version: number;
  created_at: string;
  canvas: Canvas;
  layout: Layout | null;
  run_inputs: (Port & { node: string; port: string })[];
};

// ---------------------------------------------------------------------------
// Launch (crates/api/src/datasets.rs, compute.rs, runs.rs)

/** Where a dataset's files are: an agent's disk, in one environment. */
export type DatasetLocation = {
  agent_id: string;
  agent_name: string;
  compute_env: string;
};

/** `GET /api/datasets`: a row of the list. */
export type DatasetSummary = {
  id: string;
  name: string;
  location: DatasetLocation;
  samples: number;
  files: number;
  /** Bytes. */
  total_size: number;
  created_at: string;
};

export type DatasetList = { datasets: DatasetSummary[] };

/** `online`: polled in the last minute or running a job (decided by the server). */
export type AgentStatus = "online" | "offline" | "never_connected";

export type AgentView = {
  id: string;
  name: string;
  agent_version: string | null;
  last_seen_at: string | null;
  status: AgentStatus;
  current_jobs: { job_id: string; run_id: string }[];
};

/** `GET /api/compute-envs`: an environment and its agents. */
export type ComputeEnvView = {
  id: string;
  nextflow_version: string;
  time_limit_secs: number | null;
  created_at: string;
  agents: AgentView[];
};

export type ComputeEnvList = { compute_envs: ComputeEnvView[] };

/** `POST /api/runs`. `inputs`: run input name → dataset id. */
export type LaunchRequest = {
  pipeline_version_id: string;
  compute_env: string;
  inputs: Record<string, string>;
};

export type Launched = { run_id: string };

/**
 * One entry of a `422 invalid_launch`'s `details`: a `code`, the fields
 * that code carries (most name an `input`), and a `message`.
 */
export type LaunchProblemDetail = {
  code: string;
  message: string;
  input?: string;
  [field: string]: unknown;
};
