//! Canvas → PipelineGraph (the IR) → ExecutionPlan (jobs) → Nextflow projects.
//!
//! ```text
//! library::load_library   nodes/ on disk → SpecRegistry
//! Canvas::from_json        browser JSON → Canvas
//! validate::validate       Canvas + SpecRegistry → PipelineGraph
//! PipelineGraph::resolve_reads  settle reads that may be paired or not (launch)
//! ExecutionPlan::build     PipelineGraph → jobs (segments, analysis nodes)
//! ExecutionPlan::interface each job's inputs and outputs (job.json)
//! ExecutionPlan::nextflow_project  one segment → main.nf + config + modules
//! export::export_files     every job's project + README (export as Nextflow)
//! ```

pub mod canvas;
pub mod codegen;
pub mod execution_plan;
pub mod export;
pub mod job_interface;
pub mod library;
pub mod params;
pub mod pipeline_graph;
pub mod resolve;
pub mod spec;
pub mod types;
pub mod validate;
