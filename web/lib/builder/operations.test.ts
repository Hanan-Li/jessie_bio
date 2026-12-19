import { describe, expect, it } from "vitest";

import { qcCanvas } from "./fixtures";
import { OperationError, applyOperation, emptyCanvas, nextStepId } from "./operations";

const zip = { node: "fastqc_1", port: "zip" };
const files = { node: "multiqc_1", port: "multiqc_files" };

describe("applyOperation", () => {
  it("adds steps with the next free id", () => {
    const one = applyOperation(emptyCanvas, { op: "add_step", spec: "fastqc", version: "0.1.0" });
    expect(one.added).toBe("fastqc_1");
    const two = applyOperation(one.canvas, { op: "add_step", spec: "fastqc", version: "0.1.0" });
    expect(two.added).toBe("fastqc_2");
    expect(two.canvas.nodes.map((n) => n.id)).toEqual(["fastqc_1", "fastqc_2"]);
    // The canvas it was given is untouched.
    expect(emptyCanvas.nodes).toEqual([]);
  });

  it("reuses the smallest free number", () => {
    const canvas = { nodes: [{ id: "fastqc_2", spec: "fastqc", version: "0.1.0" }], edges: [] };
    expect(nextStepId(canvas, "fastqc")).toBe("fastqc_1");
  });

  it("removes a step and every edge touching it", () => {
    const { canvas } = applyOperation(qcCanvas, { op: "remove_step", node: "multiqc_1" });
    expect(canvas.nodes.map((n) => n.id)).toEqual(["fastqc_1"]);
    expect(canvas.edges).toEqual([]);
  });

  it("connects and disconnects", () => {
    const apart = applyOperation(qcCanvas, { op: "disconnect", from: zip, to: files }).canvas;
    expect(apart.edges).toEqual([]);
    const together = applyOperation(apart, { op: "connect", from: zip, to: files }).canvas;
    expect(together.edges).toEqual(qcCanvas.edges);
  });

  it("sets and clears a step's settings", () => {
    const set = applyOperation(qcCanvas, {
      op: "set_param",
      node: "multiqc_1",
      name: "title",
      value: "Gut",
    }).canvas;
    expect(set.nodes[1].params).toEqual({ title: "Gut" });
    expect(qcCanvas.nodes[1].params).toBeUndefined();
    // The other step is the same object: nothing about it changed.
    expect(set.nodes[0]).toBe(qcCanvas.nodes[0]);

    // Setting the same value again changes nothing, so undo records nothing.
    const again = applyOperation(set, {
      op: "set_param",
      node: "multiqc_1",
      name: "title",
      value: "Gut",
    });
    expect(again.canvas).toBe(set);

    // Clearing the last setting leaves the step as it was when added.
    const cleared = applyOperation(set, {
      op: "set_param",
      node: "multiqc_1",
      name: "title",
      value: null,
    }).canvas;
    expect(cleared.nodes[1]).toEqual(qcCanvas.nodes[1]);
    expect("params" in cleared.nodes[1]).toBe(false);
  });

  it("refuses what doesn't fit the canvas", () => {
    const attempts = [
      { op: "remove_step", node: "ghost" },
      { op: "connect", from: { node: "ghost", port: "zip" }, to: files },
      { op: "connect", from: zip, to: files }, // already there
      { op: "connect", from: zip, to: { node: "fastqc_1", port: "reads" } }, // itself
      { op: "disconnect", from: files, to: zip },
      { op: "set_param", node: "ghost", name: "title", value: "x" },
    ] as const;
    for (const attempt of attempts) {
      expect(() => applyOperation(qcCanvas, attempt), JSON.stringify(attempt)).toThrow(
        OperationError,
      );
    }
  });
});
