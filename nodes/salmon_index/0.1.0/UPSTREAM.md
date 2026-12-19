# Upstream: nf-core/modules `salmon/index`

- Source: https://github.com/nf-core/modules/tree/97915125c4707e959ec797a321a6b2584bfe8b29/modules/nf-core/salmon/index
- Commit: `97915125c4707e959ec797a321a6b2584bfe8b29` (2026-11-07)
- Tool: Salmon 2.7.0
- License: MIT, copyright the nf-core community. Full text: [`../../LICENSE-nf-core-modules`](../../LICENSE-nf-core-modules)

## Local changes

- `container`: pinned to the image digest
  (`sha256:8b30cea858872777488e937f74e1a11c3a50ada0ac4b361ad423697b60e784b2`,
  linux/amd64) instead of the tag alone. Removed the Singularity/Apptainer
  alternative and the `conda` directive.
- Removed the `when:` section, deprecated in Nextflow 26.
- No decoys: upstream takes `tuple val(meta), path(transcript_fasta),
  path(genome_fasta)` and, given a genome, builds a decoy-aware index from
  transcriptome plus genome. Only the transcriptome is kept (one port, one
  process input), and the decoy branch is removed. A human decoy-aware index
  needs about 18 GB of memory (docs/design/quantification.md §1).

## Ports

- Input `transcriptome` → `tuple val(meta), path(transcript_fasta)`; a
  `.gz` file is read through `gunzip -c`, as upstream does.
- Output `index` → `emit: index`, the `salmon/` directory, collected as a
  directory output (docs/design/quantification.md §3).
- Parameter `kmer` → `-k` (checked against `salmon index --help` in the
  pinned image: odd, at most 31).
