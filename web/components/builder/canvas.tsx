"use client";

import {
  Background,
  Controls,
  ReactFlow,
  useReactFlow,
  type Connection,
  type Edge,
  type EdgeChange,
  type NodeChange,
  type OnDelete,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import { useMemo, useState, type DragEvent } from "react";

import type { Position } from "@/lib/api/types";
import { canConnect, specKey } from "@/lib/builder/connect";
import type { Operation } from "@/lib/builder/operations";

import { useBuilder, useBuilderStore, useSpecs } from "./builder-context";
import { STEP_MIME, readDraggedStep } from "./palette";
import { edgeId, useProblems } from "./problems-context";
import { StepCard, type StepNode } from "./step-node";

const nodeTypes = { step: StepCard };

/** What React Flow measured and selected: view state, not part of the draft. */
type ViewState = Record<
  string,
  { measured?: { width: number; height: number }; selected?: boolean }
>;

/**
 * The canvas. The store holds the draft; React Flow only draws it.
 *
 * React Flow reports everything the user does as "changes" (a node moved,
 * an edge selected, …). Changes to the pipeline become store updates:
 * operations for wiring and deleting, positions for moves. Changes that
 * are only about the view (sizes, selection) stay in local state here.
 */
export function BuilderCanvas() {
  const store = useBuilderStore();
  const canvas = useBuilder((s) => s.canvas);
  const layout = useBuilder((s) => s.layout);
  const specs = useSpecs();
  const { screenToFlowPosition } = useReactFlow();
  const [view, setView] = useState<ViewState>({});
  const [selectedEdges, setSelectedEdges] = useState<Set<string>>(new Set());
  const problems = useProblems();

  // `useMemo` rebuilds the lists only when their inputs change, not on
  // every render.
  const nodes: StepNode[] = useMemo(
    () =>
      canvas.nodes.map((node) => ({
        id: node.id,
        type: "step",
        position: layout[node.id] ?? { x: 0, y: 0 },
        data: {
          spec: node.spec,
          version: node.version,
          definition: specs.get(specKey(node.spec, node.version)),
        },
        ...view[node.id],
      })),
    [canvas, layout, specs, view],
  );

  const edges: Edge[] = useMemo(
    () =>
      canvas.edges.map((edge) => {
        const id = edgeId(edge.from, edge.to);
        return {
          id,
          source: edge.from.node,
          sourceHandle: edge.from.port,
          target: edge.to.node,
          targetHandle: edge.to.port,
          selected: selectedEdges.has(id),
          // An edge the server rejects is drawn in red (docs/UX.md §5.2).
          ...(problems.edges.has(id) && {
            style: { stroke: "var(--destructive)", strokeWidth: 2 },
          }),
        };
      }),
    [canvas, selectedEdges, problems],
  );

  function onNodesChange(changes: NodeChange<StepNode>[]) {
    const moved: Record<string, Position> = {};
    const nextView = { ...view };
    let viewChanged = false;
    for (const change of changes) {
      if (change.type === "position" && change.position) moved[change.id] = change.position;
      if (change.type === "dimensions" && change.dimensions) {
        nextView[change.id] = { ...nextView[change.id], measured: change.dimensions };
        viewChanged = true;
      }
      if (change.type === "select") {
        nextView[change.id] = { ...nextView[change.id], selected: change.selected };
        viewChanged = true;
      }
      // "remove" arrives through `onDelete`, as one undo entry.
    }
    if (Object.keys(moved).length > 0) store.getState().moveSteps(moved);
    if (viewChanged) setView(nextView);
  }

  function onEdgesChange(changes: EdgeChange[]) {
    const next = new Set(selectedEdges);
    for (const change of changes) {
      if (change.type === "select") {
        if (change.selected) next.add(change.id);
        else next.delete(change.id);
      }
    }
    setSelectedEdges(next);
  }

  // Deleting a selection (Backspace or Delete) is one undo entry. Edges go
  // first: removing a step removes its edges too.
  const onDelete: OnDelete<StepNode> = ({ nodes: gone, edges: cut }) => {
    const removed = new Set(gone.map((node) => node.id));
    const operations: Operation[] = [
      ...cut
        .filter((edge) => !removed.has(edge.source) && !removed.has(edge.target))
        .map((edge) => ({
          op: "disconnect" as const,
          from: { node: edge.source, port: edge.sourceHandle ?? "" },
          to: { node: edge.target, port: edge.targetHandle ?? "" },
        })),
      ...gone.map((node) => ({ op: "remove_step" as const, node: node.id })),
    ];
    if (operations.length > 0) store.getState().apply(operations);
  };

  const toPorts = (c: Connection | Edge) => ({
    from: { node: c.source, port: c.sourceHandle ?? "" },
    to: { node: c.target, port: c.targetHandle ?? "" },
  });

  function onConnect(connection: Connection) {
    const { from, to } = toPorts(connection);
    store.getState().apply([{ op: "connect", from, to }]);
  }

  function onDrop(event: DragEvent) {
    const step = readDraggedStep(event);
    if (!step) return;
    event.preventDefault();
    const position = screenToFlowPosition({ x: event.clientX, y: event.clientY });
    store.getState().apply([{ op: "add_step", ...step }], { 0: position });
  }

  return (
    <ReactFlow
      nodes={nodes}
      edges={edges}
      nodeTypes={nodeTypes}
      onNodesChange={onNodesChange}
      onEdgesChange={onEdgesChange}
      onDelete={onDelete}
      onConnect={onConnect}
      // The inspector follows the selected step.
      onSelectionChange={({ nodes: chosen }) =>
        store.getState().select(chosen.length === 1 ? chosen[0].id : null)
      }
      isValidConnection={(c) => {
        const { from, to } = toPorts(c);
        return canConnect(store.getState().canvas, specs, from, to);
      }}
      // A drag is one undo entry, however many moves it makes.
      onNodeDragStart={() => store.getState().beginChange()}
      onNodeDragStop={() => store.getState().endChange()}
      onDragOver={(event) => {
        if (event.dataTransfer.types.includes(STEP_MIME)) {
          event.preventDefault();
          event.dataTransfer.dropEffect = "copy";
        }
      }}
      onDrop={onDrop}
      deleteKeyCode={["Backspace", "Delete"]}
      // Follow the operating system's light or dark mode, like the app.
      colorMode="system"
      fitView
      fitViewOptions={{ maxZoom: 1 }}
      proOptions={{ hideAttribution: true }}
    >
      <Background gap={20} />
      <Controls showInteractive={false} />
    </ReactFlow>
  );
}
