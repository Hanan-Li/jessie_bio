//! The semantic type system carried by every node port (docs/design/compiler.md §1).
//!
//! Shared vocabulary: the compiler checks edges with it, job interfaces and
//! (later) file records in the database are labelled with it.

use serde::{Deserialize, Serialize};

/// What kind of data flows through a port: a format plus its qualifiers.
///
/// In JSON the `format` field picks the variant and any qualifiers sit
/// beside it: `{"format": "fastq", "paired": true}`.
///
/// Formats are added whenever a node with a new kind of data arrives, so an
/// unrecognised format reads as `Unknown` instead of failing (otherwise
/// every new format would force an agent upgrade). `Unknown` only ever
/// comes from reading a newer document: the node library rejects it in
/// specs, and `can_connect` never connects it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "format", rename_all = "snake_case")]
pub enum SemanticType {
    /// Sequencing reads. `paired` is `Some(true)` for pairs (R1 and R2 per
    /// sample), `Some(false)` for single-end reads, and `None` only on a
    /// node spec's port that takes either (docs/design/samplesheets.md §7).
    /// The compiler settles every `None` before a job is made, so job
    /// interfaces and manifests always say which. `None` is left out of
    /// the JSON: `{"format": "fastq"}`.
    //
    // Leaving it out keeps documents written before "either" existed
    // reading and writing exactly as before. `Option<bool>` is the
    // type-level way to say "maybe a bool": the compiler then makes every
    // reader handle the missing case.
    Fastq {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        paired: Option<bool>,
    },
    Bam {
        sorted: bool,
        indexed: bool,
    },
    Vcf,
    /// Raw per-tool QC output (FastQC zip, fastp JSON) that MultiQC aggregates.
    QcReport,
    CountMatrix,
    SampleSheet,
    /// A genome's sequence (FASTA).
    Genome,
    /// A transcriptome: one sequence per transcript (FASTA), what Salmon
    /// indexes.
    Transcriptome,
    /// Gene and transcript annotation (GTF).
    Annotation,
    /// A Salmon index: a directory (docs/design/quantification.md §3).
    SalmonIndex,
    /// One sample's Salmon quantification: a directory with `quant.sf`.
    SalmonQuant,
    /// A standalone HTML report (FastQC, MultiQC), shown embedded in results.
    HtmlReport,
    /// A rendered result: Vega-Lite spec plus its data (DESIGN.md §3.7).
    ReportArtifact,
    /// A format this build doesn't know (from a newer document).
    #[serde(other)]
    Unknown,
}

impl SemanticType {
    /// Whether outputs of this type are reports: uploaded by the agent after
    /// the job and shown in the browser (docs/design/reports.md §1). The
    /// agent and the control plane both ask this one function, so they can
    /// never disagree about what is a report.
    ///
    /// `matches!` is shorthand for a `match` that returns true for the
    /// listed patterns and false for everything else.
    pub fn is_report(&self) -> bool {
        matches!(
            self,
            SemanticType::HtmlReport | SemanticType::ReportArtifact
        )
    }
}

/// Whether a port carries one item per sample or one item for the whole dataset.
///
/// A `PerSample` output feeding a `PerDataset` input is a gather: the
/// compiler emits `.collect()` on that edge.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cardinality {
    PerSample,
    PerDataset,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_format_with_qualifiers() {
        let ty: SemanticType =
            serde_json::from_str(r#"{"format": "fastq", "paired": true}"#).unwrap();
        assert_eq!(ty, SemanticType::Fastq { paired: Some(true) });
    }

    #[test]
    fn parses_format_without_qualifiers() {
        let ty: SemanticType = serde_json::from_str(r#"{"format": "count_matrix"}"#).unwrap();
        assert_eq!(ty, SemanticType::CountMatrix);
    }

    #[test]
    fn multi_word_formats_are_snake_case() {
        let ty: SemanticType = serde_json::from_str(r#"{"format": "salmon_index"}"#).unwrap();
        assert_eq!(ty, SemanticType::SalmonIndex);
        assert_eq!(
            serde_json::to_string(&SemanticType::SalmonQuant).unwrap(),
            r#"{"format":"salmon_quant"}"#
        );
    }

    #[test]
    fn fastq_without_paired_takes_either_and_writes_back_the_same() {
        let ty: SemanticType = serde_json::from_str(r#"{"format": "fastq"}"#).unwrap();
        assert_eq!(ty, SemanticType::Fastq { paired: None });
        assert_eq!(serde_json::to_string(&ty).unwrap(), r#"{"format":"fastq"}"#);
        // A concrete type writes exactly what older documents hold.
        assert_eq!(
            serde_json::to_string(&SemanticType::Fastq {
                paired: Some(false)
            })
            .unwrap(),
            r#"{"format":"fastq","paired":false}"#
        );
    }

    #[test]
    fn an_unknown_format_reads_as_unknown() {
        let ty: SemanticType = serde_json::from_str(r#"{"format": "cram", "level": 3}"#).unwrap();
        assert_eq!(ty, SemanticType::Unknown);
    }

    #[test]
    fn only_report_formats_are_reports() {
        assert!(SemanticType::HtmlReport.is_report());
        assert!(SemanticType::ReportArtifact.is_report());
        assert!(!SemanticType::QcReport.is_report());
        assert!(!SemanticType::Fastq { paired: Some(true) }.is_report());
        assert!(!SemanticType::Unknown.is_report());
    }

    #[test]
    fn rejects_missing_qualifier() {
        // A BAM must say whether it is sorted and indexed; there is no default.
        let result = serde_json::from_str::<SemanticType>(r#"{"format": "bam", "sorted": true}"#);
        assert!(result.is_err());
    }

    #[test]
    fn serializes_to_the_same_json_it_parses() {
        let ty = SemanticType::Bam {
            sorted: true,
            indexed: false,
        };
        let json = serde_json::to_string(&ty).unwrap();
        assert_eq!(json, r#"{"format":"bam","sorted":true,"indexed":false}"#);
        assert_eq!(serde_json::from_str::<SemanticType>(&json).unwrap(), ty);
    }
}
