"use client";

import Link from "next/link";
import { useState } from "react";

import { StatePill } from "@/components/runs/state-pill";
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
import { useRuns } from "@/lib/api/queries";
import type { RunState } from "@/lib/api/types";
import { dateTime, timeAgo } from "@/lib/format";
import { elapsed, runPillOfSummary, runTitle, stepProgress } from "@/lib/runs/states";
import { cn } from "@/lib/utils";

const FILTERS: { state: RunState | undefined; label: string }[] = [
  { state: undefined, label: "All" },
  { state: "running", label: "Running" },
  { state: "succeeded", label: "Succeeded" },
  { state: "failed", label: "Failed" },
  { state: "cancelled", label: "Cancelled" },
];

/** Every run, newest first (docs/UX.md §4.2), filtered by state. */
export function RunList() {
  const [state, setState] = useState<RunState | undefined>(undefined);
  return (
    <div className="space-y-4">
      <div role="group" aria-label="Show runs" className="flex gap-1">
        {FILTERS.map((filter) => (
          <Button
            key={filter.label}
            size="sm"
            variant={filter.state === state ? "secondary" : "ghost"}
            aria-pressed={filter.state === state}
            onClick={() => setState(filter.state)}
          >
            {filter.label}
          </Button>
        ))}
      </div>
      <RunTable state={state} />
    </div>
  );
}

function RunTable({ state }: { state: RunState | undefined }) {
  const { data, error, isPending, refetch, isRefetching } = useRuns(state);

  if (isPending) {
    return (
      <div className="flex flex-col gap-2" aria-busy="true" aria-label="Loading runs">
        {[0, 1, 2].map((row) => (
          <Skeleton key={row} className="h-12" />
        ))}
      </div>
    );
  }
  if (error) {
    return (
      <div role="alert" className="rounded-md border border-destructive/40 p-4 text-sm">
        <p className="font-medium">Couldn&apos;t load runs.</p>
        <p className="mt-1 text-muted-foreground">{error.message}</p>
        <Button
          variant="outline"
          size="sm"
          className="mt-3"
          onClick={() => refetch()}
          disabled={isRefetching}
        >
          Try again
        </Button>
      </div>
    );
  }
  if (data.runs.length === 0) {
    return (
      <div className="rounded-md border border-dashed p-6 text-sm">
        <p className="font-medium">{state ? `No ${state} runs.` : "No runs yet."}</p>
        {!state && (
          <p className="mt-1 text-muted-foreground">
            Open a pipeline and press Run to start one.{" "}
            <Link href="/pipelines" className="underline">
              Pipelines
            </Link>
          </p>
        )}
      </div>
    );
  }

  return (
    <div className="rounded-lg border">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead>Run</TableHead>
            <TableHead>State</TableHead>
            <TableHead>Progress</TableHead>
            <TableHead>Data</TableHead>
            <TableHead>Where</TableHead>
            <TableHead>Started</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {data.runs.map((run) => (
            <TableRow key={run.run_id}>
              <TableCell className="font-medium">
                <Link href={`/runs/${run.run_id}`} className="hover:underline">
                  {runTitle(run)}
                </Link>
              </TableCell>
              <TableCell>
                <StatePill pill={runPillOfSummary(run)} />
              </TableCell>
              <TableCell className="text-muted-foreground">
                <span className={cn(run.steps.failed > 0 && "text-destructive")}>
                  {stepProgress(run.steps)}
                  {run.steps.failed > 0 && `, ${run.steps.failed} failed`}
                </span>
              </TableCell>
              <TableCell className="max-w-56 truncate text-muted-foreground">
                {[...new Set(run.datasets.map((d) => d.name))].join(", ") || "None"}
              </TableCell>
              <TableCell className="text-muted-foreground">{run.compute_env ?? "None"}</TableCell>
              <TableCell className="text-muted-foreground">
                <time dateTime={run.created_at} title={dateTime(run.created_at)}>
                  {timeAgo(run.created_at)}
                </time>
                {run.finished_at && <span className="block text-xs">{elapsed(run)}</span>}
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  );
}
