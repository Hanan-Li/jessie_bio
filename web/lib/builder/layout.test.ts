import { describe, expect, it } from "vitest";

import { qcCanvas } from "./fixtures";
import { COLUMN_WIDTH, ORIGIN, ROW_HEIGHT, columns, placeMissing } from "./layout";

describe("placeMissing", () => {
  it("puts each step a column right of its feeders", () => {
    expect(columns(qcCanvas)).toEqual(
      new Map([
        ["fastqc_1", 0],
        ["multiqc_1", 1],
      ]),
    );
    expect(placeMissing(qcCanvas, {})).toEqual({
      fastqc_1: ORIGIN,
      multiqc_1: { x: ORIGIN.x + COLUMN_WIDTH, y: ORIGIN.y },
    });
  });

  it("keeps saved positions, drops stale ones, and avoids occupied spots", () => {
    const canvas = {
      nodes: [...qcCanvas.nodes, { id: "fastqc_2", spec: "fastqc", version: "0.1.0" }],
      edges: qcCanvas.edges,
    };
    const layout = placeMissing(canvas, { fastqc_1: ORIGIN, gone_1: { x: 999, y: 999 } });
    expect(layout.fastqc_1).toEqual(ORIGIN);
    expect(layout).not.toHaveProperty("gone_1");
    // fastqc_2 is in column 0 too, so it goes below fastqc_1.
    expect(layout.fastqc_2).toEqual({ x: ORIGIN.x, y: ORIGIN.y + ROW_HEIGHT });
  });
});
