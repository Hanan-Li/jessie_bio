"use client";

import { ArrowLeft } from "lucide-react";
import Link from "next/link";
import { useParams } from "next/navigation";

import { StatePill } from "@/components/runs/state-pill";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { useDataset } from "@/lib/api/queries";
import type { DatasetRunUse, DatasetView } from "@/lib/api/types";
import { dateTime, timeAgo } from "@/lib/format";
import { formatBytes } from "@/lib/launch/launch";
import { fileName, runPill, runTitle } from "@/lib/runs/states";

/** One dataset (docs/UX.md §4.6): its samples and files, and the runs that used it. */
export function DatasetPage() {
  const { id } = useParams<{ id: string }>();
  const dataset = useDataset(id);

  if (dataset.error) {
    const missing = "status" in dataset.error && dataset.error.status === 404;
    return (
      <div role="alert" className="max-w-xl rounded-md border border-destructive/40 p-4 text-sm">
        <p className="font-medium">
          {missing ? "This dataset doesn't exist." : "Couldn't load the dataset."}
        </p>
        {!missing && <p className="mt-1 text-muted-foreground">{dataset.error.message}</p>}
        <Link href="/datasets" className="mt-3 inline-block underline">
          Back to datasets
        </Link>
      </div>
    );
  }
  if (!dataset.data) {
    return (
      <div className="space-y-3" aria-busy="true" aria-label="Loading the dataset">
        <Skeleton className="h-8 w-64" />
        <Skeleton className="h-48" />
      </div>
    );
  }
  return <DatasetDetails dataset={dataset.data} />;
}

function DatasetDetails({ dataset }: { dataset: DatasetView }) {
  const files = dataset.samples.flatMap((sample) => sample.files);
  const size = files.reduce((total, file) => total + file.size, 0);

  return (
    <div className="max-w-5xl space-y-8">
      <header className="space-y-2">
        <Link
          href="/datasets"
          className="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
        >
          <ArrowLeft className="size-4" aria-hidden /> Datasets
        </Link>
        <h1 className="text-xl font-semibold">{dataset.name}</h1>
        <p className="text-sm text-muted-foreground">
          {dataset.samples.length} sample{dataset.samples.length === 1 ? "" : "s"}, {files.length}{" "}
          file{files.length === 1 ? "" : "s"}, {formatBytes(size)} · on{" "}
          {dataset.location.agent_name} in {dataset.location.compute_env} · registered{" "}
          <time dateTime={dataset.created_at} title={dateTime(dataset.created_at)}>
            {timeAgo(dataset.created_at)}
          </time>
        </p>
      </header>

      <section className="space-y-3">
        <h2 className="font-medium">Samples</h2>
        <div className="rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Sample</TableHead>
                {dataset.columns.map((column) => (
                  <TableHead key={column}>{column}</TableHead>
                ))}
                <TableHead>File</TableHead>
                <TableHead className="text-right">Size</TableHead>
                <TableHead>Digest</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {dataset.samples.flatMap((sample) =>
                sample.files.map((file, index) => (
                  <TableRow key={file.uri}>
                    {/* The sample's name once, spanning its files (R1, R2). */}
                    {index === 0 && (
                      <>
                        <TableCell rowSpan={sample.files.length} className="align-top font-medium">
                          {sample.sample}
                        </TableCell>
                        {dataset.columns.map((column) => (
                          <TableCell
                            key={column}
                            rowSpan={sample.files.length}
                            className="align-top"
                          >
                            {sample.metadata[column] ?? ""}
                          </TableCell>
                        ))}
                      </>
                    )}
                    <TableCell className="font-mono text-xs" title={file.uri}>
                      {fileName(file.uri)}
                    </TableCell>
                    <TableCell className="text-right text-muted-foreground tabular-nums">
                      {formatBytes(file.size)}
                    </TableCell>
                    <TableCell
                      className="font-mono text-xs text-muted-foreground"
                      title={file.digest}
                    >
                      {shortDigest(file.digest)}
                    </TableCell>
                  </TableRow>
                )),
              )}
            </TableBody>
          </Table>
        </div>
        <p className="text-xs text-muted-foreground">
          Paths are on {dataset.location.agent_name}&apos;s disk; hover a file for its full path.
        </p>
      </section>

      <section className="space-y-3">
        <h2 className="font-medium">Runs that used it</h2>
        <RunsUsing uses={dataset.runs} />
      </section>
    </div>
  );
}

/** One row per run, listing each input the dataset filled in it. */
function RunsUsing({ uses }: { uses: DatasetRunUse[] }) {
  if (uses.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        No run has used it yet. Choose it as an input when you run a pipeline.
      </p>
    );
  }
  const runs = new Map<string, { run: DatasetRunUse; inputs: string[] }>();
  for (const use of uses) {
    const entry = runs.get(use.run_id) ?? { run: use, inputs: [] };
    entry.inputs.push(use.input.replace("__", " "));
    runs.set(use.run_id, entry);
  }
  return (
    <div className="rounded-lg border">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead>Run</TableHead>
            <TableHead>State</TableHead>
            <TableHead>As input</TableHead>
            <TableHead>Started</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {[...runs.values()].map(({ run, inputs }) => (
            <TableRow key={run.run_id}>
              <TableCell className="font-medium">
                <Link href={`/runs/${run.run_id}`} className="hover:underline">
                  {runTitle(run)}
                </Link>
              </TableCell>
              <TableCell>
                {/* Only the run's stored state is here, not its jobs'. */}
                <StatePill pill={runPill(run.state, { anyRunning: run.state === "running" })} />
              </TableCell>
              <TableCell className="text-muted-foreground">{inputs.join(", ")}</TableCell>
              <TableCell className="text-muted-foreground">
                <time dateTime={run.created_at} title={dateTime(run.created_at)}>
                  {timeAgo(run.created_at)}
                </time>
              </TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  );
}

/** "sha256:3f2a…9c1d": enough to compare by eye, the whole on hover. */
function shortDigest(digest: string): string {
  const [algorithm, hex] = digest.includes(":") ? digest.split(":", 2) : ["", digest];
  const short = hex.length > 12 ? `${hex.slice(0, 8)}…${hex.slice(-4)}` : hex;
  return algorithm ? `${algorithm}:${short}` : short;
}
