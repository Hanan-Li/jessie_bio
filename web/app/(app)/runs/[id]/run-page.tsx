"use client";

import { useMutation, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft } from "lucide-react";
import Link from "next/link";
import { useParams } from "next/navigation";

import { RunGraph } from "@/components/runs/run-graph";
import { Logs, Reports } from "@/components/runs/run-files";
import { StatePill } from "@/components/runs/state-pill";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { api } from "@/lib/api/client";
import { queryKeys, useDatasets, usePipelineVersion, useRun } from "@/lib/api/queries";
import type { JobView, RunView } from "@/lib/api/types";
import { dateTime, timeAgo } from "@/lib/format";
import { formatBytes } from "@/lib/launch/launch";
import { elapsed, fileName, runPillOfView, runTitle, stepPill, taskPill } from "@/lib/runs/states";

/**
 * One run (docs/UX.md §4.3): the graph, each step's state, tasks, outputs,
 * reports and logs (docs/design/reports.md §5).
 */
export function RunPage() {
  const { id } = useParams<{ id: string }>();
  const run = useRun(id);

  if (run.error) {
    const missing = "status" in run.error && run.error.status === 404;
    return (
      <div role="alert" className="max-w-xl rounded-md border border-destructive/40 p-4 text-sm">
        <p className="font-medium">
          {missing ? "This run doesn't exist." : "Couldn't load the run."}
        </p>
        {!missing && <p className="mt-1 text-muted-foreground">{run.error.message}</p>}
        <Link href="/runs" className="mt-3 inline-block underline">
          Back to runs
        </Link>
      </div>
    );
  }
  if (!run.data) {
    return (
      <div className="space-y-3" aria-busy="true" aria-label="Loading the run">
        <Skeleton className="h-8 w-64" />
        <Skeleton className="h-72" />
      </div>
    );
  }
  return <RunDetails run={run.data} />;
}

function RunDetails({ run }: { run: RunView }) {
  const version = usePipelineVersion(run.pipeline_version_id ?? undefined);
  const datasets = useDatasets();
  const datasetName = (id: string) =>
    datasets.data?.datasets.find((d) => d.id === id)?.name ?? id.slice(0, 8);

  return (
    <div className="max-w-6xl space-y-6">
      <header className="space-y-2">
        <Link
          href="/runs"
          className="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
        >
          <ArrowLeft className="size-4" aria-hidden /> Runs
        </Link>
        <div className="flex flex-wrap items-center gap-3">
          <h1 className="text-xl font-semibold">
            {run.pipeline_id ? (
              <Link
                href={`/pipelines/${run.pipeline_id}?version=${run.pipeline_version}`}
                className="hover:underline"
                title="Open this version in the builder"
              >
                {runTitle(run)}
              </Link>
            ) : (
              runTitle(run)
            )}
          </h1>
          <StatePill pill={runPillOfView(run)} />
          {run.state === "running" && <CancelButton runId={run.run_id} />}
        </div>
        <p className="text-sm text-muted-foreground">
          {run.compute_env ?? "No environment"} · started{" "}
          <time dateTime={run.created_at} title={dateTime(run.created_at)}>
            {timeAgo(run.created_at)}
          </time>{" "}
          · {elapsed(run)}
        </p>
        {Object.keys(run.inputs).length > 0 && (
          <p className="text-sm text-muted-foreground">
            Data:{" "}
            {Object.entries(run.inputs)
              .map(([input, dataset]) => `${datasetName(dataset)} (${input.replace("__", " ")})`)
              .join(", ")}
          </p>
        )}
      </header>

      {version.data && (
        <section aria-label="Pipeline graph" className="h-72 rounded-lg border">
          <RunGraph
            version={version.data}
            jobs={run.jobs}
            onSelectJob={(index) =>
              document
                .getElementById(jobCardId(index))
                ?.scrollIntoView({ behavior: "smooth", block: "start" })
            }
          />
        </section>
      )}

      <section className="space-y-4">
        <h2 className="font-medium">Steps</h2>
        {run.jobs.map((job) => (
          <JobCard key={job.index} job={job} multiple={run.jobs.length > 1} />
        ))}
      </section>
    </div>
  );
}

/**
 * Steps in one job run together as one Nextflow run (docs/UX.md §5.1), so
 * they share a card: one state, one set of tasks and outputs.
 */
function JobCard({ job, multiple }: { job: JobView; multiple: boolean }) {
  return (
    // `scroll-mt`: room above the card when the graph scrolls to it.
    <div id={jobCardId(job.index)} className="scroll-mt-4 space-y-3 rounded-lg border p-4">
      <div className="flex flex-wrap items-center gap-3">
        <h3 className="font-medium">{job.nodes.join(", ") || `Job ${job.index + 1}`}</h3>
        <StatePill pill={stepPill(job)} />
        <span className="text-xs text-muted-foreground">
          {multiple && `Job ${job.index + 1} · `}
          {/* A job's `created_at` is the launch, so its queue wait is in any
              duration from it: say when it finished instead. */}
          {job.finished_at
            ? `finished ${timeAgo(job.finished_at)}`
            : job.state === "leased"
              ? job.progress
              : null}
        </span>
      </div>
      {job.failure_reason && (
        <p role="alert" className="text-sm text-destructive">
          {job.failure_reason}
        </p>
      )}
      {job.warnings.map((warning) => (
        <p key={warning} className="text-xs text-amber-700 dark:text-amber-400">
          {warning}
        </p>
      ))}
      <Logs job={job} />
      <Reports job={job} />
      {job.tasks.length > 0 && (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Task</TableHead>
              <TableHead>State</TableHead>
              <TableHead>Exit</TableHead>
              <TableHead>Time</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {job.tasks.map((task) => (
              <TableRow key={task.name}>
                <TableCell className="font-mono text-xs">{task.name}</TableCell>
                <TableCell>
                  <StatePill pill={taskPill(task.status)} />
                </TableCell>
                <TableCell className="text-muted-foreground">{task.exit_code ?? ""}</TableCell>
                <TableCell className="text-muted-foreground">
                  {task.duration_ms !== null ? `${(task.duration_ms / 1000).toFixed(1)} s` : ""}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
      {job.outputs.length > 0 && (
        <details>
          <summary className="cursor-pointer text-sm">
            {job.outputs.length} output file{job.outputs.length === 1 ? "" : "s"}, on the
            agent&apos;s disk
          </summary>
          <Table className="mt-2">
            <TableHeader>
              <TableRow>
                <TableHead>Output</TableHead>
                <TableHead>Sample</TableHead>
                <TableHead>File</TableHead>
                <TableHead>Size</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {job.outputs.map((output) => (
                <TableRow key={output.uri}>
                  <TableCell>{output.name.replace("__", " ")}</TableCell>
                  <TableCell className="text-muted-foreground">{output.sample ?? "All"}</TableCell>
                  {/* Full paths are long and alike: the name, the rest on hover. */}
                  <TableCell
                    className="font-mono text-xs"
                    title={`${output.uri}\n${output.digest}`}
                  >
                    {fileName(output.uri)}
                  </TableCell>
                  <TableCell className="text-muted-foreground">
                    {formatBytes(output.size)}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </details>
      )}
    </div>
  );
}

/** The element id of a job's card, which the graph scrolls to. */
function jobCardId(index: number): string {
  return `job-${index}`;
}

/** Cancel asks first: it can't be undone, and running steps are stopped. */
function CancelButton({ runId }: { runId: string }) {
  const queryClient = useQueryClient();
  const cancel = useMutation({
    mutationFn: () => api(`/api/runs/${encodeURIComponent(runId)}/cancel`, { method: "POST" }),
    onSettled: () => queryClient.invalidateQueries({ queryKey: queryKeys.allRuns }),
  });
  return (
    <>
      <AlertDialog>
        <AlertDialogTrigger asChild>
          <Button variant="outline" size="sm" disabled={cancel.isPending}>
            {cancel.isPending ? "Cancelling…" : "Cancel run"}
          </Button>
        </AlertDialogTrigger>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Cancel this run?</AlertDialogTitle>
            <AlertDialogDescription>
              Steps that haven&apos;t started won&apos;t run, and running ones are stopped. This
              can&apos;t be undone; you can launch the pipeline again.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep running</AlertDialogCancel>
            <AlertDialogAction onClick={() => cancel.mutate()}>Cancel run</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      {cancel.error && (
        <span role="alert" className="text-xs text-destructive">
          Couldn&apos;t cancel: {cancel.error.message}
        </span>
      )}
    </>
  );
}
