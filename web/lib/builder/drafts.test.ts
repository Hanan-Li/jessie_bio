import { afterEach, describe, expect, it } from "vitest";

import { discardDraft, draftKey, loadDraft, sameContent, saveDraft } from "./drafts";
import { qcCanvas } from "./fixtures";

afterEach(() => window.localStorage.clear());

describe("drafts", () => {
  it("are kept per pipeline", () => {
    saveDraft("p1", { name: "QC", canvas: qcCanvas, layout: {}, base_version_id: "v1" });
    expect(loadDraft("p1")).toMatchObject({ name: "QC", canvas: qcCanvas, base_version_id: "v1" });
    expect(loadDraft("p2")).toBeNull();
    expect(loadDraft(null)).toBeNull();
    discardDraft("p1");
    expect(loadDraft("p1")).toBeNull();
  });

  it("ignore what they can't read", () => {
    window.localStorage.setItem(draftKey("p1"), "{not json");
    expect(loadDraft("p1")).toBeNull();
    window.localStorage.setItem(draftKey("p1"), JSON.stringify({ format: 2 }));
    expect(loadDraft("p1")).toBeNull();
  });

  it("compare content, not object identity or key order", () => {
    const a = { name: "QC", canvas: qcCanvas, layout: { a: { x: 1, y: 2 }, b: { x: 3, y: 4 } } };
    const b = {
      name: "QC",
      canvas: structuredClone(qcCanvas),
      layout: { b: { x: 3, y: 4 }, a: { x: 1, y: 2 } },
    };
    expect(sameContent(a, b)).toBe(true);
    expect(sameContent(a, { ...b, name: "Other" })).toBe(false);
  });
});
