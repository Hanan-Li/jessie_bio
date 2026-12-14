import { describe, expect, it } from "vitest";

import type { JobView, RunSummary } from "@/lib/api/types";

import {
  agentPill,
  duration,
  elapsed,
  fileName,
  jobOfStep,
  runPill,
  runPillOfSummary,
  runTitle,
  spanInWords,
  stepPill,
  stepProgress,
  taskPill,
} from "./states";

function job(overrides: Partial<JobView>): JobView {
  return {
    index: 0,
    nodes: ["fastqc_1"],
    state: "queued",
    created_at: "2026-12-03T05:00:00.000Z",
    finished_at: null,
    attempt: 0,
    agent_id: null,
    cancel_requested: false,
    progress: null,
    failure_reason: null,
    tasks: [],
    warnings: [],
    outputs: [],
    files: [],
    ...overrides,
  };
}

describe("runs", () => {
  it("says when a running run is waiting for an agent", () => {
    expect(runPill("running", { anyRunning: true }).label).toBe("Running");
    expect(runPill("running", { anyRunning: false })).toMatchObject({
      label: "Waiting for an agent",
      outline: true,
    });
  });

  it("says when a cancelled run is still stopping", () => {
    expect(runPill("cancelled", { anyRunning: true }).label).toBe("Stopping");
    expect(runPill("cancelled", { anyRunning: false }).label).toBe("Cancelled");
  });

  it("marks failure with more than colour", () => {
    expect(runPill("failed", { anyRunning: false })).toEqual({
      label: "Failed",
      tone: "red",
      alarm: true,
    });
    expect(runPill("succeeded", { anyRunning: false })).toEqual({
      label: "Succeeded",
      tone: "green",
    });
  });

  it("reads a list row's step counts", () => {
    const row = {
      state: "running",
      steps: { total: 2, succeeded: 0, running: 2, failed: 0 },
    } as RunSummary;
    expect(runPillOfSummary(row).label).toBe("Running");
    expect(stepProgress(row.steps)).toBe("0 of 2 steps done");
    expect(stepProgress({ total: 2, succeeded: 2, running: 0, failed: 0 })).toBe("2 steps done");
    expect(stepProgress({ total: 1, succeeded: 1, running: 0, failed: 0 })).toBe("1 step done");
    expect(stepProgress({ total: 0, succeeded: 0, running: 0, failed: 0 })).toBe("No steps");
  });

  it("titles a run by its pipeline, or its id", () => {
    const run = { run_id: "3edcff0d-85de", pipeline_name: "QC", pipeline_version: 3 };
    expect(runTitle(run)).toBe("QC v3");
    expect(runTitle({ ...run, pipeline_name: null, pipeline_version: null })).toBe("Run 3edcff0d");
  });
});

describe("steps", () => {
  it("follows its job's state", () => {
    expect(stepPill(job({ state: "blocked" })).label).toBe("Waiting for a previous step");
    expect(stepPill(job({ state: "queued" })).label).toBe("Queued");
    expect(stepPill(job({ state: "leased", attempt: 1 })).label).toBe("Running");
    expect(stepPill(job({ state: "leased", attempt: 2 })).label).toBe("Running, attempt 2");
    expect(stepPill(job({ state: "leased", cancel_requested: true })).label).toBe("Stopping");
    expect(stepPill(job({ state: "succeeded" })).label).toBe("Done");
    expect(stepPill(job({ state: "skipped" }))).toMatchObject({ struck: true, alarm: true });
  });

  it("maps each step to the job that runs it", () => {
    const first = job({ index: 0, nodes: ["fastqc_1", "multiqc_1"] });
    const second = job({ index: 1, nodes: ["fastqc_2"] });
    const map = jobOfStep([first, second]);
    expect(map.get("multiqc_1")).toBe(first);
    expect(map.get("fastqc_2")).toBe(second);
    expect(map.get("nope")).toBeUndefined();
  });
});

describe("tasks", () => {
  it("names Nextflow's statuses", () => {
    expect(taskPill("completed").label).toBe("Done");
    expect(taskPill("cached")).toMatchObject({ label: "Reused", outline: true });
    expect(taskPill("aborted").label).toBe("Stopped");
  });
});

describe("duration", () => {
  const start = "2026-12-03T05:00:00.000Z";
  it("reads in the largest sensible unit", () => {
    expect(duration(start, "2026-12-03T05:00:45.000Z")).toBe("45 s");
    expect(duration(start, "2026-12-03T05:03:10.000Z")).toBe("3 min");
    expect(duration(start, "2026-12-03T06:05:00.000Z")).toBe("1 h 5 min");
    expect(duration(start, "2026-12-03T07:00:00.000Z")).toBe("2 h");
  });

  it("counts to now while still going", () => {
    expect(duration(start, null, new Date("2026-12-03T05:00:12.000Z"))).toBe("12 s");
  });
});

describe("elapsed", () => {
  const start = "2026-12-03T05:00:00.000Z";
  const end = "2026-12-03T05:00:05.000Z";
  it("says a cancelled run was stopped, not that it took that long", () => {
    expect(elapsed({ state: "succeeded", created_at: start, finished_at: end })).toBe("took 5 s");
    expect(elapsed({ state: "cancelled", created_at: start, finished_at: end })).toBe(
      "stopped after 5 s",
    );
    const now = new Date("2026-12-03T05:00:12.000Z");
    expect(elapsed({ state: "running", created_at: start, finished_at: null }, now)).toBe(
      "running for 12 s",
    );
  });
});

describe("fileName", () => {
  it("keeps the last part of a path", () => {
    expect(fileName("/work/jobs/1/results/gut_fastqc.html")).toBe("gut_fastqc.html");
    expect(fileName("plain.txt")).toBe("plain.txt");
  });
});

describe("agentPill", () => {
  const job = { job_id: "j", run_id: "r" };
  it("says Busy for an online agent holding a job, Online otherwise", () => {
    expect(agentPill({ status: "online", current_jobs: [job] })).toEqual({
      label: "Busy",
      tone: "green",
    });
    expect(agentPill({ status: "online", current_jobs: [] })).toEqual({
      label: "Online",
      tone: "green",
      outline: true,
    });
  });
  it("tells an agent that went away from one that never came", () => {
    expect(agentPill({ status: "offline", current_jobs: [] }).label).toBe("Offline");
    expect(agentPill({ status: "never_connected", current_jobs: [] })).toEqual({
      label: "Never connected",
      tone: "grey",
      outline: true,
    });
  });
});

describe("spanInWords", () => {
  it("says a time limit as people do", () => {
    expect(spanInWords(3600)).toBe("1 h");
    expect(spanInWords(5400)).toBe("1 h 30 min");
    expect(spanInWords(-3)).toBe("0 s");
  });
});
