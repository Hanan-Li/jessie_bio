# Reference genomes

Not a vendored module: a Reference step runs no process. Its spec lists the
genomes it offers, each a file per output with its URL, SHA-256 digest and
size (docs/design/quantification.md §2). The agent downloads a file once and
checks it against the digest.

## Sources

- Human GRCh38 and mouse GRCm39, Ensembl release 116: the cDNA FASTA
  (`*.cdna.all.fa.gz`, protein-coding and other transcripts with a cDNA) and
  the GTF (`*.116.gtf.gz`) from https://ftp.ensembl.org/pub/release-116/.
  Digests computed with `sha256sum` on 2026-12-19.
- Test genome: the yeast subset nf-core uses for its RNA-seq tests,
  `reference/transcriptome.fasta` and `reference/genes.gtf` from
  https://github.com/nf-core/test-datasets, branch `rnaseq`, pinned to commit
  `9dd6d014f560e182047992834a8d267214fbccd1`. It matches the reads in
  `testdata/GSE110004/` there (about 84% of reads map).

## Changing the list

A version directory never changes. A new Ensembl release, or another
organism, is a new version of this step.
