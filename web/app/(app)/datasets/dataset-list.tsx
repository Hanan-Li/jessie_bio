"use client";

import Link from "next/link";

import { AddDataset } from "@/components/datasets/add-dataset";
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
import { useDatasets } from "@/lib/api/queries";
import { dateTime, timeAgo } from "@/lib/format";
import { formatBytes } from "@/lib/launch/launch";

/** Every registered dataset, newest first (docs/UX.md §4.6). */
export function DatasetList() {
  const { data, error, isPending, refetch, isRefetching } = useDatasets();

  return (
    <div className="max-w-5xl">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h1 className="text-xl font-semibold">Datasets</h1>
        <AddDataset />
      </div>
      <p className="mt-1 mb-6 text-sm text-muted-foreground">
        Files stay on the machine that holds them; only their names, sizes and digests are kept
        here.
      </p>
      {isPending ? (
        <div className="flex flex-col gap-2" aria-busy="true" aria-label="Loading datasets">
          {[0, 1, 2].map((row) => (
            <Skeleton key={row} className="h-12" />
          ))}
        </div>
      ) : error ? (
        <div role="alert" className="rounded-md border border-destructive/40 p-4 text-sm">
          <p className="font-medium">Couldn&apos;t load datasets.</p>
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
      ) : data.datasets.length === 0 ? (
        <div className="rounded-md border border-dashed p-6 text-sm">
          <p className="font-medium">No datasets yet.</p>
          <p className="mt-1 text-muted-foreground">
            Make one with New dataset: pick a folder on the machine that holds the files.
          </p>
        </div>
      ) : (
        <div className="rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Name</TableHead>
                <TableHead className="text-right">Samples</TableHead>
                <TableHead className="text-right">Files</TableHead>
                <TableHead className="text-right">Size</TableHead>
                <TableHead>Where</TableHead>
                <TableHead>Registered</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {data.datasets.map((dataset) => (
                <TableRow key={dataset.id}>
                  <TableCell className="font-medium">
                    <Link href={`/datasets/${dataset.id}`} className="hover:underline">
                      {dataset.name}
                    </Link>
                  </TableCell>
                  <TableCell className="text-right tabular-nums">{dataset.samples}</TableCell>
                  <TableCell className="text-right tabular-nums">{dataset.files}</TableCell>
                  <TableCell className="text-right text-muted-foreground tabular-nums">
                    {formatBytes(dataset.total_size)}
                  </TableCell>
                  <TableCell className="text-muted-foreground">
                    {dataset.location.agent_name}{" "}
                    <span className="text-xs">in {dataset.location.compute_env}</span>
                  </TableCell>
                  <TableCell className="text-muted-foreground">
                    <time dateTime={dataset.created_at} title={dateTime(dataset.created_at)}>
                      {timeAgo(dataset.created_at)}
                    </time>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      )}
    </div>
  );
}
