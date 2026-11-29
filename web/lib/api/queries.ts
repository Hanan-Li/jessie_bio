/**
 * TanStack Query hooks, one per resource (docs/UX.md §10, layer 2).
 *
 * A query is identified by its key: every component that asks for
 * `["pipelines"]` shares one request and one cached answer, and saving a
 * pipeline later only has to say "`["pipelines"]` is stale" for every list
 * on screen to refetch.
 */
import { useQuery } from "@tanstack/react-query";

import { api } from "./client";
import type { PipelineList } from "./types";

export const queryKeys = {
  pipelines: ["pipelines"] as const,
};

export function usePipelines() {
  return useQuery({
    queryKey: queryKeys.pipelines,
    queryFn: () => api<PipelineList>("/api/pipelines"),
  });
}
