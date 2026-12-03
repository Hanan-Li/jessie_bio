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
  DatasetView,
  NodeSpecList,
  PipelineList,
  PipelineVersionView,
  PipelineView,
  RunList,
  RunState,
  RunView,
} from "./types";

export const queryKeys = {
  pipelines: ["pipelines"] as const,
  pipeline: (id: string) => ["pipelines", id] as const,
  pipelineVersion: (id: string) => ["pipeline-versions", id] as const,
  nodeSpecs: ["node-specs"] as const,
  datasets: ["datasets"] as const,
  dataset: (id: string) => ["datasets", id] as const,
  computeEnvs: ["compute-envs"] as const,
  /** Every runs query starts with `"runs"`, so invalidating this refreshes them all. */
  allRuns: ["runs"] as const,
  runs: (state?: RunState) => ["runs", "list", state ?? "all"] as const,
  run: (id: string) => ["runs", id] as const,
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

/** One dataset: its samples and files, and the runs that used it. */
export function useDataset(id: string) {
  return useQuery({
    queryKey: queryKeys.dataset(id),
    queryFn: () => api<DatasetView>(`/api/datasets/${encodeURIComponent(id)}`),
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

/** How often a page with a running run asks again (docs/UX.md §9: polling for now). */
export const RUN_POLL_MS = 3_000;

/** The runs list, refreshed while any run on it is running. */
export function useRuns(state?: RunState) {
  return useQuery({
    queryKey: queryKeys.runs(state),
    queryFn: () => api<RunList>(state ? `/api/runs?state=${state}` : "/api/runs"),
    // A function: decided again after every answer, so polling stops once
    // nothing on the page can change.
    refetchInterval: (query) =>
      query.state.data?.runs.some((run) => run.state === "running") ? RUN_POLL_MS : false,
  });
}

/**
 * One run. Polls while it is running, and also while a cancelled run's
 * jobs are still stopping.
 */
export function useRun(id: string) {
  return useQuery({
    queryKey: queryKeys.run(id),
    queryFn: () => api<RunView>(`/api/runs/${encodeURIComponent(id)}`),
    refetchInterval: (query) => {
      const run = query.state.data;
      const live = run?.state === "running" || run?.jobs.some((job) => job.state === "leased");
      return live ? RUN_POLL_MS : false;
    },
  });
}
