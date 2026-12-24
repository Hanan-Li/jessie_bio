# Upstream: nf-core/modules `fastp`

- Source: https://github.com/nf-core/modules/tree/97915125c4707e959ec797a321a6b2584bfe8b29/modules/nf-core/fastp
- Commit: `97915125c4707e959ec797a321a6b2584bfe8b29` (2026-11-07)
- Tool: fastp 1.4.0
- License: MIT, copyright the nf-core community. Full text: [`../../LICENSE-nf-core-modules`](../../LICENSE-nf-core-modules)

## Local changes

- `container`: pinned to the image digest
  (`sha256:78d6c093fae7f3b47507e863fd8d437d4db93b1d87c1e82fd64236c3d9b9141d`,
  linux/amd64) instead of the tag alone. Removed the Singularity/Apptainer
  alternative and the `conda` directive: the platform runs Docker only.
- Removed the `when:` section, deprecated in Nextflow 26.
- Inputs: upstream takes `tuple val(meta), path(reads), path(adapter_fasta)`
  and three `val` switches (`discard_trimmed_pass`, `save_trimmed_fail`,
  `save_merged`). Only the reads are kept, so the process input maps to the
  node's one input port. Adapters are detected automatically
  (`--detect_adapter_for_pe` for pairs), and the three switches are off: the
  trimmed reads are always written, failed reads are not kept, pairs are not
  merged. The `script:` and `stub:` blocks drop the lines that used them.
- Removed the interleaved-input branch (`--interleaved_in` in `ext.args`):
  parameters can't set it, and reads arrive as files per mate.
- Removed the `reads_fail` and `reads_merged` outputs, which the fixed
  switches never produce.
- Input links: upstream links every input to a name ending in `.fastq.gz`.
  fastp decides from the name whether to decompress, so uncompressed reads
  failed with `igzip: Error invalid gzip header found`. Here a link ends in
  `.fastq.gz` only when its file's name ends in `.gz` (any case), and in
  `.fastq` otherwise, decided per file.

## Versions

- 0.3.0: uncompressed reads work (the input links above). Same ports and
  parameters as 0.2.0.
- 0.2.0: the same module file as 0.1.0. `reads` takes paired or single-end
  reads, and the trimmed `reads` output `follows` it, so it is paired
  exactly when the input was (docs/design/samplesheets.md §7). The module
  already handled both from `meta.single_end`.

## Ports

- Input `reads` → `tuple val(meta), path(reads)`. Reads `meta.single_end`,
  which the compiler sets (docs/design/quantification.md §5).
- Outputs `reads`, `json`, `html` → the `emit:` names of the same name.
  `log` and `versions_fastp` are not ports.
- Parameters, all checked against `fastp --help` in the pinned image:
  `--length_required`, `--qualified_quality_phred`, `--trim_poly_g`.
