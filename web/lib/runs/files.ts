/**
 * A run's reports and logs (docs/design/reports.md §5): which step has
 * which, how each is labelled, and the end of a log. Pure functions, so
 * every rule has a test.
 */
import type { JobView, RunFileView } from "@/lib/api/types";

/** A job's reports, grouped by the step that made them, in step order. */
export function reportsByStep(job: JobView): Map<string, RunFileView[]> {
  const byStep = new Map<string, RunFileView[]>();
  for (const node of job.nodes) byStep.set(node, []);
  for (const file of job.files) {
    if (file.kind !== "report" || !file.node) continue;
    const list = byStep.get(file.node) ?? [];
    list.push(file);
    byStep.set(file.node, list);
  }
  for (const [node, list] of byStep) if (list.length === 0) byStep.delete(node);
  return byStep;
}

/** How many reports each step has, across the run's jobs: for the graph. */
export function reportCounts(jobs: JobView[]): Map<string, number> {
  const counts = new Map<string, number>();
  for (const job of jobs) {
    for (const [node, list] of reportsByStep(job)) counts.set(node, list.length);
  }
  return counts;
}

/**
 * A report's name in a list: the sample for a per-sample report (FastQC's
 * one per sample), otherwise the file name (MultiQC's one report).
 */
export function reportLabel(file: RunFileView): string {
  return file.sample ?? file.name;
}

/**
 * A job's logs, newest attempt first, the console output (which has
 * Nextflow's error summary) before the debug log.
 */
export function logsOf(job: JobView): RunFileView[] {
  const rank = (name: string) => (name === "stdout.log" ? 0 : 1);
  return job.files
    .filter((file) => file.kind === "log")
    .sort((a, b) => b.attempt - a.attempt || rank(a.name) - rank(b.name));
}

/** The last `lines` lines of `text`, and whether anything was left out. */
export function tail(text: string, lines: number): { text: string; cut: boolean } {
  const all = text.replace(/\n$/, "").split("\n");
  if (all.length <= lines) return { text: all.join("\n"), cut: false };
  return { text: all.slice(-lines).join("\n"), cut: true };
}
