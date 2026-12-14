import { describe, expect, it } from "vitest";

import { toProblems } from "./problems";

describe("toProblems", () => {
  it("puts a type mismatch on its edge, in plain words", () => {
    const [problem] = toProblems([
      {
        code: "type_mismatch",
        from: "fastqc_1.html",
        to: "multiqc_1.multiqc_files",
        output: { format: "html_report" },
        input: { format: "qc_report" },
        message: "cannot connect …",
      },
    ]);
    expect(problem.message).toBe(
      "fastqc_1's html (HTML report) can't feed multiqc_1's multiqc_files: it needs QC report.",
    );
    expect(problem.nodes).toEqual(["fastqc_1", "multiqc_1"]);
    expect(problem.edge).toEqual({
      from: { node: "fastqc_1", port: "html" },
      to: { node: "multiqc_1", port: "multiqc_files" },
    });
  });

  it("puts step problems on the step", () => {
    const problems = toProblems([
      { code: "unknown_spec", node: "fastqc_1", spec: "fastqc", version: "9.9.9" },
      { code: "cycle", node: "a_1" },
    ]);
    expect(problems.map((p) => p.nodes)).toEqual([["fastqc_1"], ["a_1"]]);
    expect(problems[0].message).toContain("no longer in the library");
  });

  it("says which setting is wrong and why", () => {
    const problems = toProblems([
      { code: "invalid_param", node: "fastqc_1", param: "kmers", reason: "must be at most 10" },
      { code: "unknown_param", node: "fastqc_1", param: "dpi" },
    ]);
    expect(problems.map((p) => p.nodes)).toEqual([["fastqc_1"], ["fastqc_1"]]);
    expect(problems[0].message).toBe("fastqc_1's kmers setting must be at most 10.");
    expect(problems[1].message).toContain("called dpi");
  });

  it("falls back to the server's message for codes it doesn't know", () => {
    const [problem] = toProblems([{ code: "brand_new", message: "something new" }]);
    expect(problem).toEqual({ code: "brand_new", message: "something new", nodes: [] });
  });

  it("reads nothing from a malformed reply", () => {
    expect(toProblems(undefined)).toEqual([]);
  });
});
