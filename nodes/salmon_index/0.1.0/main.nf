// Copyright (c) the nf-core community under an open-source MIT license.
// See https://github.com/nf-core/modules for full license, file patching instructions and upstream contributing.

process SALMON_INDEX {
    tag "$meta.id"
    label "process_medium"

    // Pinned by digest (upstream uses the tag only, and supports Singularity/conda).
    container "community.wave.seqera.io/library/salmon:2.7.0--74784226202c61b9@sha256:8b30cea858872777488e937f74e1a11c3a50ada0ac4b361ad423697b60e784b2"

    input:
    tuple val(meta), path(transcript_fasta)

    output:
    tuple val(meta), path("salmon"), emit: index
    tuple val("${task.process}"), val('salmon'), eval("salmon --version | sed 's/salmon //'"), emit: versions_salmon, topic: versions

    script:
    def args = task.ext.args ?: ''
    // Transcriptome only: the genome-as-decoys branch is removed (UPSTREAM.md).
    def fasta = "${transcript_fasta}".endsWith('.gz') ? "<(gunzip -c ${transcript_fasta})" : "${transcript_fasta}"
    """
    salmon \\
        index \\
        --threads $task.cpus \\
        -t $fasta \\
        $args \\
        -i salmon
    """

    stub:
    """
    mkdir salmon
    touch salmon/duplicate_clusters.tsv
    touch salmon/index.ctab
    touch salmon/index.ectab
    touch salmon/index.refinfo
    touch salmon/index.ssi
    touch salmon/index.ssi.mphf
    touch salmon/index.tct
    touch salmon/index.tdct
    touch salmon/info.json
    touch salmon/refseq.bin
    touch salmon/refseq_offsets.json
    """
}
