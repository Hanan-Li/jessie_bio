"use client";

import { keepPreviousData, useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowLeft, Loader2 } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/navigation";
import { useId, useState } from "react";

import { FolderPicker } from "@/components/datasets/folder-picker";
import { SampleGrid } from "@/components/datasets/sample-grid";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { api } from "@/lib/api/client";
import { createInventory, queryKeys, useComputeEnvs, useInventory } from "@/lib/api/queries";
import type {
  AgentView,
  DatasetCheck,
  DatasetCreated,
  InventoryView,
  NewDataset as NewDatasetBody,
} from "@/lib/api/types";
import { useDebounced } from "@/lib/builder/validation";
import {
  datasetBody,
  type Grid,
  gridFromProposal,
  relativePath,
  unusedFiles,
} from "@/lib/datasets/grid";
import { agentPill } from "@/lib/runs/states";

/**
 * The samplesheet builder (docs/design/samplesheets.md §1): pick a folder on
 * an agent's machine, have the agent scan it, pair the files into samples,
 * add metadata, and create the dataset. The files never leave that machine.
 */
export function NewDataset() {
  const envs = useComputeEnvs();
  const agents = envs.data?.compute_envs.flatMap((env) => env.agents) ?? [];
  const [agentId, setAgentId] = useState<string | undefined>(undefined);
  // Until one is picked: the first agent that can browse and is online.
  const agent =
    agents.find((a) => a.id === agentId) ??
    agents.find((a) => a.data_roots !== null && a.status === "online") ??
    agents.find((a) => a.data_roots !== null);
  const [rootChoice, setRootChoice] = useState<string | undefined>(undefined);
  const roots = agent?.data_roots ?? [];
  const root = rootChoice !== undefined && roots.includes(rootChoice) ? rootChoice : roots[0];
  const [path, setPath] = useState("");
  const [scanId, setScanId] = useState<string | undefined>(undefined);
  const agentFieldId = useId();
  const rootFieldId = useId();

  const startScan = useMutation({
    mutationFn: () => createInventory({ agent_id: agent!.id, kind: "scan", root: root!, path }),
    onSuccess: (created) => setScanId(created.inventory_id),
  });

  /** Changing where the files are starts over. */
  const pick = (change: () => void) => {
    change();
    setPath("");
    setScanId(undefined);
  };

  return (
    <div className="max-w-6xl space-y-8">
      <header className="space-y-2">
        <Link
          href="/datasets"
          className="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
        >
          <ArrowLeft className="size-4" aria-hidden /> Datasets
        </Link>
        <h1 className="text-xl font-semibold">New dataset</h1>
        <p className="text-sm text-muted-foreground">
          Choose a folder on the machine that holds your FASTQ files. The agent there reads them;
          only their names, sizes and digests come here.
        </p>
      </header>

      <section className="space-y-3">
        <h2 className="font-medium">1. Where are the files?</h2>
        {envs.isPending ? (
          <p className="text-sm text-muted-foreground">Loading agents…</p>
        ) : agents.length === 0 ? (
          <p className="text-sm">There are no agents yet. Add one on the Compute page first.</p>
        ) : (
          <>
            <div className="grid gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor={agentFieldId}>Agent with the files</Label>
                <Select value={agent?.id} onValueChange={(id) => pick(() => setAgentId(id))}>
                  <SelectTrigger id={agentFieldId} className="w-full">
                    <SelectValue placeholder="Choose an agent" />
                  </SelectTrigger>
                  <SelectContent>
                    {envs.data?.compute_envs
                      .filter((env) => env.agents.length > 0)
                      .map((env) => (
                        <SelectGroup key={env.id}>
                          <SelectLabel>{env.id}</SelectLabel>
                          {env.agents.map((a) => (
                            <SelectItem key={a.id} value={a.id} disabled={a.data_roots === null}>
                              {a.name}
                              <span className="text-muted-foreground">
                                {a.data_roots === null ? "can't browse yet" : agentPill(a).label}
                              </span>
                            </SelectItem>
                          ))}
                        </SelectGroup>
                      ))}
                  </SelectContent>
                </Select>
              </div>
              {roots.length > 1 && (
                <div className="space-y-1.5">
                  <Label htmlFor={rootFieldId}>Data folder</Label>
                  <Select value={root} onValueChange={(r) => pick(() => setRootChoice(r))}>
                    <SelectTrigger id={rootFieldId} className="w-full font-mono text-xs">
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      {roots.map((r) => (
                        <SelectItem key={r} value={r} className="font-mono text-xs">
                          {r}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                </div>
              )}
            </div>
            {!agent ? (
              <CantBrowse />
            ) : (
              <>
                {agent.status !== "online" && <Offline agent={agent} />}
                {root && (
                  <FolderPicker
                    agentId={agent.id}
                    agentName={agent.name}
                    root={root}
                    path={path}
                    onOpen={(next) => {
                      setPath(next);
                      setScanId(undefined);
                    }}
                    onScan={() => startScan.mutate()}
                    scanning={startScan.isPending}
                  />
                )}
                {startScan.error && (
                  <p role="alert" className="text-sm text-destructive">
                    {startScan.error.message}
                  </p>
                )}
              </>
            )}
          </>
        )}
      </section>

      {scanId && agent && (
        <ScanResult
          key={scanId}
          scanId={scanId}
          agent={agent}
          onRescan={() => startScan.mutate()}
        />
      )}
    </div>
  );
}

function CantBrowse() {
  return (
    <p className="text-sm">
      None of the agents can browse folders yet. Start (or upgrade) an agent with at least one{" "}
      <code className="font-mono text-xs">--data-root</code>, the folders it may read.
    </p>
  );
}

function Offline({ agent }: { agent: AgentView }) {
  return (
    <p className="text-sm text-amber-700 dark:text-amber-400">
      {agent.name} is {agent.status === "offline" ? "offline" : "not connected"}: it has to be
      running to read its folders.
    </p>
  );
}

/** Step 2 and 3: the scan's progress, then the grid. */
function ScanResult({
  scanId,
  agent,
  onRescan,
}: {
  scanId: string;
  agent: AgentView;
  onRescan: () => void;
}) {
  const scan = useInventory(scanId);
  const view = scan.data;

  if (!view || view.state === "queued" || view.state === "leased") {
    return (
      <section className="space-y-2" aria-live="polite">
        <h2 className="font-medium">2. Scanning</h2>
        <p className="flex items-center gap-2 text-sm text-muted-foreground">
          <Loader2 className="size-4 animate-spin" aria-hidden />
          {view?.state === "leased"
            ? (view.progress ?? "Looking for FASTQ files…")
            : `Waiting for ${agent.name}…`}
        </p>
        <p className="text-xs text-muted-foreground">
          Each file is read once to compute its digest, which takes about a minute per 30 GB. Files
          scanned before are remembered.
        </p>
      </section>
    );
  }
  if (view.state === "failed" || !view.scan) {
    return (
      <section className="space-y-2">
        <h2 className="font-medium">2. Scanning</h2>
        <div role="alert" className="rounded-md border border-destructive/40 p-4 text-sm">
          <p className="font-medium">The scan didn&apos;t finish.</p>
          <p className="mt-1 text-muted-foreground">{view.error}</p>
          <Button variant="outline" size="sm" className="mt-3" onClick={onRescan}>
            Try again
          </Button>
        </div>
      </section>
    );
  }
  if (view.scan.files.length === 0) {
    return (
      <section className="space-y-2">
        <h2 className="font-medium">2. Scanning</h2>
        <p className="text-sm">
          No FASTQ files in this folder or its subfolders. Choose another folder.
        </p>
      </section>
    );
  }
  return <Samples view={view} agent={agent} />;
}

/** Step 3: the grid, the problems, the name, create. */
function Samples({ view, agent }: { view: InventoryView; agent: AgentView }) {
  const scan = view.scan!;
  const folder = view.path === "" ? view.root : `${view.root}/${view.path}`;
  // The proposal is where the grid starts; the first edit makes it ours.
  const [edited, setEdited] = useState<Grid | undefined>(undefined);
  const grid = edited ?? gridFromProposal(scan.proposed);
  const [name, setName] = useState(view.path.split("/").pop() || "");
  const nameId = useId();
  const router = useRouter();
  const queryClient = useQueryClient();

  const body = datasetBody(name, agent.id, grid);
  const check = useCheck(body);
  const unused = unusedFiles(grid, scan.files);

  const create = useMutation({
    mutationFn: () => api<DatasetCreated>("/api/datasets", { method: "POST", body }),
    onSuccess: async (created) => {
      await queryClient.invalidateQueries({ queryKey: queryKeys.datasets });
      router.push(`/datasets/${created.dataset_id}`);
    },
  });

  const errors = check.data?.errors ?? [];
  const warnings = [...scan.proposed.warnings, ...(check.data?.warnings ?? [])];
  const included = body.samples.length;

  return (
    <>
      <section className="space-y-3">
        <h2 className="font-medium">2. Samples</h2>
        <p className="text-sm text-muted-foreground">
          {scan.files.length} FASTQ file{scan.files.length === 1 ? "" : "s"} in{" "}
          <span className="font-mono text-xs">{folder}</span>, paired into samples by their names (
          {grid.paired ? "paired-end" : "single-end"}). Check the pairs, rename samples, and fill in
          the columns: a <span className="font-medium">condition</span> column is what a
          differential expression step compares.
          {scan.truncated && " The scan stopped early: some files were left out."}
        </p>
        <SampleGrid grid={grid} files={scan.files} folder={folder} onChange={setEdited} />
        {unused.length > 0 && (
          <details className="text-sm">
            <summary className="cursor-pointer text-muted-foreground">
              {unused.length} file{unused.length === 1 ? " is" : "s are"} in no sample
            </summary>
            <ul className="mt-2 space-y-0.5 font-mono text-xs text-muted-foreground">
              {unused.map((file) => (
                <li key={file.file_id}>{relativePath(file.path, folder)}</li>
              ))}
            </ul>
          </details>
        )}
      </section>

      <section className="space-y-3">
        <h2 className="font-medium">3. Create</h2>
        <Problems errors={errors} warnings={warnings} checking={check.isFetching} />
        <div className="flex flex-wrap items-end gap-3">
          <div className="space-y-1.5">
            <Label htmlFor={nameId}>Dataset name</Label>
            <Input
              id={nameId}
              value={name}
              className="w-72"
              placeholder="My experiment"
              onChange={(event) => setName(event.target.value)}
            />
          </div>
          <Button
            onClick={() => create.mutate()}
            disabled={create.isPending || errors.length > 0 || included === 0 || name.trim() === ""}
          >
            Create dataset with {included} sample{included === 1 ? "" : "s"}
          </Button>
        </div>
        {create.error && (
          <p role="alert" className="text-sm text-destructive">
            {create.error.message}
          </p>
        )}
      </section>
    </>
  );
}

/**
 * The API's verdict on the grid as it stands, asked 400 ms after the last
 * edit (the same checks create makes). The dataset's name is left out:
 * it's filled in last, and "needs a name" shouldn't nag meanwhile.
 */
function useCheck(body: NewDatasetBody) {
  const settled = useDebounced(JSON.stringify({ ...body, name: "-" }), 400);
  return useQuery({
    queryKey: ["dataset-check", settled],
    queryFn: () =>
      api<DatasetCheck>("/api/datasets/check", { method: "POST", body: JSON.parse(settled) }),
    placeholderData: keepPreviousData,
  });
}

function Problems({
  errors,
  warnings,
  checking,
}: {
  errors: string[];
  warnings: string[];
  checking: boolean;
}) {
  if (errors.length === 0 && warnings.length === 0) {
    return (
      <p className="text-sm text-muted-foreground" aria-live="polite">
        {checking ? "Checking…" : "No problems found."}
      </p>
    );
  }
  return (
    <div className="space-y-2 text-sm" aria-live="polite">
      {errors.length > 0 && (
        <div role="alert" className="rounded-md border border-destructive/40 p-3">
          <p className="font-medium">
            Fix {errors.length === 1 ? "this" : `these ${errors.length}`} before creating:
          </p>
          <ul className="mt-1 list-disc pl-5">
            {errors.map((error) => (
              <li key={error}>{error}</li>
            ))}
          </ul>
        </div>
      )}
      {warnings.length > 0 && (
        <div className="rounded-md border border-amber-500/40 p-3">
          <p className="font-medium">Worth a look:</p>
          <ul className="mt-1 list-disc pl-5 text-muted-foreground">
            {warnings.map((warning) => (
              <li key={warning}>{warning}</li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
