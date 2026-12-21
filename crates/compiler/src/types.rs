//! Edge compatibility over the semantic type system.
//!
//! The types themselves live in the shared `protocol` crate; they are
//! re-exported here so the rest of the compiler can keep using `crate::types`.

pub use protocol::types::{Cardinality, SemanticType};

/// Can data of type `output` flow into a port that accepts `input`?
///
/// The rules, as the tests below spell out:
/// - Formats must match: a FASTQ never feeds a BAM port.
/// - FASTQ: `paired` must match exactly. Paired-end and single-end reads
///   are processed differently, so neither can stand in for the other.
///   A side that says neither (`paired: None`, a step that takes either,
///   or an output that follows such an input) *may* connect: this check
///   only says whether the edge can ever be right. Which reads actually
///   arrive is known once the run's datasets are, and `resolve` checks
///   the edge again then (docs/design/samplesheets.md §7).
/// - BAM: the output must have every qualifier the input requires. A sorted,
///   indexed BAM can feed a port that only needs "sorted"; an unsorted BAM
///   cannot feed a port that needs "sorted".
/// - Formats without qualifiers connect when the formats are the same.
pub fn can_connect(output: &SemanticType, input: &SemanticType) -> bool {
    // A format from a newer document never connects, not even to itself.
    if *output == SemanticType::Unknown || *input == SemanticType::Unknown {
        return false;
    }
    match (output, input) {
        (
            &SemanticType::Fastq { paired: out_paired },
            &SemanticType::Fastq { paired: in_paired },
        ) => match (out_paired, in_paired) {
            (Some(out_paired), Some(in_paired)) => out_paired == in_paired,
            // Either side open: possibly fine, settled later.
            _ => true,
        },
        (
            &SemanticType::Bam {
                sorted: is_sorted,
                indexed: is_indexed,
            },
            &SemanticType::Bam {
                sorted: needs_sorted,
                indexed: needs_indexed,
            },
        ) => (is_sorted || !needs_sorted) && (is_indexed || !needs_indexed),
        // Everything else: formats without qualifiers, or two different
        // formats. Exact equality is the strict, safe default for any
        // qualified format added later without its own rule here.
        _ => output == input,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- can_connect ----

    fn bam(sorted: bool, indexed: bool) -> SemanticType {
        SemanticType::Bam { sorted, indexed }
    }

    #[test]
    fn unknown_formats_never_connect() {
        let unknown = SemanticType::Unknown;
        assert!(!can_connect(&unknown, &unknown));
        assert!(!can_connect(&unknown, &SemanticType::QcReport));
    }

    #[test]
    fn same_simple_format_connects() {
        assert!(can_connect(
            &SemanticType::QcReport,
            &SemanticType::QcReport
        ));
    }

    #[test]
    fn different_formats_do_not_connect() {
        assert!(!can_connect(
            &SemanticType::QcReport,
            &SemanticType::CountMatrix
        ));
        assert!(!can_connect(
            &SemanticType::Fastq { paired: Some(true) },
            &bam(false, false)
        ));
    }

    #[test]
    fn fastq_pairedness_must_match() {
        let paired = SemanticType::Fastq { paired: Some(true) };
        let single = SemanticType::Fastq {
            paired: Some(false),
        };
        assert!(can_connect(&paired, &paired));
        assert!(can_connect(&single, &single));
        assert!(!can_connect(&paired, &single));
        assert!(!can_connect(&single, &paired));
    }

    #[test]
    fn fastq_that_takes_either_may_connect_to_any_fastq() {
        let either = SemanticType::Fastq { paired: None };
        for other in [Some(true), Some(false), None] {
            let other = SemanticType::Fastq { paired: other };
            assert!(can_connect(&either, &other));
            assert!(can_connect(&other, &either));
        }
        assert!(!can_connect(&either, &SemanticType::QcReport));
    }

    #[test]
    fn bam_with_extra_qualifiers_connects() {
        assert!(can_connect(&bam(true, true), &bam(true, false)));
        assert!(can_connect(&bam(true, true), &bam(false, false)));
        assert!(can_connect(&bam(true, false), &bam(true, false)));
    }

    #[test]
    fn bam_missing_a_required_qualifier_does_not_connect() {
        assert!(!can_connect(&bam(false, false), &bam(true, false)));
        assert!(!can_connect(&bam(true, false), &bam(true, true)));
        assert!(!can_connect(&bam(false, true), &bam(true, true)));
    }
}
