import { describe, expect, it } from "vitest";

import { canConnect, indexSpecs, typesFit, wouldCycle } from "./connect";
import { library, qcCanvas } from "./fixtures";
import { applyOperation } from "./operations";

const specs = indexSpecs(library);
const zip = { node: "fastqc_1", port: "zip" };
const html = { node: "fastqc_1", port: "html" };
const files = { node: "multiqc_1", port: "multiqc_files" };

describe("connections", () => {
  const apart = applyOperation(qcCanvas, { op: "disconnect", from: zip, to: files }).canvas;

  it("follow the server's connects_to", () => {
    expect(typesFit(apart, specs, zip, files)).toBe(true);
    expect(typesFit(apart, specs, html, files)).toBe(false); // an HTML report isn't QC data
    expect(canConnect(apart, specs, zip, files)).toBe(true);
  });

  it("refuse a fed input", () => {
    expect(canConnect(qcCanvas, specs, zip, files)).toBe(false);
  });

  it("refuse loops", () => {
    expect(wouldCycle(qcCanvas, "multiqc_1", "fastqc_1")).toBe(true);
    expect(wouldCycle(qcCanvas, "fastqc_1", "multiqc_1")).toBe(false);
  });

  it("know nothing of steps whose spec isn't in the library", () => {
    const canvas = {
      nodes: [...apart.nodes, { id: "old_1", spec: "fastqc", version: "9.9.9" }],
      edges: [],
    };
    expect(typesFit(canvas, specs, { node: "old_1", port: "zip" }, files)).toBe(false);
  });
});
