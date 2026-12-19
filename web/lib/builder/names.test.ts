import { describe, expect, it } from "vitest";

import { freeName } from "./names";

describe("freeName", () => {
  it("keeps a free name", () => {
    expect(freeName("RNA-seq", ["QC"])).toBe("RNA-seq");
  });

  it("numbers a taken one, from 2", () => {
    expect(freeName("RNA-seq", ["RNA-seq"])).toBe("RNA-seq 2");
    expect(freeName("RNA-seq", ["RNA-seq", "RNA-seq 2", "RNA-seq 3"])).toBe("RNA-seq 4");
  });
});
