/**
 * TanStack Query hooks, one per resource (docs/UX.md §10, layer 2).
 *
 * A query is identified by its key: every component that asks for
 * `["pipelines"]` shares one request and one cached answer, and saving a
 * pipeline later only has to say "`["pipelines"]` is stale" for every list
 * on screen to refetch.
 */
import { useQuery } from "@tanstack/react-query";

import { api, apiText } from "./client";
import type {
  ComputeEnvList,
  DatasetList,
  DatasetView,
  InventoryCreated,
  InventoryView,
  NewInventory,
  NodeSpecList,
  PipelineList,
  PipelineVersionView,
  PipelineView,
  RunFileLink,
  RunList,
  RunState,
  RunView,
  TemplateList,
} from "./types";

export const queryKeys = {
  pipelines: ["pipelines"] as const,
  pipeline: (id: string) => ["pipelines", id] as const,
  pipelineVersion: (id: string) => ["pipeline-versions", id] as const,
  nodeSpecs: ["node-specs"] as const,
  templates: ["templates"] as const,
  datasets: ["datasets"] as const,
  dataset: (id: string) => ["datasets", id] as const,
  computeEnvs: ["compute-envs"] as const,
  browse: (agentId: string, root: string, path: string) => ["browse", agentId, root, path] as const,
  inventory: (id: string) => ["inventories", id] as const,
  /** Every runs query starts with `"runs"`, so invalidating this refreshes them all. */
  allRuns: ["runs"] as const,
  runs: (state?: RunState) => ["runs", "list", state ?? "all"] as const,
  run: (id: string) => ["runs", id] as const,
  runFileLink: (id: string) => ["run-files", id, "link"] as const,
  runFileText: (id: string) => ["run-files", id, "text"] as const,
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

/** Pipelines to start from. Like the library, they only change when the API restarts. */
export function useTemplates() {
  return useQuery({
    queryKey: queryKeys.templates,
    queryFn: () => api<TemplateList>("/api/templates"),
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

/**
 * A signed link to a report, for its iframe (docs/design/reports.md §4).
 * A link works for 10 minutes; one younger than 5 is reused, so reopening
 * a report is instant and a link is never used near its expiry.
 */
export function useRunFileLink(id: string) {
  return useQuery({
    queryKey: queryKeys.runFileLink(id),
    queryFn: () =>
      api<RunFileLink>(`/api/run-files/${encodeURIComponent(id)}/link`, { method: "POST" }),
    staleTime: 5 * 60_000,
    gcTime: 5 * 60_000,
  });
}

/** A log's text. Uploaded files never change, so it is fetched once. */
export function useRunFileText(id: string) {
  return useQuery({
    queryKey: queryKeys.runFileText(id),
    queryFn: () => apiText(`/api/run-files/${encodeURIComponent(id)}/content`),
    staleTime: Infinity,
  });
}

// ---------------------------------------------------------------------------
// Inventory requests (docs/design/samplesheets.md §3): the agent on the
// machine with the files browses and scans folders for the UI.

/** Ask an agent to browse or scan a folder; the answer comes later. */
export function createInventory(request: NewInventory): Promise<InventoryCreated> {
  return api<InventoryCreated>("/api/inventories", { method: "POST", body: request });
}

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

/** How often to ask whether the agent has answered. It polls every 2 s itself. */
export const INVENTORY_POLL_MS = 500;

/**
 * One folder's contents. A query of its own per folder, so going back up
 * is instant. The request and its polling happen inside the query: the
 * answer usually comes within a couple of seconds, and if the agent never
 * picks it up the API fails the request (30 s), which ends the loop.
 */
export function useBrowse(agentId: string | undefined, root: string | undefined, path: string) {
  return useQuery({
    queryKey: queryKeys.browse(agentId ?? "", root ?? "", path),
    queryFn: async () => {
      const { inventory_id } = await createInventory({
        agent_id: agentId!,
        kind: "browse",
        root: root!,
        path,
      });
      for (;;) {
        const view = await api<InventoryView>(`/api/inventories/${inventory_id}`);
        if (view.state === "done" || view.state === "failed") return view;
        await sleep(INVENTORY_POLL_MS);
      }
    },
    enabled: agentId !== undefined && root !== undefined,
    // A folder's contents rarely change while someone is looking.
    staleTime: 30_000,
    retry: false,
  });
}

/** An inventory request, polled until the agent has answered. */
export function useInventory(id: string | undefined) {
  return useQuery({
    queryKey: queryKeys.inventory(id ?? ""),
    queryFn: () => api<InventoryView>(`/api/inventories/${encodeURIComponent(id!)}`),
    enabled: id !== undefined,
    refetchInterval: (query) => {
      const state = query.state.data?.state;
      return state === "done" || state === "failed" ? false : INVENTORY_POLL_MS;
    },
  });
}
