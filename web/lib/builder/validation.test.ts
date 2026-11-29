import { afterEach, describe, expect, it, vi } from "vitest";

import { qcCanvas } from "./fixtures";
import { validateCanvas } from "./validation";

function answer(status: number, body: unknown) {
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(JSON.stringify(body), { status })));
}

afterEach(() => vi.unstubAllGlobals());

describe("validateCanvas", () => {
  it("is valid when the server says so", async () => {
    answer(200, { valid: true });
    await expect(validateCanvas(qcCanvas)).resolves.toEqual({ valid: true });
  });

  it("turns a 422 into problems", async () => {
    answer(422, {
      error: {
        code: "invalid_pipeline",
        message: "the pipeline has 1 problem",
        details: [{ code: "cycle", node: "fastqc_1" }],
      },
    });
    const verdict = await validateCanvas(qcCanvas);
    expect(verdict.valid).toBe(false);
    expect(!verdict.valid && verdict.problems[0].nodes).toEqual(["fastqc_1"]);
  });

  it("lets any other failure through as an error", async () => {
    answer(503, { error: { code: "database_unavailable", message: "down" } });
    await expect(validateCanvas(qcCanvas)).rejects.toMatchObject({ status: 503 });
  });
});
