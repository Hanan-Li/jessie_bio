"use client";

import {
  Background,
  Controls,
  Handle,
  Position,
  ReactFlow,
  type Edge,
  type Node,
  type NodeProps,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { FileText } from "lucide-react";
import { useMemo } from "react";

import { useNodeSpecs } from "@/lib/api/queries";
import type { JobView, NodeSpec, PipelineVersionView } from "@/lib/api/types";
import { indexSpecs, specKey } from "@/lib/builder/connect";
import { placeMissing } from "@/lib/builder/layout";
import { reportCounts } from "@/lib/runs/files";
import { type Pill, jobOfStep, stepPill } from "@/lib/runs/states";
import { cn } from "@/lib/utils";

import { StatePill } from "./state-pill";

type RunStepData = {
  spec: string;
  version: string;
  pill: Pill | undefined;
  /** Reports this step made (docs/design/reports.md §5). */
  reports: number;
  /**
   * For a Reference step, which has no job (docs/design/quantification.md
   * §2): the genome it gave the run.
   */
  reference: string | undefined;
};
type RunStepNode = Node<RunStepData, "runStep">;

const nodeTypes = { runStep: RunStepCard };

/**
 * The pipeline as it was saved, read-only, each step showing its state
 * (docs/UX.md §4.3). Positions come from the saved layout, so it looks
 * like the builder did.
 */
export function RunGraph({
  version,
  jobs,
  onSelectJob,
}: {
  version: PipelineVersionView;
  jobs: JobView[];
  /** A step was clicked: show its job (its state, reports and logs). */
  onSelectJob?: (index: number) => void;
}) {
  const byStep = useMemo(() => jobOfStep(jobs), [jobs]);
  const library = useNodeSpecs().data?.specs;
  const { nodes, edges } = useMemo(() => {
    const specs = indexSpecs(library ?? []);
    const layout = placeMissing(version.canvas, version.layout ?? {});
    const reports = reportCounts(jobs);
    const nodes: RunStepNode[] = version.canvas.nodes.map((node) => {
      const job = byStep.get(node.id);
      return {
        id: node.id,
        type: "runStep",
        position: layout[node.id] ?? { x: 0, y: 0 },
        data: {
          spec: node.spec,
          version: node.version,
          pill: job && stepPill(job),
          reports: reports.get(node.id) ?? 0,
          reference: referenceName(specs.get(specKey(node.spec, node.version)), node.params),
        },
      };
    });
    const edges: Edge[] = version.canvas.edges.map((edge) => ({
      id: `${edge.from.node}.${edge.from.port}->${edge.to.node}.${edge.to.port}`,
      source: edge.from.node,
      target: edge.to.node,
      // Data is flowing into a running step.
      animated: byStep.get(edge.to.node)?.state === "leased",
    }));
    return { nodes, edges };
  }, [version, jobs, byStep, library]);

  return (
    <ReactFlow
      nodes={nodes}
      edges={edges}
      nodeTypes={nodeTypes}
      nodesDraggable={false}
      nodesConnectable={false}
      elementsSelectable={false}
      onNodeClick={(_, node) => {
        const job = byStep.get(node.id);
        if (job && onSelectJob) onSelectJob(job.index);
      }}
      fitView
      fitViewOptions={{ maxZoom: 1 }}
      // Follows the operating system's dark mode, like the rest of the app.
      colorMode="system"
      proOptions={{ hideAttribution: true }}
    >
      <Background gap={20} />
      <Controls showInteractive={false} />
    </ReactFlow>
  );
}

function RunStepCard({ id, data }: NodeProps<RunStepNode>) {
  return (
    <div
      className={cn(
        "w-56 cursor-pointer rounded-lg border bg-card p-3 text-card-foreground shadow-sm",
        data.pill?.tone === "red" && "border-destructive",
        data.pill?.tone === "blue" && !data.pill.outline && "border-sky-400",
      )}
    >
      {/* Edges need a handle at each end; nobody can drag from them here. */}
      <Handle type="target" position={Position.Left} className="opacity-0" />
      <div className="font-medium">{data.spec}</div>
      <div className="mb-2 text-xs text-muted-foreground">
        {id} · v{data.version}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {data.pill ? (
          <StatePill pill={data.pill} />
        ) : data.reference ? (
          <span className="text-xs text-muted-foreground">Reference: {data.reference}</span>
        ) : (
          <span className="text-xs text-muted-foreground">Not in this run</span>
        )}
        {data.reports > 0 && (
          <span className="inline-flex items-center gap-1 text-xs text-muted-foreground">
            <FileText className="size-3.5" aria-hidden />
            {data.reports} report{data.reports === 1 ? "" : "s"}
          </span>
        )}
      </div>
      <Handle type="source" position={Position.Right} className="opacity-0" />
    </div>
  );
}

/** The genome a Reference step chose, in words; `undefined` for other steps. */
function referenceName(
  spec: NodeSpec | undefined,
  params: Record<string, unknown> | undefined,
): string | undefined {
  if (spec?.class !== "reference") return undefined;
  const genome = spec.params.find((param) => param.name === "genome");
  if (genome?.type !== "choice") return undefined;
  const chosen = String(params?.genome ?? genome.default);
  return genome.labels[chosen] ?? chosen;
}
