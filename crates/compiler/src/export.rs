//! Export as Nextflow (docs/design/compiler.md §4): every job's generated
//! project plus a README saying how to run them with plain Nextflow, as
//! one file tree. The API zips it; the compiler only decides what's in it.
//!
//! The projects are exactly what an agent would run (same `main.nf`,
//! `nextflow.config` with the step settings, vendored modules), so a
//! pipeline built here can leave the platform at any time.

use std::collections::BTreeMap;
use std::fmt::Write;

use protocol::job::InputSource;
use protocol::types::Cardinality;

use crate::execution_plan::{ExecutionPlan, JobId, JobKind};
use crate::spec::SpecRegistry;

/// The files of an export: relative path → text. Job `n`'s project is
/// under `job-<n>/`.
pub fn export_files(
    plan: &ExecutionPlan,
    registry: &SpecRegistry,
    title: &str,
) -> anyhow::Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    let graph = plan.pipeline().graph();
    let mut readme = String::new();
    // `write!` into a `String` can't fail; `Write` for `String` returns a
    // `Result` only because the trait is shared with files and sockets.
    let _ = writeln!(readme, "# {title}\n");
    let _ = writeln!(
        readme,
        "Exported from Jessie's Bioinformatics Platform. Each `job-<n>/` directory \
         is a Nextflow project, run in order. Needs Nextflow 26.10 or later and Docker \
         (each module names its container, pinned by digest). Step settings are in \
         each project's `nextflow.config`, as `ext.args`.\n"
    );
    let _ = writeln!(
        readme,
        "Inputs are passed as manifests: CSV files listing the input's files. \
         One item per sample: columns `sample,path`, one row per file, a sample's \
         files in order (R1 before R2). One item for the dataset: a single `path` column.\n"
    );

    // A Reference step's files are downloads: the README says where from,
    // with the digest to check.
    let references = plan.pipeline().reference_files();

    for (index, job) in plan.jobs().iter().enumerate() {
        let names: Vec<&str> = job.nodes().iter().map(|&n| graph[n].id.as_str()).collect();
        let _ = writeln!(readme, "## job-{index}: {}\n", names.join(", "));
        if !matches!(job.kind, JobKind::Segment { .. }) {
            let _ = writeln!(
                readme,
                "An analysis step: it doesn't compile to Nextflow yet, so it isn't included.\n"
            );
            continue;
        }

        let project = plan.nextflow_project(JobId(index), registry)?;
        for (path, text) in project.files {
            files.insert(format!("job-{index}/{path}"), text);
        }

        let interface = plan.interface(JobId(index));
        let _ = writeln!(readme, "Inputs:\n");
        for input in &interface.inputs {
            let shape = match input.cardinality {
                Cardinality::PerSample => "`sample,path`",
                Cardinality::PerDataset => "`path`",
            };
            let from = match (&input.source, references.get(&input.name)) {
                (InputSource::Run { .. }, Some(file)) => format!(
                    "{} (check: `sha256sum` gives {})",
                    file.url,
                    file.digest.hex()
                ),
                (InputSource::Run { node, port }, None) => {
                    format!("your data for {node}'s `{port}`")
                }
                (InputSource::Job { job, node, port }, _) => format!(
                    "the files job-{} published under `results/{node}__{port}/`",
                    job.0
                ),
            };
            let _ = writeln!(
                readme,
                "- `--{}`: a manifest ({shape}) of {from}",
                input.name
            );
        }
        let args: Vec<String> = interface
            .inputs
            .iter()
            .map(|input| format!("--{0} {0}.csv", input.name))
            .collect();
        let _ = writeln!(
            readme,
            "\n```sh\ncd job-{index}\nnextflow run main.nf -output-dir results {}\n```\n",
            args.join(" ")
        );
        let _ = writeln!(
            readme,
            "Outputs go to `results/<output>/`, one directory per sample for per-sample outputs.\n"
        );
    }

    // One newline at the end, not the blank line each section leaves.
    let readme = format!("{}\n", readme.trim_end());
    files.insert("README.md".to_string(), readme);
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;
    use crate::execution_plan::testing::{generic_registry, plan};
    use crate::spec::test_registry;
    use crate::validate::validate;

    #[test]
    fn exports_every_job_with_a_readme() {
        let canvas =
            Canvas::from_json(include_str!("../testdata/fastqc_multiqc.canvas.json")).unwrap();
        let registry = test_registry();
        let plan = ExecutionPlan::build(validate(&canvas, &registry).unwrap());

        let files = export_files(&plan, &registry, "QC").unwrap();

        let paths: Vec<&str> = files.keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            [
                "README.md",
                "job-0/job.json",
                "job-0/main.nf",
                "job-0/modules/fastqc/0.2.0/main.nf",
                "job-0/modules/multiqc/0.2.0/main.nf",
                "job-0/nextflow.config",
            ]
        );
        // The same project an agent runs, settings included.
        assert_eq!(
            files["job-0/nextflow.config"],
            plan.nextflow_project(JobId(0), &registry).unwrap().files["nextflow.config"]
        );
        let readme = &files["README.md"];
        assert!(readme.starts_with("# QC\n"), "{readme}");
        assert!(
            readme.contains(
                "nextflow run main.nf -output-dir results --fastqc_1__reads fastqc_1__reads.csv"
            ),
            "{readme}"
        );
    }

    #[test]
    fn later_jobs_say_where_their_inputs_come_from() {
        // b1 → a1 → b2: the analysis job is left out, and b2 reads a1's output.
        let plan = plan(&["b1", "a1", "b2"], &[("b1", "a1"), ("a1", "b2")]);
        let files = export_files(&plan, &generic_registry(), "Mixed").unwrap();
        assert!(files.contains_key("job-0/main.nf"));
        assert!(!files.keys().any(|path| path.starts_with("job-1/")));
        assert!(files.contains_key("job-2/main.nf"));
        let readme = &files["README.md"];
        assert!(
            readme.contains("## job-1: a1\n\nAn analysis step"),
            "{readme}"
        );
        assert!(
            readme.contains("the files job-1 published under `results/a1__out/`"),
            "{readme}"
        );
    }

    #[test]
    fn reference_inputs_say_where_to_download_them() {
        let plan = crate::execution_plan::testing::reference_plan();
        let registry = crate::execution_plan::testing::reference_registry();
        let files = export_files(&plan, &registry, "With a reference").unwrap();
        let readme = &files["README.md"];
        assert!(
            readme.contains(&format!(
                "`--ref_1__transcriptome`: a manifest (`path`) of https://example.org/human.fa.gz \
                 (check: `sha256sum` gives {})",
                "ab".repeat(32)
            )),
            "{readme}"
        );
    }
}
