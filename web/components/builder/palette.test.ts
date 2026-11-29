import { describe, expect, it } from "vitest";

import { fastqc, multiqc } from "@/lib/builder/fixtures";

import { compareVersions, latestVersions } from "./palette";

describe("palette", () => {
  it("compares versions as numbers", () => {
    expect(compareVersions("1.10.0", "1.9.2")).toBeGreaterThan(0);
    expect(compareVersions("0.1.0", "0.1.0")).toBe(0);
    expect(compareVersions("0.1", "0.1.1")).toBeLessThan(0);
  });

  it("offers the newest version of each step, by name", () => {
    const newer = { ...fastqc, version: "0.10.0" };
    expect(latestVersions([multiqc, newer, fastqc]).map((s) => `${s.id}@${s.version}`)).toEqual([
      "fastqc@0.10.0",
      "multiqc@0.1.0",
    ]);
  });
});
