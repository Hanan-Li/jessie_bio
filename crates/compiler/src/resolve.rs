//! Settling reads that may be paired or single-end (docs/design/samplesheets.md §7).
//!
//! A step can take FASTQ "either way" (`paired: None` on its input) and
//! pass the same kind on (`follows` on an output). Which kind a run gets is
//! only known from its datasets, so the compiler settles these types in two
//! places:
//!
//! - at validation, with no datasets: whatever a step that is already
//!   paired or single-end pins down (fastp 0.1.0's paired output feeding a
//!   step that takes either);
//! - at launch, with each run input's pairedness from its dataset.
//!
//! Settling walks the graph in topological order, so every producer is
//! settled before its consumers, writes the concrete type into each graph
//! node's copy of its spec, and checks every edge again with the concrete
//! types. After launch, job interfaces and generated code only ever see
//! `Fastq { paired: Some(..) }`.

use std::collections::BTreeMap;

use petgraph::Direction::Incoming;
use petgraph::algo::toposort;
use petgraph::stable_graph::StableDiGraph;
use petgraph::visit::{EdgeRef, IntoEdgeReferences};
use protocol::job::data_name;

use crate::pipeline_graph::{GraphEdge, GraphNode, PipelineGraph};
use crate::types::{SemanticType, can_connect};
use crate::validate::ValidationError;

/// Run input (`fastp_1__reads`) → whether the dataset given for it holds
/// paired reads.
pub type ReadsIn = BTreeMap<String, bool>;

impl PipelineGraph {
    /// This pipeline with every open FASTQ type that `reads` (and the steps
    /// around it) decide made concrete, or the edges that turn out wrong:
    /// single-end reads reaching a step that only takes pairs, say.
    ///
    /// `self` (not `&self`): the graph is consumed and handed back changed,
    /// so no caller can keep using the unsettled one by mistake.
    pub fn resolve_reads(self, reads: &ReadsIn) -> Result<PipelineGraph, Vec<ValidationError>> {
        let mut graph = self.into_graph();
        let errors = settle(&mut graph, reads);
        if errors.is_empty() {
            Ok(PipelineGraph::new(graph))
        } else {
            Err(errors)
        }
    }
}

/// Settle what `reads` decides, in place, and return every edge whose
/// concrete types don't fit. The graph must be acyclic (validation checks
/// that first); a graph with a cycle is left as it is.
pub(crate) fn settle(
    graph: &mut StableDiGraph<GraphNode, GraphEdge>,
    reads: &ReadsIn,
) -> Vec<ValidationError> {
    let Ok(order) = toposort(&*graph, None) else {
        return Vec::new();
    };

    for node in order {
        // 1. Each open input takes the pairedness of what feeds it: the
        //    producer's output (settled already: producers come first in
        //    topological order) or the run's dataset.
        let mut settled: Vec<(usize, bool)> = Vec::new();
        for (position, port) in graph[node].spec.inputs.iter().enumerate() {
            if port.ty != (SemanticType::Fastq { paired: None }) {
                continue;
            }
            // The loader refuses open `many` inputs, so at most one edge.
            let feed = graph
                .edges_directed(node, Incoming)
                .find(|edge| edge.weight().to_port == port.name);
            let paired = match feed {
                Some(edge) => {
                    let producer = &graph[edge.source()];
                    match producer
                        .spec
                        .output(&edge.weight().from_port)
                        .map(|o| &o.ty)
                    {
                        Some(SemanticType::Fastq { paired }) => *paired,
                        _ => None,
                    }
                }
                None => reads.get(&data_name(&graph[node].id, &port.name)).copied(),
            };
            if let Some(paired) = paired {
                settled.push((position, paired));
            }
        }
        // Mutating happens after the loop above: while it iterates over
        // `graph[node].spec.inputs` it holds a shared borrow of the graph,
        // and Rust allows no `&mut` alongside a `&`.
        let spec = &mut graph[node].spec;
        for (position, paired) in settled {
            spec.inputs[position].ty = SemanticType::Fastq {
                paired: Some(paired),
            };
        }

        // 2. Each output that follows an input carries its type on.
        //    Cloning the inputs first keeps this a plain read of one field
        //    while the outputs are written.
        let inputs = spec.inputs.clone();
        for output in &mut spec.outputs {
            let Some(followed) = &output.follows else {
                continue;
            };
            if let Some(input) = inputs.iter().find(|input| &input.name == followed) {
                output.ty = input.ty.clone();
            }
        }
    }

    // 3. Every edge again, with the settled types.
    let mut errors = Vec::new();
    // `&*graph`: reborrow the `&mut` as a shared `&` for this read-only loop.
    let graph = &*graph;
    for edge in graph.edge_references() {
        let (from, to) = (&graph[edge.source()], &graph[edge.target()]);
        let weight = edge.weight();
        let (Some(output), Some(input)) = (
            from.spec.output(&weight.from_port),
            to.spec.input(&weight.to_port),
        ) else {
            continue;
        };
        if !can_connect(&output.ty, &input.ty) {
            errors.push(ValidationError::TypeMismatch {
                from: format!("{}.{}", from.id, weight.from_port),
                to: format!("{}.{}", to.id, weight.to_port),
                output: output.ty.clone(),
                input: input.ty.clone(),
            });
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::canvas::Canvas;
    use crate::spec::{NodeSpec, SpecRegistry};
    use crate::validate::validate;

    fn fastq(paired: Option<bool>) -> serde_json::Value {
        match paired {
            Some(paired) => json!({ "format": "fastq", "paired": paired }),
            None => json!({ "format": "fastq" }),
        }
    }

    /// A step with one reads input and, when `passes_on`, a reads output
    /// that follows it (fastp 0.2.0's shape).
    fn step(id: &str, paired: Option<bool>, passes_on: bool) -> NodeSpec {
        let mut outputs = vec![json!({ "name": "qc", "type": { "format": "qc_report" },
            "cardinality": "per_sample" })];
        if passes_on {
            let mut reads =
                json!({ "name": "reads", "type": fastq(paired), "cardinality": "per_sample" });
            if paired.is_none() {
                reads["follows"] = "reads".into();
            }
            outputs.push(reads);
        }
        serde_json::from_value(json!({
            "id": id,
            "version": "1.0.0",
            "execution": { "class": "batch", "module": { "process": "TOOL", "file": "main.nf" } },
            "inputs": [{ "name": "reads", "type": fastq(paired), "cardinality": "per_sample" }],
            "outputs": outputs,
        }))
        .unwrap()
    }

    fn registry() -> SpecRegistry {
        SpecRegistry::new(vec![
            step("trim", None, true),
            step("trim_paired", Some(true), true),
            step("check", None, false),
            step("check_paired", Some(true), false),
        ])
    }

    /// `first → second`, each step's id being its spec.
    fn chain(first: &str, second: &str) -> PipelineGraph {
        let canvas = json!({
            "nodes": [
                { "id": "a", "spec": first, "version": "1.0.0" },
                { "id": "b", "spec": second, "version": "1.0.0" },
            ],
            "edges": [{ "from": { "node": "a", "port": "reads" }, "to": { "node": "b", "port": "reads" } }],
        });
        validate(
            &Canvas::from_json(&canvas.to_string()).unwrap(),
            &registry(),
        )
        .unwrap()
    }

    fn type_of(pipeline: &PipelineGraph, node: &str, input: bool) -> SemanticType {
        let index = pipeline.index_of(node).unwrap();
        let spec = &pipeline.graph()[index].spec;
        let ports = if input { &spec.inputs } else { &spec.outputs };
        ports
            .iter()
            .find(|port| port.name == "reads")
            .unwrap()
            .ty
            .clone()
    }

    fn reads(paired: bool) -> ReadsIn {
        BTreeMap::from([("a__reads".to_string(), paired)])
    }

    #[test]
    fn a_dataset_settles_every_step_downstream() {
        for paired in [true, false] {
            let pipeline = chain("trim", "check")
                .resolve_reads(&reads(paired))
                .unwrap();
            let settled = SemanticType::Fastq {
                paired: Some(paired),
            };
            assert_eq!(type_of(&pipeline, "a", true), settled);
            assert_eq!(type_of(&pipeline, "a", false), settled);
            assert_eq!(type_of(&pipeline, "b", true), settled);
        }
    }

    #[test]
    fn without_datasets_open_types_stay_open() {
        let pipeline = chain("trim", "check")
            .resolve_reads(&ReadsIn::new())
            .unwrap();
        assert_eq!(
            type_of(&pipeline, "b", true),
            SemanticType::Fastq { paired: None }
        );
    }

    #[test]
    fn a_paired_step_settles_what_follows_it_at_validation() {
        // No dataset needed: trim_paired only ever gives pairs.
        let pipeline = chain("trim_paired", "check");
        assert_eq!(
            type_of(&pipeline, "b", true),
            SemanticType::Fastq { paired: Some(true) }
        );
    }

    #[test]
    fn single_end_reads_cannot_reach_a_step_that_needs_pairs() {
        // Fine while the reads are unknown, wrong once they are single-end.
        let pipeline = chain("trim", "check_paired");
        assert!(pipeline.clone().resolve_reads(&reads(true)).is_ok());
        let errors = pipeline.resolve_reads(&reads(false)).unwrap_err();
        assert_eq!(
            errors,
            vec![ValidationError::TypeMismatch {
                from: "a.reads".to_string(),
                to: "b.reads".to_string(),
                output: SemanticType::Fastq {
                    paired: Some(false)
                },
                input: SemanticType::Fastq { paired: Some(true) },
            }]
        );
    }
}
