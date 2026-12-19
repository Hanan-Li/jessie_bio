"use client";

import { Handle, Position, useConnection, type Node, type NodeProps } from "@xyflow/react";

import type { NodeSpec, Port } from "@/lib/api/types";
import { canConnect, isFed } from "@/lib/builder/connect";
import { portColour, typeInWords } from "@/lib/builder/words";
import { cn } from "@/lib/utils";

import { useBuilder, useSpecs } from "./builder-context";
import { useProblems } from "./problems-context";

/** What React Flow hands each step card. */
export type StepData = {
  spec: string;
  version: string;
  /** Undefined when the spec isn't published (an old version, say). */
  definition: NodeSpec | undefined;
};

export type StepNode = Node<StepData, "step">;

/**
 * A step on the canvas: a card with its inputs on the left and outputs on
 * the right (docs/UX.md §4.4). Each port is a React Flow `Handle`, coloured
 * by format, round when it carries one item per sample and square when it
 * carries one per dataset.
 */
export function StepCard({ id, data, selected }: NodeProps<StepNode>) {
  const { definition } = data;
  const problems = useProblems().byNode.get(id) ?? [];
  const changed = useBuilder(
    (s) => Object.keys(s.canvas.nodes.find((node) => node.id === id)?.params ?? {}).length,
  );
  return (
    <div
      className={cn(
        "w-56 rounded-lg border bg-card text-card-foreground shadow-sm",
        problems.length > 0 && "border-destructive",
        selected && "ring-2 ring-ring",
      )}
      title={problems.map((p) => p.message).join("\n") || undefined}
    >
      <div className="border-b px-3 py-2">
        <div className="flex items-center justify-between gap-2">
          <span className="text-sm font-medium">{data.spec}</span>
          {problems.length > 0 && (
            <span className="text-xs font-medium text-destructive">
              {problems.length === 1 ? "1 problem" : `${problems.length} problems`}
            </span>
          )}
        </div>
        <div className="text-xs text-muted-foreground">
          {id} · v{data.version}
          {changed > 0 && ` · ${changed === 1 ? "1 setting" : `${changed} settings`} changed`}
        </div>
      </div>
      {definition ? (
        <div className="flex flex-col gap-1.5 py-2">
          {definition.inputs.map((port) => (
            <PortRow key={`in-${port.name}`} node={id} port={port} side="input" />
          ))}
          {definition.outputs.map((port) => (
            <PortRow key={`out-${port.name}`} node={id} port={port} side="output" />
          ))}
        </div>
      ) : (
        <p className="px-3 py-2 text-xs text-destructive">
          This step&apos;s version isn&apos;t in the library.
        </p>
      )}
    </div>
  );
}

function PortRow({ node, port, side }: { node: string; port: Port; side: "input" | "output" }) {
  const input = side === "input";
  const canvas = useBuilder((s) => s.canvas);
  const specs = useSpecs();
  const fed = input && isFed(canvas, { node, port: port.name });

  // While a wire is being dragged, dim every port it can't attach to.
  // `useConnection` re-renders this row as the drag starts and ends.
  const dimmed = useConnection((connection) => {
    if (!connection.inProgress) return false;
    const from = { node: connection.fromNode.id, port: connection.fromHandle.id ?? "" };
    const here = { node, port: port.name };
    const fromOutput = connection.fromHandle.type === "source";
    if (fromOutput === !input) return !(from.node === node && from.port === port.name);
    return fromOutput
      ? !canConnect(canvas, specs, from, here)
      : !canConnect(canvas, specs, here, from);
  });

  const words = typeInWords(port.type, port.cardinality);
  const many = input && port.many ? " (takes several connections)" : "";
  return (
    <div
      className={cn(
        "relative flex items-center px-3 text-xs transition-opacity",
        input ? "justify-start" : "justify-end",
        dimmed && "opacity-30",
      )}
      title={`${port.name}: ${words}${many}`}
    >
      <Handle
        id={port.name}
        type={input ? "target" : "source"}
        position={input ? Position.Left : Position.Right}
        // Level with the port's name, even when a run-input note sits below it.
        style={{ top: "0.5rem" }}
        className={cn(
          "size-3! border-2! border-background!",
          portColour(port.type),
          port.cardinality === "per_sample" ? "rounded-full!" : "rounded-[2px]!",
        )}
      />
      <div className={cn("flex flex-col", input ? "items-start" : "items-end")}>
        <span>{port.name}</span>
        {input && !fed && <InputSlot words={words} />}
      </div>
    </div>
  );
}

/**
 * An input nothing feeds becomes a run input: the launch dialog asks for a
 * dataset for it. Shown under the port, inside the card, so it moves with
 * the step and never sits on top of a neighbour.
 */
function InputSlot({ words }: { words: string }) {
  return (
    <div className="mt-1 rounded-md border border-dashed px-1.5 py-0.5 text-[11px] leading-tight text-muted-foreground">
      <span className="font-medium text-foreground">Run input:</span> {words}
    </div>
  );
}
