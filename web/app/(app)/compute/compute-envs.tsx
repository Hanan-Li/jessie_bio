"use client";

import Link from "next/link";

import { AddAgent } from "@/components/compute/add-agent";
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
import { useComputeEnvs } from "@/lib/api/queries";
import type { ComputeEnvView } from "@/lib/api/types";
import { dateTime, timeAgo } from "@/lib/format";
import { agentsInWords, envsByReadiness } from "@/lib/launch/launch";
import { agentPill, spanInWords } from "@/lib/runs/states";

/**
 * Compute environments and their agents (docs/UX.md §4.7). The list
 * refreshes every 15 s, so an agent coming online shows up by itself.
 */
export function ComputeEnvs() {
  const { data, error, isPending, refetch, isRefetching } = useComputeEnvs();

  return (
    <div className="max-w-5xl">
      <h1 className="text-xl font-semibold">Compute</h1>
      <p className="mt-1 mb-6 text-sm text-muted-foreground">
        Where runs happen. Each environment has its agents, the programs on its machines that pick
        up steps and run them.
      </p>
      {isPending ? (
        <div className="flex flex-col gap-2" aria-busy="true" aria-label="Loading compute">
          {[0, 1].map((row) => (
            <Skeleton key={row} className="h-32" />
          ))}
        </div>
      ) : error ? (
        <div role="alert" className="rounded-md border border-destructive/40 p-4 text-sm">
          <p className="font-medium">Couldn&apos;t load compute environments.</p>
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
      ) : data.compute_envs.length === 0 ? (
        <div className="rounded-md border border-dashed p-6 text-sm">
          <p className="font-medium">No compute environments yet.</p>
          <p className="mt-1 text-muted-foreground">
            Create one where the API runs:{" "}
            <code className="font-mono text-xs">
              cargo run -p api -- create-compute-env &lt;name&gt; --nextflow-version 26.10.5
            </code>
          </p>
        </div>
      ) : (
        <div className="space-y-6">
          {envsByReadiness(data.compute_envs).map((env) => (
            <EnvSection key={env.id} env={env} />
          ))}
        </div>
      )}
    </div>
  );
}

function EnvSection({ env }: { env: ComputeEnvView }) {
  const headingId = `env-${env.id}`;
  return (
    <section aria-labelledby={headingId} className="space-y-3 rounded-lg border p-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <h2 id={headingId} className="font-medium">
          {env.id}
        </h2>
        <span className="text-sm text-muted-foreground">{agentsInWords(env)}</span>
        <div className="ml-auto">
          <AddAgent env={env.id} />
        </div>
      </div>
      <p className="text-sm text-muted-foreground">
        Nextflow {env.nextflow_version} ·{" "}
        {env.time_limit_secs === null
          ? "no time limit"
          : `runs stopped after ${spanInWords(env.time_limit_secs)}`}
      </p>
      {env.agents.length === 0 ? (
        <p className="text-sm">No agents yet. Runs launched here wait until an agent checks in.</p>
      ) : (
        // Fixed columns, so every environment's table lines up with the next.
        <Table className="table-fixed">
          <TableHeader>
            <TableRow>
              <TableHead className="w-1/4">Agent</TableHead>
              <TableHead className="w-36">State</TableHead>
              <TableHead>Running</TableHead>
              <TableHead className="w-24">Version</TableHead>
              <TableHead className="w-36">Last seen</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {env.agents.map((agent) => (
              <TableRow key={agent.id}>
                <TableCell className="truncate font-medium" title={agent.name}>
                  {agent.name}
                </TableCell>
                <TableCell>
                  <StatePill pill={agentPill(agent)} />
                </TableCell>
                <TableCell className="text-muted-foreground">
                  {agent.current_jobs.length === 0
                    ? "Nothing"
                    : agent.current_jobs.map((job, index) => (
                        <span key={job.job_id}>
                          {index > 0 && ", "}
                          <Link href={`/runs/${job.run_id}`} className="underline">
                            Run {job.run_id.slice(0, 8)}
                          </Link>
                        </span>
                      ))}
                </TableCell>
                <TableCell className="font-mono text-xs text-muted-foreground">
                  {agent.agent_version ?? ""}
                </TableCell>
                <TableCell className="text-muted-foreground">
                  {agent.last_seen_at ? (
                    <time dateTime={agent.last_seen_at} title={dateTime(agent.last_seen_at)}>
                      {timeAgo(agent.last_seen_at)}
                    </time>
                  ) : (
                    "Never"
                  )}
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </section>
  );
}
