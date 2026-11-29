"use client";

import Link from "next/link";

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
import { usePipelines } from "@/lib/api/queries";
import { dateTime, timeAgo } from "@/lib/format";

/**
 * The pipelines list. A query is always in one of three states, and each
 * gets its own screen: loading (placeholder rows), failed (what went wrong
 * and a retry), or loaded (the table, or an empty state).
 */
export function PipelineList() {
  const { data, error, isPending, refetch, isRefetching } = usePipelines();

  if (isPending) {
    return (
      <div className="flex flex-col gap-2" aria-busy="true" aria-label="Loading pipelines">
        {[0, 1, 2].map((row) => (
          <Skeleton key={row} className="h-10" />
        ))}
      </div>
    );
  }

  if (error) {
    return (
      <div role="alert" className="rounded-md border border-destructive/40 p-4 text-sm">
        <p className="font-medium">Couldn&apos;t load pipelines.</p>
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

  if (data.pipelines.length === 0) {
    return (
      <div className="rounded-md border border-dashed p-6 text-sm">
        <p className="font-medium">No pipelines yet.</p>
        <p className="mt-1 text-muted-foreground">
          Start one with New pipeline: drag steps onto the canvas and connect them.
        </p>
      </div>
    );
  }

  return (
    <div className="rounded-lg border">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead>Name</TableHead>
            <TableHead>Latest version</TableHead>
            <TableHead>Saved</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {data.pipelines.map((pipeline) => (
            <TableRow key={pipeline.id}>
              <TableCell className="font-medium">
                <Link href={`/pipelines/${pipeline.id}`} className="hover:underline">
                  {pipeline.name}
                </Link>
              </TableCell>
              <TableCell className="text-muted-foreground">v{pipeline.latest_version}</TableCell>
              <TableCell className="text-muted-foreground">
                <time dateTime={pipeline.updated_at} title={dateTime(pipeline.updated_at)}>
                  {timeAgo(pipeline.updated_at)}
                </time>
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  );
}
