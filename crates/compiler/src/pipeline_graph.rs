//! `PipelineGraph`: a canvas that has passed validation.
//!
//! This is the compiler's intermediate representation (IR). Later stages
//! (segmentation, codegen) take a `PipelineGraph`, never a raw `Canvas`, so
//! they can rely on every spec and port existing, every edge being
//! type-correct and the graph having no cycles.
//!
//! The only way to get one is `validate::validate`: the graph field is
//! private and the constructor is `pub(crate)`, so code outside this crate
//! cannot build an unchecked `PipelineGraph`.

use petgraph::stable_graph::{NodeIndex, StableDiGraph};

use std::collections::BTreeMap;

use protocol::job::data_name;

use crate::params::ParamValue;
use crate::spec::{Execution, NodeSpec, RemoteFile};
use crate::types::Cardinality;

#[derive(Debug, Clone)]
pub struct PipelineGraph {
    // StableDiGraph rather than DiGraph: removing a node from a DiGraph moves
    // the last node into its slot, silently changing that node's index.
    // Cache pruning removes nodes, so indices must stay put.
    graph: StableDiGraph<GraphNode, GraphEdge>,
}

impl PipelineGraph {
    /// Only validation may call this: it is what upholds the guarantees above.
    pub(crate) fn new(graph: StableDiGraph<GraphNode, GraphEdge>) -> PipelineGraph {
        PipelineGraph { graph }
    }

    /// Take the graph back out, for this crate's own passes that change it
    /// and then rebuild a `PipelineGraph` (settling reads, `resolve.rs`).
    pub(crate) fn into_graph(self) -> StableDiGraph<GraphNode, GraphEdge> {
        self.graph
    }

    /// Read-only access to the graph. A shared reference (`&`) lets callers
    /// run any petgraph query but never add or remove nodes or edges.
    pub fn graph(&self) -> &StableDiGraph<GraphNode, GraphEdge> {
        &self.graph
    }

    /// The file behind each Reference step's output, for the genome the
    /// step's `genome` setting picks, keyed by data name
    /// (`reference_1__transcriptome`): what the API hands the agent to
    /// download (docs/design/quantification.md §2). Every output is listed,
    /// connected or not; callers look up the run inputs they need.
    pub fn reference_files(&self) -> BTreeMap<String, RemoteFile> {
        let mut files = BTreeMap::new();
        for node in self.graph.node_weights() {
            let Execution::Reference { genomes } = &node.spec.execution else {
                continue;
            };
            // The loader guarantees one choice parameter, `genome`, whose
            // values are exactly the genomes, and a file per output;
            // validation checked the canvas's value against the choices.
            let Some(ParamValue::Text(genome)) = node
                .params
                .iter()
                .find(|setting| setting.name == "genome")
                .map(|setting| &setting.value)
            else {
                continue;
            };
            let Some(entry) = genomes.get(genome) else {
                continue;
            };
            for (port, file) in &entry.files {
                files.insert(data_name(&node.id, port), file.clone());
            }
        }
        files
    }

    /// Find a node's graph index by its canvas id.
    pub fn index_of(&self, id: &str) -> Option<NodeIndex> {
        self.graph
            .node_indices()
            .find(|&index| self.graph[index].id == id)
    }
}

/// A canvas node joined with its spec.
#[derive(Debug, Clone)]
pub struct GraphNode {
    pub id: String,
    pub spec: NodeSpec,
    /// Every parameter the spec declares, in spec order, with the
    /// canvas's value or the default: what codegen writes into `ext.args`.
    pub params: Vec<Setting>,
}

/// One resolved parameter of a node.
#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    pub name: String,
    pub value: ParamValue,
}

impl GraphNode {
    /// The node's `ext.args`: each setting's words, in spec order, or
    /// `None` when no setting adds any.
    pub fn ext_args(&self) -> Option<String> {
        let words: Vec<String> = self
            .params
            .iter()
            .filter_map(|setting| {
                let spec = self.spec.param(&setting.name)?;
                spec.arg_words(&setting.value)
            })
            .collect();
        (!words.is_empty()).then(|| words.join(" "))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphEdge {
    pub from_port: String,
    pub to_port: String,
    pub wiring: Wiring,
}

/// How items flow along an edge, decided by the cardinality at each end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wiring {
    /// Same cardinality on both ends: items pass through one to one.
    Direct,
    /// Per-sample into per-dataset: collect every sample's item into one list.
    /// Codegen emits `.collect()`.
    Gather,
    /// Per-dataset into per-sample: every sample receives the same item.
    Broadcast,
}

impl Wiring {
    pub fn between(output: Cardinality, input: Cardinality) -> Wiring {
        match (output, input) {
            (Cardinality::PerSample, Cardinality::PerDataset) => Wiring::Gather,
            (Cardinality::PerDataset, Cardinality::PerSample) => Wiring::Broadcast,
            (Cardinality::PerSample, Cardinality::PerSample)
            | (Cardinality::PerDataset, Cardinality::PerDataset) => Wiring::Direct,
        }
    }
}
