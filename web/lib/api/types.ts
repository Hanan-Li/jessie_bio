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
