import { describe, expect, it } from "vitest";

import { saveBlocker } from "./save";

const ready = {
  steps: 2,
  name: "QC",
  isNew: false,
  changed: true,
  baseVersion: 3,
  nameTaken: false,
  checking: false,
  checkFailed: false,
  verdict: { valid: true } as const,
};

describe("saveBlocker", () => {
  it("lets a changed, valid pipeline be saved", () => {
    expect(saveBlocker(ready)).toBeNull();
  });

  it("says why saving isn't possible", () => {
    const problem = { code: "cycle", message: "", nodes: [] };
    expect(saveBlocker({ ...ready, steps: 0 })).toBe("Add a step first");
    expect(saveBlocker({ ...ready, changed: false })).toBe("No changes since v3");
    expect(saveBlocker({ ...ready, checking: true })).toBe("Checking…");
    expect(saveBlocker({ ...ready, verdict: undefined })).toBe("Checking…");
    expect(saveBlocker({ ...ready, checkFailed: true })).toBe("Couldn't check the pipeline");
    expect(saveBlocker({ ...ready, verdict: { valid: false, problems: [problem] } })).toBe(
      "Fix the problem first",
    );
    expect(saveBlocker({ ...ready, verdict: { valid: false, problems: [problem, problem] } })).toBe(
      "Fix the 2 problems first",
    );
  });

  it("checks a new pipeline's name, not whether it changed", () => {
    const fresh = { ...ready, isNew: true, changed: false, baseVersion: undefined };
    expect(saveBlocker(fresh)).toBeNull();
    expect(saveBlocker({ ...fresh, name: "  " })).toBe("Name the pipeline first");
    expect(saveBlocker({ ...fresh, nameTaken: true })).toBe("That name is taken");
  });
});
