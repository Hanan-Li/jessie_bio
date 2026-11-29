"use client";

import { createContext, useContext, useMemo, type ReactNode } from "react";

import type { Problem } from "@/lib/builder/problems";

/** The current problems, indexed for the step cards and edges that draw them. */
export type ProblemIndex = {
  all: Problem[];
  byNode: Map<string, Problem[]>;
  /** Edge ids (`from.port->to.port`) with a problem. */
  edges: Set<string>;
};

const empty: ProblemIndex = { all: [], byNode: new Map(), edges: new Set() };
const ProblemsContext = createContext<ProblemIndex>(empty);

export function edgeId(from: { node: string; port: string }, to: { node: string; port: string }) {
  return `${from.node}.${from.port}->${to.node}.${to.port}`;
}

export function ProblemsProvider({
  problems,
  children,
}: {
  problems: Problem[];
  children: ReactNode;
}) {
  const index = useMemo(() => {
    const byNode = new Map<string, Problem[]>();
    const edges = new Set<string>();
    for (const problem of problems) {
      for (const node of problem.nodes) byNode.set(node, [...(byNode.get(node) ?? []), problem]);
      if (problem.edge) edges.add(edgeId(problem.edge.from, problem.edge.to));
    }
    return { all: problems, byNode, edges };
  }, [problems]);
  return <ProblemsContext.Provider value={index}>{children}</ProblemsContext.Provider>;
}

export function useProblems(): ProblemIndex {
  return useContext(ProblemsContext);
}
