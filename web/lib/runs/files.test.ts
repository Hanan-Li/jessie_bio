import { describe, expect, it } from "vitest";

import type { JobView, RunFileView } from "@/lib/api/types";

import { logsOf, reportCounts, reportLabel, reportsByStep, tail } from "./files";

function file(overrides: Partial<RunFileView>): RunFileView {
  return {
    id: "f",
    kind: "report",
    attempt: 1,
    node: "fastqc_1",
    output: "html",
    sample: null,
    name: "report.html",
    media_type: "text/html; charset=utf-8",
    size: 10,
    ...overrides,
  };
}

function job(nodes: string[], files: RunFileView[]): JobView {
  return {
    index: 0,
    nodes,
    state: "succeeded",
    created_at: "2026-12-14T05:00:00.000Z",
    finished_at: null,
    attempt: 1,
    agent_id: null,
    cancel_requested: false,
    progress: null,
    failure_reason: null,
    tasks: [],
    warnings: [],
    outputs: [],
    files,
  };
}

describe("reports", () => {
  it("groups a job's reports by step, in the job's step order, leaving out logs", () => {
    const gut = file({ id: "1", sample: "gut" });
    const multiqc = file({ id: "2", node: "multiqc_1", output: "report" });
    const log = file({ id: "3", kind: "log", node: null, output: null, name: "nextflow.log" });
    const byStep = reportsByStep(job(["multiqc_1", "fastqc_1"], [gut, multiqc, log]));
    expect([...byStep.keys()]).toEqual(["multiqc_1", "fastqc_1"]);
    expect(byStep.get("fastqc_1")).toEqual([gut]);
  });

  it("leaves out steps without reports", () => {
    expect(reportsByStep(job(["fastqc_1"], [])).size).toBe(0);
  });

  it("counts reports per step across jobs", () => {
    const counts = reportCounts([
      job(["fastqc_1"], [file({ id: "1", sample: "a" }), file({ id: "2", sample: "b" })]),
      job(["multiqc_1"], [file({ id: "3", node: "multiqc_1" })]),
    ]);
    expect(Object.fromEntries(counts)).toEqual({ fastqc_1: 2, multiqc_1: 1 });
  });

  it("labels per-sample reports by sample, the rest by file name", () => {
    expect(reportLabel(file({ sample: "gut" }))).toBe("gut");
    expect(reportLabel(file({ name: "multiqc_report.html" }))).toBe("multiqc_report.html");
  });
});

describe("logs", () => {
  it("lists the newest attempt first, console output before the debug log", () => {
    const log = (attempt: number, name: string) =>
      file({ id: `${attempt}${name}`, kind: "log", node: null, output: null, attempt, name });
    const logs = logsOf(
      job(
        ["fastqc_1"],
        [log(1, "stdout.log"), log(2, "nextflow.log"), log(2, "stdout.log"), file({})],
      ),
    );
    expect(logs.map((l) => `${l.attempt} ${l.name}`)).toEqual([
      "2 stdout.log",
      "2 nextflow.log",
      "1 stdout.log",
    ]);
  });

  it("keeps the last lines of a log and says when it cut", () => {
    expect(tail("a\nb\nc\n", 2)).toEqual({ text: "b\nc", cut: true });
    expect(tail("a\nb\n", 5)).toEqual({ text: "a\nb", cut: false });
  });
});
