//! Node specifications: the curated definition behind each palette entry (docs/design/compiler.md §3).
//!
//! The canvas only says "use fastqc 0.1.0"; the spec says what that node's
//! ports and parameters are and how it executes. Resource hints arrive once
//! codegen needs them.

use std::collections::BTreeMap;

use protocol::digest::Digest;
use serde::{Deserialize, Serialize};

use crate::library::LibraryNode;
use crate::params::ParamSpec;
use crate::types::{Cardinality, SemanticType};

/// How a node executes (DESIGN.md §5.1), with what each class needs to run.
///
/// In JSON: `{"class": "batch", "module": {...}}` or
/// `{"class": "analysis", "container": "..."}`. A batch node without a module
/// cannot be represented.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "class", rename_all = "snake_case", deny_unknown_fields)]
pub enum Execution {
    /// Compiled into a Nextflow segment.
    Batch { module: NextflowModule },
    /// Run directly in a container by the agent, bypassing Nextflow.
    Analysis { container: String },
    /// Not run at all: a Reference step, whose outputs are files from the
    /// curated genome list it carries (docs/design/quantification.md §2).
    /// Its `genome` parameter picks the entry; the API resolves the files
    /// to download URLs at launch, and the agent fetches them.
    Reference {
        genomes: BTreeMap<String, GenomeEntry>,
    },
}

/// One genome in a Reference step's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GenomeEntry {
    /// What a scientist reads: "Human GRCh38 (Ensembl 113)".
    pub label: String,
    /// One file per output port, keyed by port name.
    pub files: BTreeMap<String, RemoteFile>,
}

/// A file to download, and what it must be when it arrives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RemoteFile {
    /// An `https://` URL (the loader checks).
    pub url: String,
    pub digest: Digest,
    pub size: u64,
}

/// The Nextflow process behind a batch node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NextflowModule {
    /// The process name declared in the module, e.g. `FASTQC`.
    pub process: String,
    /// The module file, relative to the node's directory, e.g. `main.nf`.
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortSpec {
    pub name: String,
    // `type` is a Rust keyword, so the field is `ty` and serde renames it.
    #[serde(rename = "type")]
    pub ty: SemanticType,
    pub cardinality: Cardinality,
    /// An input that accepts any number of edges, all gathered into one
    /// list, like MultiQC collecting every tool's QC
    /// (docs/design/quantification.md §4). Only on per-dataset inputs.
    /// Left out of the JSON when false, so older specs hash as before.
    #[serde(default, skip_serializing_if = "is_false")]
    pub many: bool,
    /// On an output whose type is FASTQ that takes either: the input whose
    /// pairedness it carries on, like fastp's trimmed reads, which are
    /// paired exactly when the reads in were (docs/design/samplesheets.md
    /// §7). Left out of the JSON when absent, so older specs hash as
    /// before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
}

/// For `skip_serializing_if`, which takes a function of `&T`.
fn is_false(value: &bool) -> bool {
    !*value
}

/// `PartialEq` but not `Eq`: a parameter can hold an `f64` (see
/// [`crate::params::ParamKind`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSpec {
    pub id: String,
    pub version: String,
    pub execution: Execution,
    pub inputs: Vec<PortSpec>,
    pub outputs: Vec<PortSpec>,
    /// In the order the inspector shows them and `ext.args` lists them.
    /// Left out of the JSON when empty, so specs published before
    /// parameters existed serialize, and so hash, exactly as they did
    /// (the API refuses a published version whose digest changes).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<ParamSpec>,
}

impl NodeSpec {
    pub fn is_analysis(&self) -> bool {
        matches!(self.execution, Execution::Analysis { .. })
    }

    /// A Reference step: part of the canvas, but never part of a job.
    pub fn is_reference(&self) -> bool {
        matches!(self.execution, Execution::Reference { .. })
    }

    pub fn input(&self, name: &str) -> Option<&PortSpec> {
        self.inputs.iter().find(|port| port.name == name)
    }

    pub fn output(&self, name: &str) -> Option<&PortSpec> {
        self.outputs.iter().find(|port| port.name == name)
    }

    pub fn param(&self, name: &str) -> Option<&ParamSpec> {
        self.params.iter().find(|param| param.name == name)
    }
}

/// All node specs the compiler knows about, looked up by (id, version),
/// plus the Nextflow module source of each batch node, which codegen copies
/// into generated projects.
#[derive(Debug, Clone, Default)]
pub struct SpecRegistry {
    specs: BTreeMap<(String, String), NodeSpec>,
    module_sources: BTreeMap<(String, String), String>,
}

impl SpecRegistry {
    /// Specs only: enough to validate and plan, not to generate code.
    pub fn new(specs: Vec<NodeSpec>) -> SpecRegistry {
        let mut registry = SpecRegistry::default();
        for spec in specs {
            registry
                .specs
                .insert((spec.id.clone(), spec.version.clone()), spec);
        }
        registry
    }

    /// Specs and module sources, as loaded from the node library.
    pub fn from_library(nodes: Vec<LibraryNode>) -> SpecRegistry {
        let mut registry = SpecRegistry::default();
        for node in nodes {
            let key = (node.spec.id.clone(), node.spec.version.clone());
            if let Some(source) = node.module_source {
                registry.module_sources.insert(key.clone(), source);
            }
            registry.specs.insert(key, node.spec);
        }
        registry
    }

    /// Register a module's source by hand (tests with made-up nodes).
    pub fn add_module_source(&mut self, id: &str, version: &str, source: &str) {
        self.module_sources
            .insert((id.to_string(), version.to_string()), source.to_string());
    }

    pub fn get(&self, id: &str, version: &str) -> Option<&NodeSpec> {
        self.specs.get(&(id.to_string(), version.to_string()))
    }

    /// Every spec, ordered by id and then version (the map's key order).
    ///
    /// `impl Iterator<...>` says "some iterator over `&NodeSpec`" without
    /// naming its type (here `btree_map::Values<...>`), so callers can't
    /// depend on how the registry stores specs. The references borrow from
    /// `self`, so they can't outlive the registry.
    pub fn specs(&self) -> impl Iterator<Item = &NodeSpec> {
        self.specs.values()
    }

    pub fn module_source(&self, id: &str, version: &str) -> Option<&str> {
        self.module_sources
            .get(&(id.to_string(), version.to_string()))
            .map(String::as_str)
    }
}

/// Registry with the repo's real node library (`nodes/`), shared by tests.
#[cfg(test)]
pub(crate) fn test_registry() -> SpecRegistry {
    let nodes = crate::library::load_library(&crate::library::repo_library_dir()).unwrap();
    SpecRegistry::from_library(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_looks_up_by_id_and_version() {
        let registry = test_registry();
        assert!(registry.get("fastqc", "0.1.0").is_some());
        assert!(registry.get("fastqc", "9.9.9").is_none());
        assert!(registry.get("nope", "0.1.0").is_none());
    }

    #[test]
    fn finds_ports_by_name() {
        let registry = test_registry();
        let multiqc = registry.get("multiqc", "0.1.0").unwrap();
        assert_eq!(
            multiqc.input("multiqc_files").unwrap().ty,
            SemanticType::QcReport
        );
        assert!(
            multiqc.input("report").is_none(),
            "report is an output, not an input"
        );
        assert!(multiqc.output("report").is_some());
    }

    #[test]
    fn parses_fastqc_spec() {
        let json = r#"{
            "id": "fastqc",
            "version": "0.1.0",
            "execution": {"class": "batch", "module": {"process": "FASTQC", "file": "main.nf"}},
            "inputs": [
                {"name": "reads", "type": {"format": "fastq", "paired": true}, "cardinality": "per_sample"}
            ],
            "outputs": [
                {"name": "zip", "type": {"format": "qc_report"}, "cardinality": "per_sample"}
            ]
        }"#;

        let spec: NodeSpec = serde_json::from_str(json).unwrap();

        assert!(!spec.is_analysis());
        assert_eq!(
            spec.execution,
            Execution::Batch {
                module: NextflowModule {
                    process: "FASTQC".to_string(),
                    file: "main.nf".to_string(),
                }
            }
        );
        assert_eq!(
            spec.inputs[0].ty,
            SemanticType::Fastq { paired: Some(true) }
        );
        assert_eq!(spec.outputs[0].cardinality, Cardinality::PerSample);
    }

    #[test]
    fn batch_node_requires_a_module() {
        let json = r#"{
            "id": "broken",
            "version": "0.1.0",
            "execution": {"class": "batch"},
            "inputs": [],
            "outputs": []
        }"#;
        assert!(serde_json::from_str::<NodeSpec>(json).is_err());
    }
}
