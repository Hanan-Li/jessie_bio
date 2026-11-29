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
import type {
  ComputeEnvList,
  DatasetList,
  NodeSpecList,
  PipelineList,
  PipelineVersionView,
  PipelineView,
} from "./types";

export const queryKeys = {
  pipelines: ["pipelines"] as const,
  pipeline: (id: string) => ["pipelines", id] as const,
  pipelineVersion: (id: string) => ["pipeline-versions", id] as const,
  nodeSpecs: ["node-specs"] as const,
  datasets: ["datasets"] as const,
  computeEnvs: ["compute-envs"] as const,
};

export function usePipelines() {
  return useQuery({
    queryKey: queryKeys.pipelines,
    queryFn: () => api<PipelineList>("/api/pipelines"),
  });
}

export function usePipeline(id: string) {
  return useQuery({
    queryKey: queryKeys.pipeline(id),
    queryFn: () => api<PipelineView>(`/api/pipelines/${encodeURIComponent(id)}`),
  });
}

/** `id` may be unknown until the pipeline's versions have loaded. */
export function usePipelineVersion(id: string | undefined) {
  return useQuery({
    queryKey: queryKeys.pipelineVersion(id ?? ""),
    queryFn: () => api<PipelineVersionView>(`/api/pipeline-versions/${encodeURIComponent(id!)}`),
    enabled: id !== undefined,
    // A version never changes once saved.
    staleTime: Infinity,
  });
}

/** The palette. The node library only changes when the API restarts. */
export function useNodeSpecs() {
  return useQuery({
    queryKey: queryKeys.nodeSpecs,
    queryFn: () => api<NodeSpecList>("/api/node-specs"),
    staleTime: 5 * 60_000,
  });
}

export function useDatasets() {
  return useQuery({
    queryKey: queryKeys.datasets,
    queryFn: () => api<DatasetList>("/api/datasets"),
  });
}

/**
 * Agents come and go, so the list refreshes every 15 s while it is on
 * screen (the launch dialog's "1 online").
 */
export function useComputeEnvs() {
  return useQuery({
    queryKey: queryKeys.computeEnvs,
    queryFn: () => api<ComputeEnvList>("/api/compute-envs"),
    refetchInterval: 15_000,
  });
}
