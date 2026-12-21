// Copyright (c) the nf-core community under an open-source MIT license.
// See https://github.com/nf-core/modules for full license, file patching instructions and upstream contributing.

process SALMON_QUANT {
    tag "${meta.id}"
    label "process_medium"

    // Pinned by digest (upstream uses the tag only, and supports Singularity/conda).
    container "community.wave.seqera.io/library/salmon:2.7.0--74784226202c61b9@sha256:8b30cea858872777488e937f74e1a11c3a50ada0ac4b361ad423697b60e784b2"

    input:
    tuple val(meta), path(reads)
    tuple val(meta2), path(index)

    output:
    tuple val(meta), path("${prefix}"), emit: quant
    tuple val(meta), path("${prefix}_qc"), emit: qc
    tuple val("${task.process}"), val('salmon'), eval('salmon --version | sed -e "s/salmon //g"'), topic: versions, emit: versions_salmon

    script:
    // `--libType` arrives in the paired form (ISR: mates face Inward, Stranded, read 1 Reverse).
    // Single-end reads have no mates, so the orientation letter goes (ISR → SR, IU → U) (UPSTREAM.md).
    def args = meta.single_end ? (task.ext.args ?: '').replaceAll('--libType I([SU][FR]?)', '--libType $1') : (task.ext.args ?: '')
    prefix = task.ext.prefix ?: "${meta.id}"

    // Reads mode only: alignment mode (a BAM against the transcriptome) is removed (UPSTREAM.md).
    def reads1 = []
    def reads2 = []
    meta.single_end ? [reads].flatten().each { r -> reads1 << r } : reads.eachWithIndex { v, ix -> (ix & 1 ? reads2 : reads1) << v }
    def input_reads = meta.single_end ? "-r ${reads1.join(" ")}" : "-1 ${reads1.join(" ")} -2 ${reads2.join(" ")}"

    // `qc` holds the files MultiQC reads, laid out as MultiQC expects
    // (<sample>/aux_info/meta_info.json, <sample>/lib_format_counts.json,
    // <sample>/libParams/flenDist.txt), so MultiQC names them by sample.
    """
    salmon quant \\
        --threads ${task.cpus} \\
        --index ${index} \\
        ${input_reads} \\
        ${args} \\
        -o ${prefix}

    mkdir -p ${prefix}_qc/${prefix}/aux_info ${prefix}_qc/${prefix}/libParams
    cp ${prefix}/aux_info/meta_info.json ${prefix}_qc/${prefix}/aux_info/
    if [ -f ${prefix}/lib_format_counts.json ]; then
        cp ${prefix}/lib_format_counts.json ${prefix}_qc/${prefix}/
    fi
    if [ -f ${prefix}/libParams/flenDist.txt ]; then
        cp ${prefix}/libParams/flenDist.txt ${prefix}_qc/${prefix}/libParams/
    fi
    """

    stub:
    prefix = task.ext.prefix ?: "${meta.id}"
    """
    mkdir -p ${prefix} ${prefix}_qc/${prefix}/aux_info
    touch ${prefix}/quant.sf
    touch ${prefix}_qc/${prefix}/aux_info/meta_info.json
    """
}
