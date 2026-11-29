import { QueryClientProvider } from "@tanstack/react-query";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { makeQueryClient } from "@/app/providers";
import { getToken, signIn } from "@/lib/session";

import { PipelineList } from "./pipeline-list";

function renderList() {
  return render(
    <QueryClientProvider client={makeQueryClient()}>
      <PipelineList />
    </QueryClientProvider>,
  );
}

function answer(...replies: [number, unknown][]) {
  const fetch = vi.fn();
  for (const [status, body] of replies) {
    fetch.mockResolvedValueOnce(new Response(JSON.stringify(body), { status }));
  }
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

afterEach(() => vi.unstubAllGlobals());

describe("PipelineList", () => {
  it("lists each pipeline with its latest version", async () => {
    answer([
      200,
      {
        pipelines: [
          {
            id: "p1",
            name: "QC",
            latest_version: 3,
            latest_version_id: "v3",
            updated_at: new Date().toISOString(),
          },
        ],
      },
    ]);
    renderList();

    expect(await screen.findByText("QC")).toBeInTheDocument();
    expect(screen.getByText("v3")).toBeInTheDocument();
    expect(screen.getByText("just now")).toBeInTheDocument();
  });

  it("says when there are none yet", async () => {
    answer([200, { pipelines: [] }]);
    renderList();
    expect(await screen.findByText("No pipelines yet.")).toBeInTheDocument();
  });

  it("shows what went wrong and retries on request", async () => {
    // A 503 is retried twice by the query client before it gives up, so
    // three failures, then a success after "Try again".
    const unavailable: [number, unknown] = [
      503,
      { error: { code: "database_unavailable", message: "the database is unavailable" } },
    ];
    answer(unavailable, unavailable, unavailable, [200, { pipelines: [] }]);
    renderList();

    expect(await screen.findByRole("alert", {}, { timeout: 10_000 })).toHaveTextContent(
      "the database is unavailable",
    );
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("No pipelines yet.")).toBeInTheDocument();
  }, 15_000);

  it("signs out when the token is refused", async () => {
    signIn("stale");
    answer([401, { error: { code: "unauthorized", message: "missing or invalid token" } }]);
    renderList();

    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(getToken()).toBeNull();
  });
});
