"use client";

import { useReactFlow } from "@xyflow/react";
import { ChevronDown, ChevronUp } from "lucide-react";
import { useState } from "react";

import { useBuilderStore } from "./builder-context";
import { useProblems } from "./problems-context";

/**
 * Every problem in one list, under the canvas (docs/UX.md §4.4). Clicking
 * one selects its step and brings it into view.
 */
export function ProblemsDrawer() {
  const { all } = useProblems();
  const [open, setOpen] = useState(true);
  const store = useBuilderStore();
  const { fitView } = useReactFlow();
  if (all.length === 0) return null;

  return (
    <section
      className="absolute right-3 bottom-3 left-14 z-10 rounded-lg border border-destructive/40 bg-background/95 text-sm shadow-sm"
      aria-label="Problems"
    >
      <button
        type="button"
        onClick={() => setOpen(!open)}
        className="flex w-full items-center justify-between px-3 py-2 font-medium text-destructive"
        aria-expanded={open}
      >
        {all.length === 1 ? "1 problem" : `${all.length} problems`}
        {open ? <ChevronDown className="size-4" /> : <ChevronUp className="size-4" />}
      </button>
      {open && (
        <ul className="max-h-40 overflow-y-auto border-t px-1 py-1">
          {all.map((problem, i) => (
            <li key={i}>
              <button
                type="button"
                className="w-full rounded-md px-2 py-1 text-left hover:bg-muted"
                onClick={() => {
                  const [first] = problem.nodes;
                  if (!first) return;
                  store.getState().select(first);
                  fitView({
                    nodes: problem.nodes.map((id) => ({ id })),
                    duration: 300,
                    maxZoom: 1,
                  });
                }}
              >
                {problem.message}
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
