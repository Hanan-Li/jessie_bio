import { afterEach, describe, expect, it, vi } from "vitest";

import { signIn } from "@/lib/session";

import { ApiError, api, apiDownload, isWorthRetrying } from "./client";

function reply(status: number, body: unknown) {
  const text = typeof body === "string" ? body : JSON.stringify(body);
  return vi.fn().mockResolvedValue(new Response(text, { status }));
}

/** The error a request fails with (the test fails if it succeeds). */
async function failure(request: Promise<unknown>): Promise<ApiError> {
  try {
    await request;
  } catch (error) {
    return error as ApiError;
  }
  throw new Error("the request succeeded");
}

afterEach(() => vi.unstubAllGlobals());

describe("api", () => {
  it("sends the stored token and returns the JSON", async () => {
    const fetch = reply(200, { pipelines: [] });
    vi.stubGlobal("fetch", fetch);
    signIn("secret");

    await expect(api("/api/pipelines")).resolves.toEqual({ pipelines: [] });
    const [path, init] = fetch.mock.calls[0];
    expect(path).toBe("/api/pipelines");
    expect(init.headers.Authorization).toBe("Bearer secret");
    expect(init.body).toBeUndefined();
  });

  it("sends a body as JSON", async () => {
    const fetch = reply(201, { version: 1 });
    vi.stubGlobal("fetch", fetch);

    await api("/api/pipelines", { method: "POST", body: { name: "QC" }, token: "t" });
    const [, init] = fetch.mock.calls[0];
    expect(init.method).toBe("POST");
    expect(init.headers["Content-Type"]).toBe("application/json");
    expect(init.body).toBe('{"name":"QC"}');
  });

  it("turns the error envelope into an ApiError", async () => {
    const details = [{ code: "unknown_spec", node: "fastqc_1" }];
    vi.stubGlobal(
      "fetch",
      reply(422, { error: { code: "invalid_pipeline", message: "1 problem", details } }),
    );

    const error = await failure(api("/api/validate"));
    expect(error).toBeInstanceOf(ApiError);
    expect(error).toMatchObject({ status: 422, code: "invalid_pipeline", details });
    expect(error.message).toBe("1 problem");
  });

  it("says the API is unreachable when the proxy answers instead", async () => {
    vi.stubGlobal("fetch", reply(500, "Internal Server Error"));
    const error = await failure(api("/api/pipelines"));
    expect(error).toMatchObject({ status: 500, code: "api_unreachable" });
    expect(error.message).toContain("Is it running?");
  });

  it("reports a network failure", async () => {
    vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));
    const error = await failure(api("/api/pipelines"));
    expect(error).toMatchObject({ status: 0, code: "network_error" });
  });
});

describe("apiDownload", () => {
  it("returns the bytes and the server's file name", async () => {
    const fetch = vi.fn().mockResolvedValue(
      new Response("PK", {
        status: 200,
        headers: { "Content-Disposition": 'attachment; filename="QC-v2.zip"' },
      }),
    );
    vi.stubGlobal("fetch", fetch);
    signIn("secret");

    const { blob, fileName } = await apiDownload("/api/pipeline-versions/x/export");
    expect(fileName).toBe("QC-v2.zip");
    expect(await blob.text()).toBe("PK");
    expect(fetch.mock.calls[0][1].headers.Authorization).toBe("Bearer secret");
  });

  it("turns the error envelope into an ApiError", async () => {
    vi.stubGlobal(
      "fetch",
      reply(404, { error: { code: "not_found", message: "No such pipeline version" } }),
    );
    const error = await failure(apiDownload("/api/pipeline-versions/x/export"));
    expect(error).toMatchObject({ status: 404, code: "not_found" });
  });
});

describe("isWorthRetrying", () => {
  it("retries server and network errors but not client errors", () => {
    expect(isWorthRetrying(new ApiError(0, "network_error", ""))).toBe(true);
    expect(isWorthRetrying(new ApiError(503, "database_unavailable", ""))).toBe(true);
    expect(isWorthRetrying(new ApiError(401, "unauthorized", ""))).toBe(false);
    expect(isWorthRetrying(new ApiError(404, "not_found", ""))).toBe(false);
  });
});
