// Copyright (c) the nf-core community under an open-source MIT license.
// See https://github.com/nf-core/modules for full license, file patching instructions and upstream contributing.

process FASTP {
    tag "$meta.id"
    label 'process_medium'

    // Pinned by digest (upstream uses the tag only, and supports Singularity/conda).
    container "community.wave.seqera.io/library/fastp:1.4.0--df415eab5e33cb11@sha256:78d6c093fae7f3b47507e863fd8d437d4db93b1d87c1e82fd64236c3d9b9141d"

    input:
    tuple val(meta), path(reads)

    output:
    tuple val(meta), path('*.fastp.fastq.gz') , optional:true, emit: reads
    tuple val(meta), path('*.json')           , emit: json
    tuple val(meta), path('*.html')           , emit: html
    tuple val(meta), path('*.log')            , emit: log
    tuple val("${task.process}"), val('fastp'), eval('fastp --version 2>&1 | sed -e "s/fastp //g"'), emit: versions_fastp, topic: versions

    script:
    def args = task.ext.args ?: ''
    def prefix = task.ext.prefix ?: "${meta.id}"
    // Upstream takes these as inputs; the platform fixes them (UPSTREAM.md).
    def adapter_list = ''
    def fail_fastq = ''
    def out_fq1 = meta.single_end ? "--out1 ${prefix}.fastp.fastq.gz" : "--out1 ${prefix}_R1.fastp.fastq.gz"
    def out_fq2 = "--out2 ${prefix}_R2.fastp.fastq.gz"
    // fastp (1.3.6) --thread excludes its reader threads (and gzip if interleaved); keep >= 2 so workers do the gz compression
    def threads        = Math.max(2, task.cpus - (!meta.single_end ? 2 : 1))
    // Added soft-links to original fastqs for consistent naming in MultiQC.
    // fastp decides whether to decompress from the name, so a link says `.gz` only
    // when its file does (UPSTREAM.md).
    def extensions = [reads].flatten().collect { file -> "${file}".toLowerCase().endsWith('.gz') ? 'fastq.gz' : 'fastq' }
    if (meta.single_end) {
        def in_fq1 = "${prefix}.${extensions[0]}"
        """
        [ ! -f  $in_fq1 ] && ln -sf $reads $in_fq1

        fastp \\
            --in1 $in_fq1 \\
            $out_fq1 \\
            --thread $threads \\
            --json ${prefix}.fastp.json \\
            --html ${prefix}.fastp.html \\
            $adapter_list \\
            $fail_fastq \\
            $args \\
            2>| >(tee ${prefix}.fastp.log >&2)
        """
    } else {
        def in_fq1 = "${prefix}_R1.${extensions[0]}"
        def in_fq2 = "${prefix}_R2.${extensions[1]}"
        """
        [ ! -f  $in_fq1 ] && ln -sf ${reads[0]} $in_fq1
        [ ! -f  $in_fq2 ] && ln -sf ${reads[1]} $in_fq2
        fastp \\
            --in1 $in_fq1 \\
            --in2 $in_fq2 \\
            $out_fq1 \\
            $out_fq2 \\
            --json ${prefix}.fastp.json \\
            --html ${prefix}.fastp.html \\
            $adapter_list \\
            $fail_fastq \\
            --thread $threads \\
            --detect_adapter_for_pe \\
            $args \\
            2>| >(tee ${prefix}.fastp.log >&2)
        """
    }

    stub:
    def prefix              = task.ext.prefix ?: "${meta.id}"
    def touch_reads         = meta.single_end ? "echo '' | gzip > ${prefix}.fastp.fastq.gz" : "echo '' | gzip > ${prefix}_R1.fastp.fastq.gz ; echo '' | gzip > ${prefix}_R2.fastp.fastq.gz"
    """
    $touch_reads
    touch "${prefix}.fastp.json"
    touch "${prefix}.fastp.html"
    touch "${prefix}.fastp.log"
    """
}
