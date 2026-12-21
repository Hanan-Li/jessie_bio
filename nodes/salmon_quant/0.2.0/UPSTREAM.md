# Upstream: nf-core/modules `salmon/quant`

- Source: https://github.com/nf-core/modules/tree/97915125c4707e959ec797a321a6b2584bfe8b29/modules/nf-core/salmon/quant
- Commit: `97915125c4707e959ec797a321a6b2584bfe8b29` (2026-11-07)
- Tool: Salmon 2.7.0
- License: MIT, copyright the nf-core community. Full text: [`../../LICENSE-nf-core-modules`](../../LICENSE-nf-core-modules)

## Local changes

- `container`: pinned to the image digest
  (`sha256:8b30cea858872777488e937f74e1a11c3a50ada0ac4b361ad423697b60e784b2`,
  linux/amd64), as `salmon_index`. Removed the Singularity/Apptainer
  alternative and the `conda` directive.
- Removed the `when:` section, deprecated in Nextflow 26.
- Inputs: upstream takes `tuple val(meta2), path(index), path(gtf),
  path(transcript_fasta)` in one tuple. Only the index is kept, as its own
  input, so each process input maps to one port.
- Reads mode only: alignment mode (a BAM against the transcriptome, which
  needs `transcript_fasta`) is removed.
- No `--geneMap`: transcripts only. Gene-level counts come later from
  tximport with the GTF (M5), as nf-core/rnaseq builds its gene matrices.
- `--libType` comes from the `lib_type` parameter through `ext.args`.
- Outputs: `results` is renamed `quant`. The `json_info` and
  `lib_format_counts` outputs (copies named `<sample>_meta_info.json`, which
  MultiQC 1.35 doesn't recognise by that name) are replaced by `qc`: a
  directory `<sample>_qc/<sample>/` holding `aux_info/meta_info.json`,
  `lib_format_counts.json` and `libParams/flenDist.txt` in the layout
  MultiQC searches, so MultiQC names them by sample. Checked with a real run:
  MultiQC 1.35 found the meta reports, fragment length distributions and
  library format counts of both samples.

## Versions

- 0.2.0: `reads` takes paired or single-end reads (docs/design/samplesheets.md
  §7); the module already chose `-1`/`-2` or `-r` from `meta.single_end`.
  One local change: the `lib_type` choices are Salmon's paired library types
  (`IU`, `ISR`, `ISF`), which single-end reads can't use, so for single-end
  reads the module drops the leading `I` (`ISR` → `SR`, `IU` → `U`). `A`
  (detect) works for both.

## Ports

- Inputs `reads` → `tuple val(meta), path(reads)` (reads
  `meta.single_end`); `index` → `tuple val(meta2), path(index)`.
- Outputs `quant` (a directory per sample) and `qc` (a QC report for
  MultiQC, a directory per sample). `versions_salmon` is not a port.
