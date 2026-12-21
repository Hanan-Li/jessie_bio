import { describe, expect, it } from "vitest";

import { portColour, typeInWords } from "./words";

describe("typeInWords", () => {
  it("names formats, qualifiers and cardinality", () => {
    expect(typeInWords({ format: "fastq", paired: true }, "per_sample")).toBe(
      "FASTQ, paired, one per sample",
    );
    expect(typeInWords({ format: "fastq", paired: false })).toBe("FASTQ, single-end");
    expect(typeInWords({ format: "fastq" }, "per_sample")).toBe(
      "FASTQ, paired or single-end, one per sample",
    );
    expect(typeInWords({ format: "bam", sorted: true, indexed: false }, "per_sample")).toBe(
      "BAM, sorted, one per sample",
    );
    expect(typeInWords({ format: "qc_report" }, "per_dataset")).toBe("QC report, one per dataset");
    expect(typeInWords({ format: "salmon_index" }, "per_dataset")).toBe(
      "Salmon index, one per dataset",
    );
  });

  it("gives the quantification formats colours of their own", () => {
    const formats = ["transcriptome", "annotation", "salmon_index", "salmon_quant"] as const;
    const colours = new Set(formats.map((format) => portColour({ format })));
    expect(colours.size).toBe(formats.length);
    expect(colours.has("bg-slate-500!")).toBe(false);
  });

  it("falls back for formats it has no words or colour for", () => {
    expect(typeInWords({ format: "count_matrix" })).toBe("count matrix");
    expect(portColour({ format: "count_matrix" })).toBe("bg-slate-500!");
  });
});
