//! The builder's palette (docs/UX.md §4.4, §6):
//!
//! ```text
//! GET /api/node-specs → 200 { specs: [ { id, version, class, inputs, outputs, params } ] }
//! ```
//!
//! Every published spec with its typed ports. Each output port also lists
//! the input ports, across all specs, it can connect to, worked out here
//! with the compiler's own `can_connect`. The browser highlights exactly
//! those while a wire is dragged, so the type rules live in one place
//! (Rust) and the UI can't drift from what validation accepts.
//!
//! The answer is computed from the in-memory registry on every request.
//! The library is small and only changes at startup, so there is nothing
//! to cache yet.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use compiler::params::{ParamKind, ParamSpec};
use compiler::spec::{Execution, NodeSpec, PortSpec, SpecRegistry};
use compiler::types::can_connect;
use protocol::types::{Cardinality, SemanticType};
use serde::Serialize;

use utoipa::{OpenApi, ToSchema};

use crate::AppState;
use crate::error::{ApiError, ErrorBody};
use crate::users::User;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/node-specs", get(list_specs))
}

/// This module's part of the OpenAPI description (`crate::openapi`).
#[derive(OpenApi)]
#[openapi(paths(list_specs))]
pub(crate) struct Docs;

#[derive(Debug, Serialize, ToSchema)]
struct SpecList {
    specs: Vec<SpecView>,
}

/// A spec as the palette needs it. The module file and process name stay
/// out: they are for codegen, not for people.
#[derive(Debug, Serialize, ToSchema)]
struct SpecView {
    id: String,
    version: String,
    class: SpecClass,
    inputs: Vec<PortView>,
    outputs: Vec<OutputView>,
    /// The step's settings, in the order the inspector shows them
    /// (docs/design/compiler.md §4).
    params: Vec<ParamView>,
}

/// One setting, with what the inspector needs to draw its field and check
/// it while typing. The server checks again on validate and launch.
#[derive(Debug, Serialize, ToSchema)]
#[schema(as = SpecParam)]
struct ParamView {
    name: String,
    label: String,
    help: String,
    /// The tool's flag, e.g. `--title`, for people who know the tool.
    /// Absent for a setting that isn't passed to a tool (a Reference
    /// step's genome).
    arg: Option<String>,
    #[serde(flatten)]
    kind: ParamKindView,
}

/// The setting's type, its default and its rules: `{"type": "integer",
/// "default": 7, "min": 2, "max": 10}`.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schema(as = SpecParamKind)]
enum ParamKindView {
    Integer {
        default: i64,
        min: Option<i64>,
        max: Option<i64>,
    },
    Number {
        default: f64,
        min: Option<f64>,
        max: Option<f64>,
    },
    Boolean {
        default: bool,
    },
    Choice {
        default: String,
        choices: Vec<String>,
        /// What to show for a value, where it isn't the value itself
        /// (`ensembl_grch38_113` → "Human GRCh38 (Ensembl 113)").
        labels: BTreeMap<String, String>,
    },
    Text {
        default: String,
        /// In characters. Text may hold letters, digits, spaces and
        /// `_ . , : + -` only.
        max_length: usize,
    },
}

/// Analysis steps can be drawn and saved, but not launched yet (no agent
/// runs them), so the UI can say so early. A reference step has no inputs
/// and runs nowhere: its outputs are files from a curated genome list
/// (docs/design/quantification.md §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
enum SpecClass {
    Batch,
    Analysis,
    Reference,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = SpecPort)]
struct PortView {
    name: String,
    #[serde(rename = "type")]
    ty: SemanticType,
    cardinality: Cardinality,
    /// An input that takes any number of edges (MultiQC's), not at most
    /// one (docs/design/quantification.md §4). Always false on outputs.
    many: bool,
    /// On an output of FASTQ that takes either: the input whose paired or
    /// single-end reads it passes on (docs/design/samplesheets.md §7).
    /// `null` everywhere else.
    follows: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(as = SpecOutputPort)]
struct OutputView {
    /// `#[serde(flatten)]` writes the port's fields next to `connects_to`
    /// instead of nesting them under a `port` key, so an output looks like
    /// an input with one extra field.
    #[serde(flatten)]
    port: PortView,
    connects_to: Vec<PortRef>,
}

/// One input port of one spec version.
#[derive(Debug, Serialize, PartialEq, Eq, ToSchema)]
#[schema(as = SpecPortRef)]
struct PortRef {
    spec: String,
    version: String,
    port: String,
}

#[utoipa::path(
    get,
    path = "/api/node-specs",
    tag = "node specs",
    responses(
        (status = 200, description = "Every published spec, with the inputs each output can feed", body = SpecList),
        (status = 401, description = "No development token, or a wrong one", body = ErrorBody),
    )
)]
async fn list_specs(
    State(state): State<AppState>,
    _user: User,
) -> Result<Json<SpecList>, ApiError> {
    Ok(Json(palette(&state.registry)))
}

/// Separate from the handler so tests can run it on a made-up registry.
fn palette(registry: &SpecRegistry) -> SpecList {
    // Every input port in the library, gathered once, so each output is
    // checked against the same list.
    let inputs: Vec<(&NodeSpec, &PortSpec)> = registry
        .specs()
        .flat_map(|spec| spec.inputs.iter().map(move |port| (spec, port)))
        .collect();

    let specs = registry
        .specs()
        .map(|spec| SpecView {
            id: spec.id.clone(),
            version: spec.version.clone(),
            class: match spec.execution {
                Execution::Batch { .. } => SpecClass::Batch,
                Execution::Analysis { .. } => SpecClass::Analysis,
                Execution::Reference { .. } => SpecClass::Reference,
            },
            inputs: spec.inputs.iter().map(port_view).collect(),
            outputs: spec
                .outputs
                .iter()
                .map(|output| OutputView {
                    port: port_view(output),
                    connects_to: inputs
                        .iter()
                        .filter(|(_, input)| can_connect(&output.ty, &input.ty))
                        .map(|(spec, input)| PortRef {
                            spec: spec.id.clone(),
                            version: spec.version.clone(),
                            port: input.name.clone(),
                        })
                        .collect(),
                })
                .collect(),
            params: spec.params.iter().map(param_view).collect(),
        })
        .collect();
    SpecList { specs }
}

fn param_view(param: &ParamSpec) -> ParamView {
    // `.clone()` on the whole kind, then a `match` that moves each field
    // out: simpler than borrowing each one and cloning them one by one.
    let kind = match param.kind.clone() {
        ParamKind::Integer { default, min, max } => ParamKindView::Integer { default, min, max },
        ParamKind::Number { default, min, max } => ParamKindView::Number { default, min, max },
        ParamKind::Boolean { default } => ParamKindView::Boolean { default },
        ParamKind::Choice {
            default,
            choices,
            labels,
        } => ParamKindView::Choice {
            default,
            choices,
            labels,
        },
        ParamKind::Text {
            default,
            max_length,
        } => ParamKindView::Text {
            default,
            max_length,
        },
    };
    ParamView {
        name: param.name.clone(),
        label: param.label.clone(),
        help: param.help.clone(),
        arg: param.arg.clone(),
        kind,
    }
}

fn port_view(port: &PortSpec) -> PortView {
    PortView {
        name: port.name.clone(),
        ty: port.ty.clone(),
        cardinality: port.cardinality,
        many: port.many,
        follows: port.follows.clone(),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;
    use sqlx::PgPool;

    use super::*;
    use crate::testing::*;

    #[sqlx::test(migrations = "./migrations")]
    async fn lists_the_library_with_compatible_inputs(pool: PgPool) {
        let state = ui_state(&pool).await;
        let reply = call(&state, "GET", "/api/node-specs", Some(DEV_TOKEN), None).await;
        assert_eq!(reply.status, StatusCode::OK);
        let specs = &reply.json()["specs"];

        // Ordered by id, then version.
        let names: Vec<String> = specs
            .as_array()
            .unwrap()
            .iter()
            .map(|spec| format!("{} {}", spec["id"], spec["version"]).replace('"', ""))
            .collect();
        assert_eq!(
            names,
            [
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
        let spec = |name: &str| &specs[names.iter().position(|n| n == name).unwrap()];
        let fastqc = spec("fastqc 0.1.0");
        assert_eq!(fastqc["class"], "batch");
        assert_eq!(
            fastqc["inputs"][0],
            json!({
                "name": "reads",
                "type": { "format": "fastq", "paired": true },
                "cardinality": "per_sample",
                "many": false,
                "follows": null
            })
        );
        // FastQC's zip (a QC report) feeds every MultiQC; its HTML report
        // feeds nothing in the library.
        let zip = &fastqc["outputs"][1];
        assert_eq!(zip["name"], "zip");
        assert_eq!(zip["type"], json!({ "format": "qc_report" }));
        assert_eq!(
            zip["connects_to"],
            json!([
                { "spec": "multiqc", "version": "0.1.0", "port": "multiqc_files" },
                { "spec": "multiqc", "version": "0.2.0", "port": "multiqc_files" },
                { "spec": "multiqc", "version": "0.3.0", "port": "multiqc_files" },
            ])
        );
        assert_eq!(fastqc["outputs"][0]["connects_to"], json!([]));
        assert!(
            fastqc.get("execution").is_none(),
            "codegen details stay out"
        );
        assert_eq!(fastqc["params"], json!([]), "FastQC 0.1.0 has no settings");
        // MultiQC 0.2.0's settings, each with its type's fields only.
        let multiqc = spec("multiqc 0.2.0");
        assert_eq!(
            multiqc["params"][0],
            json!({
                "name": "title",
                "label": "Report title",
                "help": "Shown at the top of the report and in the browser tab. Leave empty for MultiQC's default.",
                "arg": "--title",
                "type": "text",
                "default": "",
                "max_length": 80
            })
        );
        assert_eq!(
            multiqc["params"][2]["type"], "boolean",
            "fullnames is a yes/no setting"
        );
        assert_eq!(spec("multiqc 0.3.0")["inputs"][0]["many"], true);
        // fastp 0.3.0 takes either kind of reads and passes the same kind
        // on, so its reads may feed a step that takes pairs (launch
        // settles it) as well as one that takes either.
        let fastp = spec("fastp 0.3.0");
        assert_eq!(fastp["inputs"][0]["type"], json!({ "format": "fastq" }));
        let trimmed = &fastp["outputs"][0];
        assert_eq!(trimmed["follows"], "reads");
        let feeds: Vec<String> = trimmed["connects_to"]
            .as_array()
            .unwrap()
            .iter()
            .map(|port| format!("{} {}", port["spec"], port["version"]).replace('"', ""))
            .collect();
        assert!(feeds.contains(&"fastqc 0.2.0".to_string()), "{feeds:?}");
        assert!(feeds.contains(&"fastqc 0.3.0".to_string()), "{feeds:?}");
        assert!(fastp["inputs"][0]["follows"].is_null());
        // The Reference step: its own class, no inputs, a genome dropdown
        // with labels and no flag.
        let reference = spec("reference_genome 0.1.0");
        assert_eq!(reference["class"], "reference");
        assert_eq!(reference["inputs"], json!([]));
        let genome = &reference["params"][0];
        assert_eq!(genome["labels"]["test_yeast"], "Test genome (yeast subset)");
        assert!(genome["arg"].is_null(), "{genome}");
    }

    #[sqlx::test(migrations = "./migrations")]
    async fn needs_the_development_token(pool: PgPool) {
        let state = ui_state(&pool).await;
        let reply = call(&state, "GET", "/api/node-specs", None, None).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }

    /// The qualifier rules come from `can_connect`: sorted BAM feeds an
    /// input that doesn't care about order, but unsorted BAM can't feed one
    /// that needs it sorted.
    #[test]
    fn compatibility_follows_the_compilers_rules() {
        let spec = |id: &str, input: serde_json::Value, output: serde_json::Value| {
            serde_json::from_value::<NodeSpec>(json!({
                "id": id,
                "version": "1.0.0",
                "execution": { "class": "analysis", "container": "x" },
                "inputs": [{ "name": "in", "type": input, "cardinality": "per_sample" }],
                "outputs": [{ "name": "out", "type": output, "cardinality": "per_sample" }]
            }))
            .unwrap()
        };
        let any_bam = json!({ "format": "bam", "sorted": false, "indexed": false });
        let sorted_bam = json!({ "format": "bam", "sorted": true, "indexed": false });
        let registry = SpecRegistry::new(vec![
            spec("needs_any", any_bam.clone(), any_bam.clone()),
            spec("needs_sorted", sorted_bam.clone(), sorted_bam),
        ]);

        let list = palette(&registry);
        let targets = |index: usize| -> Vec<&str> {
            list.specs[index].outputs[0]
                .connects_to
                .iter()
                .map(|port| port.spec.as_str())
                .collect()
        };
        assert_eq!(list.specs[0].class, SpecClass::Analysis);
        assert_eq!(targets(0), ["needs_any"], "unsorted BAM");
        assert_eq!(targets(1), ["needs_any", "needs_sorted"], "sorted BAM");
    }
}
