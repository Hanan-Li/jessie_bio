"use client";

import { Plus, Search } from "lucide-react";
import { useMemo, useState, type DragEvent } from "react";

import { Input } from "@/components/ui/input";
import type { NodeSpec } from "@/lib/api/types";
import { formatName, portColour, typeInWords } from "@/lib/builder/words";
import { cn } from "@/lib/utils";

import { useBuilderStore } from "./builder-context";

/** The drag payload's type, so the canvas ignores other things dropped on it. */
export const STEP_MIME = "application/x-jessie-step";

type StepRef = { spec: string; version: string };

export function readDraggedStep(event: DragEvent): StepRef | null {
  try {
    const step = JSON.parse(event.dataTransfer.getData(STEP_MIME)) as StepRef;
    return typeof step.spec === "string" && typeof step.version === "string" ? step : null;
  } catch {
    return null;
  }
}

/** Newest version of each spec: what the palette offers. */
export function latestVersions(specs: NodeSpec[]): NodeSpec[] {
  const newest = new Map<string, NodeSpec>();
  for (const spec of specs) {
    const current = newest.get(spec.id);
    if (!current || compareVersions(spec.version, current.version) > 0) newest.set(spec.id, spec);
  }
  return [...newest.values()].sort((a, b) => a.id.localeCompare(b.id));
}

/** Compares `1.10.0` and `1.9.2` as numbers, not text. */
export function compareVersions(a: string, b: string): number {
  const pa = a.split(".").map(Number);
  const pb = b.split(".").map(Number);
  for (let i = 0; i < Math.max(pa.length, pb.length); i += 1) {
    const diff = (pa[i] ?? 0) - (pb[i] ?? 0);
    if (diff !== 0) return diff;
  }
  return 0;
}

/**
 * The steps that can be added (docs/UX.md §4.4): drag one onto the canvas,
 * or press its + to place it automatically.
 */
export function Palette({ specs }: { specs: NodeSpec[] }) {
  const store = useBuilderStore();
  const [query, setQuery] = useState("");
  const shown = useMemo(() => {
    const words = query.trim().toLowerCase();
    return latestVersions(specs).filter(
      (spec) =>
        !words ||
        spec.id.includes(words) ||
        [...spec.inputs, ...spec.outputs].some((port) =>
          formatName(port.type).toLowerCase().includes(words),
        ),
    );
  }, [specs, query]);

  const add = (spec: NodeSpec) =>
    store.getState().apply([{ op: "add_step", spec: spec.id, version: spec.version }]);

  return (
    <aside className="flex w-64 shrink-0 flex-col border-r bg-muted/30" aria-label="Steps">
      <div className="border-b p-3">
        <h2 className="mb-2 text-sm font-medium">Steps</h2>
        <div className="relative">
          <Search className="absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted-foreground" />
          <Input
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search steps or data types"
            className="pl-8"
            aria-label="Search steps"
          />
        </div>
      </div>
      <ul className="flex flex-col gap-2 overflow-y-auto p-3">
        {shown.map((spec) => (
          <li
            key={spec.id}
            draggable
            onDragStart={(event) => {
              event.dataTransfer.setData(
                STEP_MIME,
                JSON.stringify({ spec: spec.id, version: spec.version }),
              );
              event.dataTransfer.effectAllowed = "copy";
            }}
            className="group cursor-grab rounded-lg border bg-card p-2.5 text-sm shadow-xs active:cursor-grabbing"
          >
            <div className="flex items-center justify-between gap-2">
              <span className="font-medium">{spec.id}</span>
              <button
                type="button"
                onClick={() => add(spec)}
                className="rounded-md p-0.5 text-muted-foreground hover:bg-muted hover:text-foreground"
                aria-label={`Add ${spec.id}`}
                title="Add to the canvas"
              >
                <Plus className="size-4" />
              </button>
            </div>
            <div className="mt-1.5 flex flex-wrap items-center gap-1 text-[11px] text-muted-foreground">
              {spec.inputs.map((port) => (
                <TypeChip key={`i-${port.name}`} port={port} />
              ))}
              {spec.inputs.length > 0 && <span aria-hidden>→</span>}
              {spec.outputs.map((port) => (
                <TypeChip key={`o-${port.name}`} port={port} />
              ))}
            </div>
            {spec.class === "analysis" && (
              <p className="mt-1.5 text-[11px] text-muted-foreground">
                Can be drawn and saved, but not run yet.
              </p>
            )}
            {spec.class === "reference" && (
              <p className="mt-1.5 text-[11px] text-muted-foreground">
                Reference files, downloaded once when a run starts.
              </p>
            )}
          </li>
        ))}
        {shown.length === 0 && (
          <li className="text-sm text-muted-foreground">No step matches “{query}”.</li>
        )}
      </ul>
    </aside>
  );
}

function TypeChip({ port }: { port: NodeSpec["inputs"][number] }) {
  return (
    <span
      className="inline-flex items-center gap-1 rounded border px-1 py-0.5"
      title={`${port.name}: ${typeInWords(port.type, port.cardinality)}`}
    >
      <span
        className={cn(
          "size-2",
          portColour(port.type),
          port.cardinality === "per_sample" ? "rounded-full" : "rounded-[1px]",
        )}
      />
      {formatName(port.type)}
    </span>
  );
}
