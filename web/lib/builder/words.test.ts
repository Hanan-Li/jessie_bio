import { describe, expect, it } from "vitest";

import { portColour, typeInWords } from "./words";

describe("typeInWords", () => {
  it("names formats, qualifiers and cardinality", () => {
    expect(typeInWords({ format: "fastq", paired: true }, "per_sample")).toBe(
      "FASTQ, paired, one per sample",
    );
    expect(typeInWords({ format: "fastq", paired: false })).toBe("FASTQ, single-end");
    expect(typeInWords({ format: "bam", sorted: true, indexed: false }, "per_sample")).toBe(
      "BAM, sorted, one per sample",
    );
    expect(typeInWords({ format: "qc_report" }, "per_dataset")).toBe("QC report, one per dataset");
  });

  it("falls back for formats it doesn't know", () => {
    expect(typeInWords({ format: "variant_calls" })).toBe("variant calls");
    expect(portColour({ format: "variant_calls" })).toBe("bg-slate-500!");
  });
});
