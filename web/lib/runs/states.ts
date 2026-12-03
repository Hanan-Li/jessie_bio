/**
 * The state vocabulary of docs/UX.md §5.1: one label and colour for every
 * stored state, so a run, a step and a task read the same everywhere.
 * Pure functions, so every rule has a test.
 */
import type {
  AgentView,
  JobView,
  RunState,
  RunSummary,
  RunView,
  TaskStatus,
} from "@/lib/api/types";

export type Tone = "blue" | "green" | "red" | "grey";

export type Pill = {
  label: string;
  tone: Tone;
  /** Drawn as an outline instead of filled: waiting, or reused from cache. */
  outline?: boolean;
  /** Struck through: skipped. */
  struck?: boolean;
  /** Something went wrong: the pill gets an icon, so colour isn't the only signal. */
  alarm?: boolean;
};

/**
 * A run's pill. A running run with no step running is waiting for an
 * agent; a cancelled run whose jobs haven't stopped yet is stopping.
 */
export function runPill(state: RunState, live: { anyRunning: boolean }): Pill {
  switch (state) {
    case "running":
      return live.anyRunning
        ? { label: "Running", tone: "blue" }
        : { label: "Waiting for an agent", tone: "blue", outline: true };
    case "succeeded":
      return { label: "Succeeded", tone: "green" };
    case "failed":
      return { label: "Failed", tone: "red", alarm: true };
    case "cancelled":
      return live.anyRunning
        ? { label: "Stopping", tone: "grey" }
        : { label: "Cancelled", tone: "grey" };
  }
}

export function runPillOfSummary(run: RunSummary): Pill {
  return runPill(run.state, { anyRunning: run.steps.running > 0 });
}

export function runPillOfView(run: RunView): Pill {
  return runPill(run.state, { anyRunning: run.jobs.some((job) => job.state === "leased") });
}

/** A step's pill is its job's (§5.1: steps in one job run together). */
export function stepPill(job: JobView): Pill {
  switch (job.state) {
    case "blocked":
      return { label: "Waiting for a previous step", tone: "grey", outline: true };
    case "queued":
      return { label: "Queued", tone: "grey" };
    case "leased":
      if (job.cancel_requested) return { label: "Stopping", tone: "blue" };
      return {
        label: job.attempt > 1 ? `Running, attempt ${job.attempt}` : "Running",
        tone: "blue",
      };
    case "succeeded":
      return { label: "Done", tone: "green" };
    case "failed":
      return { label: "Failed", tone: "red", alarm: true };
    case "skipped":
      return { label: "Skipped: a previous step failed", tone: "grey", struck: true, alarm: true };
    case "cancelled":
      return { label: "Cancelled", tone: "grey" };
  }
}

export function taskPill(status: TaskStatus): Pill {
  switch (status) {
    case "completed":
      return { label: "Done", tone: "green" };
    case "cached":
      return { label: "Reused", tone: "green", outline: true };
    case "failed":
      return { label: "Failed", tone: "red", alarm: true };
    case "aborted":
      return { label: "Stopped", tone: "grey" };
    case "other":
      return { label: "Other", tone: "grey" };
  }
}

/**
 * An agent's pill. The server decides `status` with the database's clock;
 * an online agent holding a lease is Busy.
 */
export function agentPill(agent: Pick<AgentView, "status" | "current_jobs">): Pill {
  switch (agent.status) {
    case "online":
      return agent.current_jobs.length > 0
        ? { label: "Busy", tone: "green" }
        : { label: "Online", tone: "green", outline: true };
    case "offline":
      return { label: "Offline", tone: "grey" };
    case "never_connected":
      return { label: "Never connected", tone: "grey", outline: true };
  }
}

/** "1 of 2 steps done", "2 steps done", "No steps". */
export function stepProgress(steps: RunSummary["steps"]): string {
  if (steps.total === 0) return "No steps";
  if (steps.succeeded === steps.total)
    return steps.total === 1 ? "1 step done" : `${steps.total} steps done`;
  return `${steps.succeeded} of ${steps.total} steps done`;
}

/** The job running each step: canvas node id → job. */
export function jobOfStep(jobs: JobView[]): Map<string, JobView> {
  const map = new Map<string, JobView>();
  for (const job of jobs) for (const node of job.nodes) map.set(node, job);
  return map;
}

/** "45 s", "3 min", "1 h 5 min" between two times, or until `now`. */
export function duration(from: string, to: string | null, now: Date = new Date()): string {
  const end = to ? new Date(to) : now;
  return spanInWords(Math.round((end.getTime() - new Date(from).getTime()) / 1000));
}

/** "45 s", "3 min", "1 h 5 min": a number of seconds, as people say it. */
export function spanInWords(totalSeconds: number): string {
  const seconds = Math.max(0, totalSeconds);
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest === 0 ? `${hours} h` : `${hours} h ${rest} min`;
}

/** A run's title: "QC v3", or its id for runs launched without a pipeline. */
export function runTitle(run: {
  run_id: string;
  pipeline_name: string | null;
  pipeline_version: number | null;
}): string {
  return run.pipeline_name
    ? `${run.pipeline_name} v${run.pipeline_version}`
    : `Run ${run.run_id.slice(0, 8)}`;
}

/**
 * "took 5 s", "stopped after 3 min" or "running for 12 s": a cancelled
 * run didn't take that long to do its work, it was stopped.
 */
export function elapsed(
  item: { state: string; created_at: string; finished_at: string | null },
  now: Date = new Date(),
): string {
  const span = duration(item.created_at, item.finished_at, now);
  if (!item.finished_at) return `running for ${span}`;
  return item.state === "cancelled" ? `stopped after ${span}` : `took ${span}`;
}

/** The last part of a path: what a person recognises a file by. */
export function fileName(uri: string): string {
  return uri.slice(uri.lastIndexOf("/") + 1) || uri;
}
