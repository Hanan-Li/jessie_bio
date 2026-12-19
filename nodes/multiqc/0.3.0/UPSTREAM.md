# Upstream: nf-core/modules `multiqc`

The same module file as 0.1.0 and 0.2.0; provenance and local changes are in
[`../0.2.0/UPSTREAM.md`](../0.2.0/UPSTREAM.md).

## Versions

- 0.3.0: the `multiqc_files` input is `many`: it takes edges from any number
  of steps (FastQC, fastp, Salmon), gathered into one list
  (docs/design/quantification.md §4). Parameters as 0.2.0.
