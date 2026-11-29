/**
 * Test data shaped like the real API: the repo's node library (FastQC and
 * MultiQC) as `GET /api/node-specs` returns it.
 */
import type { Canvas, NodeSpec } from "@/lib/api/types";

export const fastqc: NodeSpec = {
  id: "fastqc",
  version: "0.1.0",
  class: "batch",
  inputs: [{ name: "reads", type: { format: "fastq", paired: true }, cardinality: "per_sample" }],
  outputs: [
    { name: "html", type: { format: "html_report" }, cardinality: "per_sample", connects_to: [] },
    {
      name: "zip",
      type: { format: "qc_report" },
      cardinality: "per_sample",
      connects_to: [{ spec: "multiqc", version: "0.1.0", port: "multiqc_files" }],
    },
  ],
};

export const multiqc: NodeSpec = {
  id: "multiqc",
  version: "0.1.0",
  class: "batch",
  inputs: [{ name: "multiqc_files", type: { format: "qc_report" }, cardinality: "per_dataset" }],
  outputs: [
    {
      name: "report",
      type: { format: "html_report" },
      cardinality: "per_dataset",
      connects_to: [],
    },
  ],
};

export const library = [fastqc, multiqc];

/** The compiler's test canvas: FastQC, then MultiQC over its reports. */
export const qcCanvas: Canvas = {
  nodes: [
    { id: "fastqc_1", spec: "fastqc", version: "0.1.0" },
    { id: "multiqc_1", spec: "multiqc", version: "0.1.0" },
  ],
  edges: [
    { from: { node: "fastqc_1", port: "zip" }, to: { node: "multiqc_1", port: "multiqc_files" } },
  ],
};
