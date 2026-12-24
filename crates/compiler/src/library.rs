//! Loading the node library from disk: `nodes/<id>/<version>/` (docs/design/compiler.md §3).
//!
//! This is the only file I/O in the compiler crate. It runs once, up front;
//! validation, segmentation and codegen take what it loaded and stay pure.

use std::fs;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, bail, ensure};

use std::collections::BTreeMap;

use crate::params::ParamKind;
use crate::spec::{Execution, GenomeEntry, NodeSpec};
use crate::types::{Cardinality, SemanticType};

/// One node version from the library: its spec, the directory holding its
/// files, and (for batch nodes) the Nextflow module's source text, which
/// codegen copies into each generated project.
#[derive(Debug, Clone)]
pub struct LibraryNode {
    pub spec: NodeSpec,
    pub dir: PathBuf,
    pub module_source: Option<String>,
}

/// Load every node version under `root`, sorted by id then version.
///
/// Each one is checked on the way in: the spec parses, its id and version
/// match its directory, and a batch node's module file exists and declares
/// the process the spec names.
pub fn load_library(root: &Path) -> anyhow::Result<Vec<LibraryNode>> {
    let mut nodes = Vec::new();
    for id_dir in subdirectories(root)? {
        for version_dir in subdirectories(&id_dir)? {
            let node = load_node(&version_dir)
                .with_context(|| format!("loading node {}", version_dir.display()))?;
            nodes.push(node);
        }
    }
    Ok(nodes)
}

fn load_node(dir: &Path) -> anyhow::Result<LibraryNode> {
    let spec_path = dir.join("spec.json");
    let text = fs::read_to_string(&spec_path)
        .with_context(|| format!("reading {}", spec_path.display()))?;
    let spec: NodeSpec = serde_json::from_str(&text).context("spec.json is malformed")?;

    let version = name_of(dir)?;
    let id = name_of(dir.parent().context("node directory has no parent")?)?;
    ensure!(
        spec.id == id && spec.version == version,
        "spec says {} {}, but it lives in {id}/{version}/",
        spec.id,
        spec.version
    );
    // Readers of other programs' documents map formats they don't know to
    // `Unknown`; in a curated spec that can only be a typo.
    for port in spec.inputs.iter().chain(&spec.outputs) {
        ensure!(
            port.ty != SemanticType::Unknown,
            "port `{}` has a format this compiler doesn't know",
            port.name
        );
    }
    // `many` gathers every feeding edge into one list, which only means
    // something for a per-dataset input (docs/design/quantification.md §4).
    for port in &spec.outputs {
        ensure!(
            !port.many,
            "output `{}` can't be `many`; only inputs can",
            port.name
        );
    }
    for port in &spec.inputs {
        ensure!(
            !port.many || port.cardinality == Cardinality::PerDataset,
            "input `{}` is `many`, so it must be per-dataset",
            port.name
        );
    }

    check_either_reads(&spec)?;

    if let Execution::Reference { genomes } = &spec.execution {
        check_reference(&spec, genomes)?;
    } else {
        // A batch step passes every parameter to its tool, so each needs
        // the tool's flag.
        for param in &spec.params {
            ensure!(
                param.arg.is_some(),
                "parameter `{}` has no `arg`: the tool's flag it sets",
                param.name
            );
        }
    }

    let mut module_source = None;
    if let Execution::Batch { module } = &spec.execution {
        // Only plain relative paths: a module must live inside its node's
        // directory, never `../elsewhere` or `/etc/...`.
        let relative = Path::new(&module.file);
        let plain = relative
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
        ensure!(
            plain,
            "module file `{}` must be inside the node directory",
            module.file
        );

        let module_path = dir.join(relative);
        let source = fs::read_to_string(&module_path)
            .with_context(|| format!("reading {}", module_path.display()))?;
        let declaration = format!("process {} {{", module.process);
        ensure!(
            source.contains(&declaration),
            "{} does not declare `{declaration}`",
            module.file
        );
        check_container_pinned(&source).with_context(|| format!("in {}", module.file))?;
        module_source = Some(source);
    }

    Ok(LibraryNode {
        spec,
        dir: dir.to_path_buf(),
        module_source,
    })
}

/// A Reference step (docs/design/quantification.md §2): no inputs, one
/// parameter, `genome`, choosing among exactly the step's genomes, and every
/// genome has an `https://` file for every output.
fn check_reference(spec: &NodeSpec, genomes: &BTreeMap<String, GenomeEntry>) -> anyhow::Result<()> {
    ensure!(spec.inputs.is_empty(), "a reference step has no inputs");
    ensure!(
        !genomes.is_empty(),
        "a reference step needs at least one genome"
    );
    let [param] = spec.params.as_slice() else {
        bail!("a reference step has exactly one parameter, `genome`");
    };
    let ParamKind::Choice { choices, .. } = &param.kind else {
        bail!("a reference step's parameter must be a choice");
    };
    ensure!(
        param.name == "genome" && param.arg.is_none(),
        "a reference step's parameter is `genome`, with no `arg`"
    );
    let mut sorted = choices.clone();
    sorted.sort();
    let names: Vec<String> = genomes.keys().cloned().collect();
    ensure!(
        sorted == names,
        "`genome` choices ({}) must be exactly the genomes ({})",
        choices.join(", "),
        names.join(", ")
    );
    for (name, genome) in genomes {
        ensure!(
            !genome.label.trim().is_empty(),
            "genome `{name}` needs a label"
        );
        let ports: Vec<&String> = spec.outputs.iter().map(|port| &port.name).collect();
        let files: Vec<&String> = genome.files.keys().collect();
        let mut wanted = ports.clone();
        wanted.sort();
        ensure!(
            files == wanted,
            "genome `{name}` must have one file per output ({})",
            ports
                .iter()
                .map(|p| p.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        for (port, file) in &genome.files {
            ensure!(
                file.url.starts_with("https://"),
                "genome `{name}`, file `{port}`: only https:// URLs are allowed"
            );
        }
    }
    for port in &spec.outputs {
        ensure!(
            port.cardinality == Cardinality::PerDataset,
            "reference output `{}` must be per-dataset",
            port.name
        );
    }
    Ok(())
}

/// Every `container` line must name its image by digest
/// (`image@sha256:…`), not only by tag: a tag can be moved to another
/// image, and the cache and provenance rely on knowing exactly what ran
/// (DESIGN.md §5.2, docs/design/quantification.md §6).
/// FASTQ that takes either (docs/design/samplesheets.md §7) must be
/// settled once the run's reads are known: an input from whatever feeds
/// it, an output from the input it `follows`. So an open output needs a
/// `follows`, and a `follows` must name an open input of the same
/// cardinality.
fn check_either_reads(spec: &NodeSpec) -> anyhow::Result<()> {
    let either = SemanticType::Fastq { paired: None };
    for port in &spec.inputs {
        ensure!(
            port.follows.is_none(),
            "input `{}` can't have `follows`; only outputs can",
            port.name
        );
        // A `many` input gathers several feeds, which could disagree.
        ensure!(
            !(port.many && port.ty == either),
            "input `{}` is `many`, so it must say whether its reads are paired",
            port.name
        );
    }
    for port in &spec.outputs {
        match &port.follows {
            None => ensure!(
                port.ty != either,
                "output `{}` takes either paired or single-end reads, so it needs `follows`: the input it carries on",
                port.name
            ),
            Some(name) => {
                ensure!(
                    port.ty == either,
                    "output `{}` has `follows`, so its type must be FASTQ without `paired`",
                    port.name
                );
                let input = spec.input(name);
                ensure!(
                    input.is_some_and(
                        |input| input.ty == either && input.cardinality == port.cardinality
                    ),
                    "output `{}` follows `{name}`, which must be an input of FASTQ without `paired` and the same cardinality",
                    port.name
                );
            }
        }
    }
    Ok(())
}

fn check_container_pinned(source: &str) -> anyhow::Result<()> {
    let containers: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("container "))
        .collect();
    ensure!(!containers.is_empty(), "the module has no `container` line");
    for line in containers {
        ensure!(
            line.contains("@sha256:"),
            "`{line}` must pin the image by digest (`image@sha256:…`)"
        );
    }
    Ok(())
}

/// Subdirectories of `dir`, sorted by name so loading order is deterministic.
/// Plain files (like `LICENSE-nf-core-modules`) are skipped.
fn subdirectories(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut dirs = Vec::new();
    for entry in fs::read_dir(dir).with_context(|| format!("listing {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();
    Ok(dirs)
}

/// The last component of a path as UTF-8 text.
fn name_of(path: &Path) -> anyhow::Result<&str> {
    match path.file_name().and_then(|name| name.to_str()) {
        Some(name) => Ok(name),
        None => bail!("{} has no usable name", path.display()),
    }
}

/// The repo's `nodes/` directory, for tests.
#[cfg(test)]
pub(crate) fn repo_library_dir() -> PathBuf {
    // CARGO_MANIFEST_DIR is crates/compiler; the library is at the repo root.
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../nodes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_the_repo_library() {
        let nodes = load_library(&repo_library_dir()).unwrap();
        let ids: Vec<_> = nodes
            .iter()
            .map(|node| format!("{} {}", node.spec.id, node.spec.version))
            .collect();
        assert_eq!(
            ids,
            vec![
                "fastp 0.1.0",
                "fastp 0.2.0",
                "fastp 0.3.0",
                "fastqc 0.1.0",
                "fastqc 0.2.0",
                "fastqc 0.3.0",
                "multiqc 0.1.0",
                "multiqc 0.2.0",
                "multiqc 0.3.0",
                "reference_genome 0.1.0",
                "salmon_index 0.1.0",
                "salmon_quant 0.1.0",
                "salmon_quant 0.2.0",
            ]
        );
    }

    /// A minimal module that passes every check.
    const TOOL_MODULE: &str =
        "process TOOL {\n    container \"example.org/tool:1.0@sha256:0123abcd\"\n}\n";

    /// A one-node library in a temporary directory, deleted when dropped.
    fn library_with(id: &str, version: &str, spec: &str, module: &str) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(id).join(version);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("spec.json"), spec).unwrap();
        fs::write(dir.join("main.nf"), module).unwrap();
        root
    }

    fn batch_spec(id: &str, version: &str, process: &str, file: &str) -> String {
        serde_json::json!({
            "id": id,
            "version": version,
            "execution": { "class": "batch", "module": { "process": process, "file": file } },
            "inputs": [],
            "outputs": [],
        })
        .to_string()
    }

    fn error_of(root: &tempfile::TempDir) -> String {
        format!("{:#}", load_library(root.path()).unwrap_err())
    }

    #[test]
    fn accepts_a_well_formed_node() {
        let spec = batch_spec("tool", "1.0.0", "TOOL", "main.nf");
        let root = library_with("tool", "1.0.0", &spec, TOOL_MODULE);
        assert_eq!(load_library(root.path()).unwrap().len(), 1);
    }

    #[test]
    fn rejects_spec_in_the_wrong_directory() {
        let spec = batch_spec("tool", "2.0.0", "TOOL", "main.nf");
        let root = library_with("tool", "1.0.0", &spec, TOOL_MODULE);
        assert!(error_of(&root).contains("spec says tool 2.0.0"));
    }

    #[test]
    fn rejects_module_missing_the_process() {
        let spec = batch_spec("tool", "1.0.0", "TOOL", "main.nf");
        let root = library_with("tool", "1.0.0", &spec, "process OTHER {\n}\n");
        assert!(error_of(&root).contains("does not declare `process TOOL {`"));
    }

    #[test]
    fn rejects_a_port_with_an_unknown_format() {
        let spec = serde_json::json!({
            "id": "tool",
            "version": "1.0.0",
            "execution": { "class": "batch", "module": { "process": "TOOL", "file": "main.nf" } },
            "inputs": [{ "name": "reads", "type": { "format": "fastqq" }, "cardinality": "per_sample" }],
            "outputs": [],
        })
        .to_string();
        let root = library_with("tool", "1.0.0", &spec, TOOL_MODULE);
        assert!(error_of(&root).contains("port `reads` has a format this compiler doesn't know"));
    }

    #[test]
    fn rejects_module_outside_the_node_directory() {
        let spec = batch_spec("tool", "1.0.0", "TOOL", "../../secrets.nf");
        let root = library_with("tool", "1.0.0", &spec, TOOL_MODULE);
        assert!(error_of(&root).contains("must be inside the node directory"));
    }

    #[test]
    fn rejects_a_container_pinned_only_by_tag() {
        let spec = batch_spec("tool", "1.0.0", "TOOL", "main.nf");
        let module = "process TOOL {\n    container \"example.org/tool:1.0\"\n}\n";
        let root = library_with("tool", "1.0.0", &spec, module);
        assert!(error_of(&root).contains("must pin the image by digest"));
    }

    #[test]
    fn rejects_a_module_without_a_container() {
        let spec = batch_spec("tool", "1.0.0", "TOOL", "main.nf");
        let root = library_with("tool", "1.0.0", &spec, "process TOOL {\n}\n");
        assert!(error_of(&root).contains("no `container` line"));
    }

    fn spec_with_ports(inputs: serde_json::Value, outputs: serde_json::Value) -> String {
        serde_json::json!({
            "id": "tool",
            "version": "1.0.0",
            "execution": { "class": "batch", "module": { "process": "TOOL", "file": "main.nf" } },
            "inputs": inputs,
            "outputs": outputs,
        })
        .to_string()
    }

    #[test]
    fn accepts_a_many_per_dataset_input() {
        let port = serde_json::json!([{ "name": "qc", "type": { "format": "qc_report" },
            "cardinality": "per_dataset", "many": true }]);
        let root = library_with(
            "tool",
            "1.0.0",
            &spec_with_ports(port, serde_json::json!([])),
            TOOL_MODULE,
        );
        let nodes = load_library(root.path()).unwrap();
        assert!(nodes[0].spec.inputs[0].many);
    }

    #[test]
    fn rejects_a_many_per_sample_input() {
        let port = serde_json::json!([{ "name": "qc", "type": { "format": "qc_report" },
            "cardinality": "per_sample", "many": true }]);
        let root = library_with(
            "tool",
            "1.0.0",
            &spec_with_ports(port, serde_json::json!([])),
            TOOL_MODULE,
        );
        assert!(error_of(&root).contains("input `qc` is `many`, so it must be per-dataset"));
    }

    #[test]
    fn rejects_a_many_output() {
        let port = serde_json::json!([{ "name": "qc", "type": { "format": "qc_report" },
            "cardinality": "per_dataset", "many": true }]);
        let root = library_with(
            "tool",
            "1.0.0",
            &spec_with_ports(serde_json::json!([]), port),
            TOOL_MODULE,
        );
        assert!(error_of(&root).contains("output `qc` can't be `many`"));
    }

    // ---- Reads that take either ----

    fn either(name: &str) -> serde_json::Value {
        serde_json::json!({ "name": name, "type": { "format": "fastq" }, "cardinality": "per_sample" })
    }

    fn load_ports(
        inputs: serde_json::Value,
        outputs: serde_json::Value,
    ) -> anyhow::Result<Vec<LibraryNode>> {
        let root = library_with(
            "tool",
            "1.0.0",
            &spec_with_ports(inputs, outputs),
            TOOL_MODULE,
        );
        load_library(root.path())
    }

    #[test]
    fn accepts_an_output_that_follows_an_open_input() {
        let mut output = either("trimmed");
        output["follows"] = "reads".into();
        let nodes = load_ports(
            serde_json::json!([either("reads")]),
            serde_json::json!([output]),
        )
        .unwrap();
        assert_eq!(nodes[0].spec.outputs[0].follows.as_deref(), Some("reads"));
    }

    #[test]
    fn an_open_output_needs_follows() {
        let error = load_ports(
            serde_json::json!([either("reads")]),
            serde_json::json!([either("trimmed")]),
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("output `trimmed` takes either"),
            "{error:#}"
        );
    }

    #[test]
    fn follows_must_name_an_open_input() {
        let mut output = either("trimmed");
        output["follows"] = "nope".into();
        let error = load_ports(
            serde_json::json!([either("reads")]),
            serde_json::json!([output.clone()]),
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("follows `nope`"), "{error:#}");

        // An input that is already paired has nothing to pass on.
        output["follows"] = "reads".into();
        let paired = serde_json::json!({ "name": "reads", "type": { "format": "fastq", "paired": true },
            "cardinality": "per_sample" });
        let error =
            load_ports(serde_json::json!([paired]), serde_json::json!([output])).unwrap_err();
        assert!(
            format!("{error:#}").contains("follows `reads`"),
            "{error:#}"
        );
    }

    #[test]
    fn a_concrete_output_cannot_follow() {
        let output = serde_json::json!({ "name": "trimmed", "type": { "format": "fastq", "paired": true },
            "cardinality": "per_sample", "follows": "reads" });
        let error = load_ports(
            serde_json::json!([either("reads")]),
            serde_json::json!([output]),
        )
        .unwrap_err();
        assert!(
            format!("{error:#}").contains("its type must be FASTQ without `paired`"),
            "{error:#}"
        );
    }

    // ---- Reference steps ----

    fn reference_library(change: impl FnOnce(&mut serde_json::Value)) -> tempfile::TempDir {
        let mut spec = crate::execution_plan::testing::reference_spec_json();
        change(&mut spec);
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("genome_ref/0.1.0");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("spec.json"), spec.to_string()).unwrap();
        root
    }

    #[test]
    fn accepts_a_reference_step_without_a_module() {
        let root = reference_library(|_| {});
        let nodes = load_library(root.path()).unwrap();
        assert!(nodes[0].spec.is_reference());
        assert!(nodes[0].module_source.is_none());
    }

    #[test]
    fn a_reference_step_must_offer_exactly_its_genomes() {
        let root = reference_library(|spec| {
            spec["params"][0]["choices"] = serde_json::json!(["test"]);
            spec["params"][0]["labels"] = serde_json::json!({});
        });
        assert!(error_of(&root).contains("must be exactly the genomes (human, test)"));
    }

    #[test]
    fn a_reference_genome_needs_a_file_per_output() {
        let root = reference_library(|spec| {
            let files = &mut spec["execution"]["genomes"]["human"]["files"];
            files.as_object_mut().unwrap().remove("annotation");
        });
        assert!(error_of(&root).contains("genome `human` must have one file per output"));
    }

    #[test]
    fn a_reference_file_must_be_https() {
        let root = reference_library(|spec| {
            spec["execution"]["genomes"]["test"]["files"]["annotation"]["url"] =
                serde_json::json!("http://example.org/test.gtf");
        });
        assert!(error_of(&root).contains("only https:// URLs are allowed"));
    }

    #[test]
    fn a_reference_genome_parameter_has_no_flag() {
        let root = reference_library(|spec| {
            spec["params"][0]["arg"] = serde_json::json!("--genome");
        });
        assert!(error_of(&root).contains("is `genome`, with no `arg`"));
    }

    #[test]
    fn a_batch_parameter_needs_a_flag() {
        let spec = serde_json::json!({
            "id": "tool", "version": "1.0.0",
            "execution": { "class": "batch", "module": { "process": "TOOL", "file": "main.nf" } },
            "inputs": [], "outputs": [],
            "params": [{ "name": "fast", "label": "Fast", "help": "Go fast.",
                "type": "boolean", "default": false }],
        })
        .to_string();
        let root = library_with("tool", "1.0.0", &spec, TOOL_MODULE);
        assert!(error_of(&root).contains("parameter `fast` has no `arg`"));
    }
}
