"use client";

import { useMutation, useQueryClient } from "@tanstack/react-query";
import { CircleAlert, CircleCheck } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { ApiError, api } from "@/lib/api/client";
import { queryKeys, useComputeEnvs, useDatasets, usePipelineVersion } from "@/lib/api/queries";
import type {
  ComputeEnvView,
  DatasetSummary,
  LaunchProblemDetail,
  LaunchRequest,
  Launched,
  PipelineVersionView,
} from "@/lib/api/types";
import { typeInWords } from "@/lib/builder/words";
import {
  type RunInput,
  agentsInWords,
  datasetInWords,
  datasetUnavailable,
  defaultEnv,
  hasOnlineAgent,
  inputLabel,
  launchBlocker,
  launchProblems,
} from "@/lib/launch/launch";
import { cn } from "cn";

type Step = "where" | "inputs" | "review";
const STEPS: { id: Step; label: string }[] = [
  { id: "where", label: "Where" },
  { id: "inputs", label: "Inputs" },
  { id: "review", label: "Review" },
];

/**
 * Launch a saved pipeline version (docs/UX.md §4.5): where to run, a
 * dataset for each input, then review and launch. Ends on the new run's
 * id until the run page exists (§8 step 8).
 */
export function LaunchDialog({
  versionId,
  open,
  onOpenChange,
}: {
  versionId: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-xl">
        {/* The flow lives inside the content, which unmounts on close, so
            every opening starts fresh at "Where". */}
        <LaunchFlow versionId={versionId} onDone={() => onOpenChange(false)} />
      </DialogContent>
    </Dialog>
  );
}

function LaunchFlow({ versionId, onDone }: { versionId: string; onDone: () => void }) {
  const version = usePipelineVersion(versionId);
  const envs = useComputeEnvs();
  const datasets = useDatasets();

  const failed = version.error ?? envs.error ?? datasets.error;
  if (failed) {
    return (
      <Shell title="Run pipeline" description="Couldn't load what a run needs.">
        <p role="alert" className="text-sm text-destructive">
          {failed.message}
        </p>
      </Shell>
    );
  }
  if (!version.data || !envs.data || !datasets.data) {
    return <Shell title="Run pipeline" description="Loading…" />;
  }
  return (
    <LaunchSteps
      version={version.data}
      envs={envs.data.compute_envs}
      datasets={datasets.data.datasets}
      onDone={onDone}
    />
  );
}

function LaunchSteps({
  version,
  envs,
  datasets,
  onDone,
}: {
  version: PipelineVersionView;
  envs: ComputeEnvView[];
  datasets: DatasetSummary[];
  onDone: () => void;
}) {
  const queryClient = useQueryClient();
  const [step, setStep] = useState<Step>("where");
  const [envId, setEnvId] = useState(() => defaultEnv(envs));
  const [chosen, setChosen] = useState<Record<string, string | undefined>>({});
  const env = envs.find((e) => e.id === envId);
  const inputs = version.run_inputs;

  const launch = useMutation({
    mutationFn: (request: LaunchRequest) =>
      api<Launched>("/api/runs", { method: "POST", body: request }),
    onSuccess: () => {
      // Agents' current jobs change; the runs list will want this too.
      queryClient.invalidateQueries({ queryKey: queryKeys.computeEnvs });
    },
  });
  const rejected =
    launch.error instanceof ApiError && launch.error.code === "invalid_launch"
      ? launchProblems((launch.error.details ?? []) as LaunchProblemDetail[])
      : undefined;

  const title = `Run ${version.pipeline_name} v${version.version}`;

  if (launch.data) {
    return (
      <Shell title="Run launched" description={title}>
        <div className="flex gap-3 text-sm">
          <CircleCheck className="mt-0.5 size-4 shrink-0 text-emerald-600" />
          <div className="space-y-2">
            <p>
              It&apos;s queued, and starts when an agent in <strong>{envId}</strong> picks it up.
            </p>
            <p className="text-muted-foreground">
              The run page comes in a later update. Until then, this is the run&apos;s id:
            </p>
            <code className="block rounded-md bg-muted px-2 py-1.5 font-mono text-xs select-all">
              {launch.data.run_id}
            </code>
          </div>
        </div>
        <DialogFooter>
          <Button onClick={onDone}>Done</Button>
        </DialogFooter>
      </Shell>
    );
  }

  const chooseEnv = (id: string) => {
    setEnvId(id);
    // A dataset elsewhere can't be used in this environment: unpick it.
    setChosen((current) =>
      Object.fromEntries(
        Object.entries(current).filter(([, datasetId]) => {
          const dataset = datasets.find((d) => d.id === datasetId);
          return dataset !== undefined && datasetUnavailable(dataset, id) === null;
        }),
      ),
    );
    launch.reset();
  };

  const blocker = launchBlocker({ env: envId, inputs, chosen });
  const next = step === "where" ? (envId ? null : "Choose where to run") : blocker;
  // Why the step's main button can't be pressed (never disabled silently).
  const note =
    step !== "review"
      ? next
      : (blocker ?? (rejected ? "Go back and change your choices, then launch again" : null));

  return (
    <Shell title={title} description={<StepTrail current={step} />}>
      {step === "where" && <WhereStep envs={envs} envId={envId} onChoose={chooseEnv} />}
      {step === "inputs" && env && (
        <InputsStep
          env={env.id}
          inputs={inputs}
          datasets={datasets}
          chosen={chosen}
          problems={rejected?.byInput ?? {}}
          onChoose={(input, datasetId) => {
            setChosen((current) => ({ ...current, [input]: datasetId }));
            launch.reset();
          }}
        />
      )}
      {step === "review" && env && (
        <ReviewStep
          title={title}
          env={env}
          inputs={inputs}
          datasets={datasets}
          chosen={chosen}
          problems={rejected?.byInput ?? {}}
        />
      )}

      {rejected && rejected.general.length > 0 && <Problems problems={rejected.general} />}
      {launch.error && !rejected && (
        <Problems problems={[`Couldn't launch: ${launch.error.message}`]} />
      )}

      <DialogFooter className="items-center">
        {note && <span className="mr-auto text-xs text-muted-foreground">{note}</span>}
        {step !== "where" && (
          <Button variant="outline" onClick={() => setStep(step === "review" ? "inputs" : "where")}>
            Back
          </Button>
        )}
        {step !== "review" ? (
          <Button
            disabled={next !== null}
            onClick={() => setStep(step === "where" ? "inputs" : "review")}
          >
            Next
          </Button>
        ) : (
          <Button
            disabled={blocker !== null || launch.isPending || rejected !== undefined}
            onClick={() =>
              launch.mutate({
                pipeline_version_id: version.id,
                compute_env: envId!,
                inputs: Object.fromEntries(
                  Object.entries(chosen).filter((entry): entry is [string, string] =>
                    Boolean(entry[1]),
                  ),
                ),
              })
            }
          >
            {launch.isPending ? "Launching…" : "Launch"}
          </Button>
        )}
      </DialogFooter>
    </Shell>
  );
}

function Shell({
  title,
  description,
  children,
}: {
  title: string;
  description: React.ReactNode;
  children?: React.ReactNode;
}) {
  return (
    <>
      <DialogHeader>
        <DialogTitle>{title}</DialogTitle>
        <DialogDescription asChild>
          <div>{description}</div>
        </DialogDescription>
      </DialogHeader>
      {children}
    </>
  );
}

/** "Where › Inputs › Review", the current step in bold. */
function StepTrail({ current }: { current: Step }) {
  return (
    <ol className="flex gap-2 text-xs">
      {STEPS.map((step, index) => (
        <li
          key={step.id}
          aria-current={step.id === current ? "step" : undefined}
          className={cn(step.id === current && "font-medium text-foreground")}
        >
          {index + 1}. {step.label}
          {index < STEPS.length - 1 && <span className="ml-2 text-muted-foreground">›</span>}
        </li>
      ))}
    </ol>
  );
}

function WhereStep({
  envs,
  envId,
  onChoose,
}: {
  envs: ComputeEnvView[];
  envId: string | undefined;
  onChoose: (id: string) => void;
}) {
  if (envs.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        No compute environments yet. Create one on the server with{" "}
        <code className="font-mono text-xs">api create-compute-env</code>, then add an agent to it.
      </p>
    );
  }
  const env = envs.find((e) => e.id === envId);
  return (
    <div className="space-y-3">
      <RadioGroup value={envId} onValueChange={onChoose} aria-label="Compute environment">
        {envs.map((e) => (
          <Label
            key={e.id}
            htmlFor={`env-${e.id}`}
            className="flex cursor-pointer items-center gap-3 rounded-lg border p-3 font-normal has-data-[state=checked]:border-primary"
          >
            <RadioGroupItem value={e.id} id={`env-${e.id}`} />
            <span className="flex-1">
              <span className="block font-medium">{e.id}</span>
              <span className="block text-xs text-muted-foreground">
                Nextflow {e.nextflow_version}
              </span>
            </span>
            <span
              className={cn(
                "text-xs",
                hasOnlineAgent(e)
                  ? "text-emerald-700 dark:text-emerald-400"
                  : "text-muted-foreground",
              )}
            >
              {agentsInWords(e)}
            </span>
          </Label>
        ))}
      </RadioGroup>
      {env && !hasOnlineAgent(env) && (
        <p className="flex gap-2 text-xs text-muted-foreground">
          <CircleAlert className="size-4 shrink-0 text-amber-600" />
          No agent is online in {env.id}. You can still launch: the run waits until one connects.
        </p>
      )}
    </div>
  );
}

function InputsStep({
  env,
  inputs,
  datasets,
  chosen,
  problems,
  onChoose,
}: {
  env: string;
  inputs: RunInput[];
  datasets: DatasetSummary[];
  chosen: Record<string, string | undefined>;
  problems: Record<string, string[]>;
  onChoose: (input: string, datasetId: string) => void;
}) {
  if (inputs.length === 0) {
    return <p className="text-sm text-muted-foreground">This pipeline needs no datasets.</p>;
  }
  if (datasets.length === 0) {
    return (
      <p className="text-sm text-muted-foreground">
        No datasets yet. Register one from the machine that holds the files, with{" "}
        <code className="font-mono text-xs">scripts/register-dataset.sh</code>.
      </p>
    );
  }
  // Usable datasets first; the rest stay listed, greyed, with the reason.
  const sorted = [...datasets].sort(
    (a, b) =>
      Number(datasetUnavailable(a, env) !== null) - Number(datasetUnavailable(b, env) !== null),
  );
  return (
    <div className="space-y-4">
      {inputs.map((input) => {
        const id = `input-${input.name}`;
        const picked = datasets.find((d) => d.id === chosen[input.name]);
        const rowProblems = problems[input.name] ?? [];
        return (
          <div key={input.name} className="space-y-1.5">
            <Label htmlFor={id}>{inputLabel(input)}</Label>
            <p className="text-xs text-muted-foreground">
              {typeInWords(input.type, input.cardinality)}
            </p>
            <Select
              value={chosen[input.name] ?? ""}
              onValueChange={(value) => onChoose(input.name, value)}
            >
              <SelectTrigger
                id={id}
                className="w-full"
                aria-invalid={rowProblems.length > 0 || undefined}
              >
                <SelectValue placeholder="Choose a dataset" />
              </SelectTrigger>
              <SelectContent>
                {sorted.map((dataset) => {
                  const unavailable = datasetUnavailable(dataset, env);
                  return (
                    <SelectItem key={dataset.id} value={dataset.id} disabled={unavailable !== null}>
                      {dataset.name}
                      <span className="text-xs text-muted-foreground">
                        {unavailable ?? datasetInWords(dataset)}
                      </span>
                    </SelectItem>
                  );
                })}
              </SelectContent>
            </Select>
            {picked && rowProblems.length === 0 && (
              <p className="text-xs text-muted-foreground">On {picked.location.agent_name}</p>
            )}
            {rowProblems.map((problem) => (
              <p key={problem} role="alert" className="text-xs text-destructive">
                {problem}
              </p>
            ))}
          </div>
        );
      })}
    </div>
  );
}

function ReviewStep({
  title,
  env,
  inputs,
  datasets,
  chosen,
  problems,
}: {
  title: string;
  env: ComputeEnvView;
  inputs: RunInput[];
  datasets: DatasetSummary[];
  chosen: Record<string, string | undefined>;
  problems: Record<string, string[]>;
}) {
  const rows: [string, React.ReactNode][] = [
    ["Pipeline", title.replace(/^Run /, "")],
    ["Where", `${env.id} (${agentsInWords(env)})`],
    ...inputs.map((input): [string, React.ReactNode] => {
      const dataset = datasets.find((d) => d.id === chosen[input.name]);
      return [
        inputLabel(input),
        <>
          {dataset ? `${dataset.name}: ${datasetInWords(dataset)}` : "None chosen"}
          {(problems[input.name] ?? []).map((problem) => (
            <span key={problem} role="alert" className="block text-xs text-destructive">
              {problem}
            </span>
          ))}
        </>,
      ];
    }),
  ];
  return (
    <dl className="grid grid-cols-[auto_1fr] gap-x-6 gap-y-2 text-sm">
      {rows.map(([term, value]) => (
        <div key={term} className="contents">
          <dt className="text-muted-foreground">{term}</dt>
          <dd>{value}</dd>
        </div>
      ))}
    </dl>
  );
}

function Problems({ problems }: { problems: string[] }) {
  return (
    <div role="alert" className="space-y-1 rounded-md border border-destructive/40 p-3">
      {problems.map((problem) => (
        <p key={problem} className="flex gap-2 text-xs text-destructive">
          <CircleAlert className="size-4 shrink-0" />
          {problem}
        </p>
      ))}
    </div>
  );
}
