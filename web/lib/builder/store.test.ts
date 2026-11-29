import { describe, expect, it } from "vitest";

import { qcCanvas } from "./fixtures";
import { emptyCanvas } from "./operations";
import { createBuilderStore } from "./store";

const fresh = () => createBuilderStore({ name: "QC", canvas: emptyCanvas, layout: {} });
const add = { op: "add_step", spec: "fastqc", version: "0.1.0" } as const;

describe("builder store", () => {
  it("places steps from a version saved without a layout", () => {
    const store = createBuilderStore({ name: "QC", canvas: qcCanvas, layout: {} });
    expect(Object.keys(store.getState().layout)).toEqual(["fastqc_1", "multiqc_1"]);
    expect(store.getState().past).toEqual([]);
  });

  it("undoes and redoes a change, restoring canvas and layout", () => {
    const store = fresh();
    const [id] = store.getState().apply([add], { 0: { x: 10, y: 20 } });
    expect(id).toBe("fastqc_1");
    expect(store.getState().layout.fastqc_1).toEqual({ x: 10, y: 20 });

    store.getState().undo();
    expect(store.getState().canvas).toEqual(emptyCanvas);
    expect(store.getState().layout).toEqual({});

    store.getState().redo();
    expect(store.getState().canvas.nodes).toHaveLength(1);
    expect(store.getState().layout.fastqc_1).toEqual({ x: 10, y: 20 });
  });

  it("makes a group of operations one undo entry", () => {
    const store = fresh();
    store
      .getState()
      .apply([add, { op: "add_step", spec: "multiqc", version: "0.1.0" }, ...connectQc()]);
    expect(store.getState().canvas.edges).toHaveLength(1);
    expect(store.getState().past).toHaveLength(1);
    store.getState().undo();
    expect(store.getState().canvas).toEqual(emptyCanvas);
  });

  it("makes a whole drag one entry, and a drag that goes nowhere none", () => {
    const store = fresh();
    store.getState().apply([add], { 0: { x: 0, y: 0 } });

    store.getState().beginChange();
    store.getState().endChange();
    expect(store.getState().past).toHaveLength(1);

    store.getState().beginChange();
    store.getState().moveSteps({ fastqc_1: { x: 5, y: 5 } });
    store.getState().moveSteps({ fastqc_1: { x: 50, y: 50 } });
    store.getState().endChange();
    expect(store.getState().past).toHaveLength(2);

    store.getState().undo();
    expect(store.getState().layout.fastqc_1).toEqual({ x: 0, y: 0 });
  });

  it("forgets the redo branch after a new change", () => {
    const store = fresh();
    store.getState().apply([add]);
    store.getState().undo();
    store.getState().apply([{ op: "add_step", spec: "multiqc", version: "0.1.0" }]);
    expect(store.getState().future).toEqual([]);
    store.getState().redo(); // nothing to redo
    expect(store.getState().canvas.nodes.map((n) => n.id)).toEqual(["multiqc_1"]);
  });

  it("starts over on reset", () => {
    const store = fresh();
    store.getState().apply([add]);
    store.getState().reset({ name: "Untitled", canvas: emptyCanvas, layout: {} });
    expect(store.getState()).toMatchObject({ name: "Untitled", canvas: emptyCanvas, past: [] });
  });

  it("changes nothing when an operation doesn't fit", () => {
    const store = fresh();
    expect(() => store.getState().apply([add, { op: "remove_step", node: "ghost" }])).toThrow();
    expect(store.getState().canvas).toEqual(emptyCanvas);
    expect(store.getState().past).toEqual([]);
  });
});

function connectQc() {
  return [
    {
      op: "connect",
      from: { node: "fastqc_1", port: "zip" },
      to: { node: "multiqc_1", port: "multiqc_files" },
    },
  ] as const;
}
