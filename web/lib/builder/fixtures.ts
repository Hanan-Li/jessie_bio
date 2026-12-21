/**
 * Test data shaped like the real API: the repo's node library (FastQC and
 * MultiQC) as `GET /api/node-specs` returns it.
 */
import type { Canvas, NodeSpec } from "@/lib/api/types";

export const fastqc: NodeSpec = {
  id: "fastqc",
  version: "0.1.0",
  class: "batch",
  inputs: [
    {
      name: "reads",
      type: { format: "fastq", paired: true },
      cardinality: "per_sample",
      many: false,
      follows: null,
    },
  ],
  outputs: [
    {
      name: "html",
      type: { format: "html_report" },
      cardinality: "per_sample",
      many: false,
      follows: null,
      connects_to: [],
    },
    {
      name: "zip",
      type: { format: "qc_report" },
      cardinality: "per_sample",
      many: false,
      follows: null,
      connects_to: [{ spec: "multiqc", version: "0.1.0", port: "multiqc_files" }],
    },
  ],
  params: [],
};

export const multiqc: NodeSpec = {
  id: "multiqc",
  version: "0.1.0",
  class: "batch",
  inputs: [
    {
      name: "multiqc_files",
      type: { format: "qc_report" },
      cardinality: "per_dataset",
      many: false,
      follows: null,
    },
  ],
  outputs: [
    {
      name: "report",
      type: { format: "html_report" },
      cardinality: "per_dataset",
      many: false,
      follows: null,
      connects_to: [],
    },
  ],
  params: [],
};

/** MultiQC 0.2.0 as the library has it, plus made-up settings of the other types. */
export const multiqc2: NodeSpec = {
  ...multiqc,
  version: "0.2.0",
  params: [
    {
      name: "title",
      label: "Report title",
      help: "Shown at the top of the report.",
      arg: "--title",
      type: "text",
      default: "",
      max_length: 20,
    },
    {
      name: "fullnames",
      label: "Keep full sample names",
      help: "Use file names as they are.",
      arg: "--fullnames",
      type: "boolean",
      default: false,
    },
    {
      name: "kmers",
      label: "K-mer length",
      help: "Length of the k-mers counted.",
      arg: "--kmers",
      type: "integer",
      default: 7,
      min: 2,
      max: 10,
    },
    {
      name: "cutoff",
      label: "Cutoff",
      help: "Smallest share reported.",
      arg: "--cutoff",
      type: "number",
      default: 0.05,
      min: 0,
      max: 1,
    },
    {
      name: "mode",
      label: "Mode",
      help: "How to count.",
      arg: "--mode",
      type: "choice",
      default: "fast",
      choices: ["fast", "exact"],
      labels: {},
    },
  ],
};

/** MultiQC 0.3.0: its files input gathers every edge wired to it. */
export const multiqc3: NodeSpec = {
  ...multiqc,
  version: "0.3.0",
  inputs: [{ ...multiqc.inputs[0], many: true }],
};

/** FastQC 0.1.0 as above, with its zip also connecting to MultiQC 0.3.0. */
const fastqcToBoth: NodeSpec = {
  ...fastqc,
  outputs: fastqc.outputs.map((port) =>
    port.name === "zip"
      ? {
          ...port,
          connects_to: [
            ...port.connects_to,
            { spec: "multiqc", version: "0.3.0", port: "multiqc_files" },
          ],
        }
      : port,
  ),
};

/** The Reference step: no inputs, files chosen by its one setting. */
export const referenceGenome: NodeSpec = {
  id: "reference_genome",
  version: "0.1.0",
  class: "reference",
  inputs: [],
  outputs: [
    {
      name: "transcriptome",
      type: { format: "transcriptome" },
      cardinality: "per_dataset",
      many: false,
      follows: null,
      connects_to: [],
    },
  ],
  params: [
    {
      name: "genome",
      label: "Genome",
      help: "Which reference to use.",
      arg: null,
      type: "choice",
      default: "test_yeast",
      choices: ["ensembl_grch38_116", "test_yeast"],
      labels: { ensembl_grch38_116: "Human (GRCh38, Ensembl 116)", test_yeast: "Test (yeast)" },
    },
  ],
};

export const library = [fastqc, multiqc];

/** A library with MultiQC 0.3.0 next to 0.1.0. */
export const manyLibrary = [fastqcToBoth, multiqc, multiqc3];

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
