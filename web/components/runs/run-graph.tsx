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
import { useMemo } from "react";

import type { JobView, PipelineVersionView } from "@/lib/api/types";
import { placeMissing } from "@/lib/builder/layout";
import { type Pill, jobOfStep, stepPill } from "@/lib/runs/states";
import { cn } from "@/lib/utils";

import { StatePill } from "./state-pill";

type RunStepData = { spec: string; version: string; pill: Pill | undefined };
type RunStepNode = Node<RunStepData, "runStep">;

const nodeTypes = { runStep: RunStepCard };

/**
 * The pipeline as it was saved, read-only, each step showing its state
 * (docs/UX.md §4.3). Positions come from the saved layout, so it looks
 * like the builder did.
 */
export function RunGraph({ version, jobs }: { version: PipelineVersionView; jobs: JobView[] }) {
  const { nodes, edges } = useMemo(() => {
    const layout = placeMissing(version.canvas, version.layout ?? {});
    const byStep = jobOfStep(jobs);
    const nodes: RunStepNode[] = version.canvas.nodes.map((node) => {
      const job = byStep.get(node.id);
      return {
        id: node.id,
        type: "runStep",
        position: layout[node.id] ?? { x: 0, y: 0 },
        data: { spec: node.spec, version: node.version, pill: job && stepPill(job) },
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
  }, [version, jobs]);

  return (
    <ReactFlow
      nodes={nodes}
      edges={edges}
      nodeTypes={nodeTypes}
      nodesDraggable={false}
      nodesConnectable={false}
      elementsSelectable={false}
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
        "w-56 rounded-lg border bg-card p-3 text-card-foreground shadow-sm",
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
      {data.pill ? (
        <StatePill pill={data.pill} />
      ) : (
        <span className="text-xs text-muted-foreground">Not in this run</span>
      )}
      <Handle type="source" position={Position.Right} className="opacity-0" />
    </div>
  );
}
