/**
 * Port types in the scientist's words (docs/UX.md §2.1, §4.4):
 * `{ format: "fastq", paired: true }` + `per_sample` →
 * "FASTQ, paired, one per sample".
 */
import type { Cardinality, SemanticType } from "@/lib/api/types";

const FORMATS: Record<string, string> = {
  fastq: "FASTQ",
  bam: "BAM",
  qc_report: "QC report",
  html_report: "HTML report",
  transcriptome: "Transcriptome",
  annotation: "Annotation",
  salmon_index: "Salmon index",
  salmon_quant: "Salmon quantification",
};

export function formatName(type: SemanticType): string {
  return FORMATS[type.format] ?? type.format.replaceAll("_", " ");
}

export function typeInWords(type: SemanticType, cardinality?: Cardinality): string {
  const parts = [formatName(type)];
  // The type is a union, one shape per format: checking `format` narrows
  // it, so `paired` is only read where it exists.
  if (type.format === "fastq") {
    // No `paired` (or `null`): a step that takes either; the dataset
    // decides when the run is launched (docs/design/samplesheets.md §7).
    if (type.paired == null) parts.push("paired or single-end");
    else parts.push(type.paired ? "paired" : "single-end");
  }
  if (type.format === "bam") {
    if (type.sorted) parts.push("sorted");
    if (type.indexed) parts.push("indexed");
  }
  if (cardinality) parts.push(cardinality === "per_sample" ? "one per sample" : "one per dataset");
  return parts.join(", ");
}

/**
 * Port colour by format: the same format is the same colour everywhere, so
 * matching ports are easy to spot. Full class names, written out, because
 * Tailwind only generates classes it can find in the source. The trailing
 * `!` makes them win over React Flow's own handle colour.
 */
const COLOURS: Record<string, string> = {
  fastq: "bg-sky-500!",
  bam: "bg-emerald-500!",
  qc_report: "bg-amber-500!",
  html_report: "bg-violet-500!",
  transcriptome: "bg-rose-500!",
  annotation: "bg-lime-500!",
  salmon_index: "bg-orange-500!",
  salmon_quant: "bg-teal-500!",
};

export function portColour(type: SemanticType): string {
  return COLOURS[type.format] ?? "bg-slate-500!";
}
