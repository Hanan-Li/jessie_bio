/**
 * Canvas operations: the only way a draft canvas changes (docs/UX.md §10,
 * docs/AI_ASSISTANT.md §1). A person's drag on the canvas and, later, the
 * AI assistant's tool calls both become these, so the assistant can never
 * build anything a person couldn't.
 *
 * Applying one is a pure function: it returns a new canvas and never
 * changes the one it was given. React (and the undo history) rely on that:
 * a changed canvas is a different object, an unchanged one is the same.
 *
 * Operations check structure only (does the node exist, is the input free).
 * Type rules stay on the server; the UI only offers connections the
 * palette's `connects_to` allows.
 */
import type { Canvas, PortRef } from "@/lib/api/types";

export type Operation =
  | { op: "add_step"; spec: string; version: string }
  | { op: "remove_step"; node: string }
  | { op: "connect"; from: PortRef; to: PortRef }
  | { op: "disconnect"; from: PortRef; to: PortRef };

/** An operation that doesn't fit the canvas, such as connecting a missing node. */
export class OperationError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "OperationError";
  }
}

export type Applied = {
  canvas: Canvas;
  /** The id `add_step` gave the new node. */
  added?: string;
};

export const emptyCanvas: Canvas = { nodes: [], edges: [] };

/** What a new pipeline is called until the user names it. */
export const NEW_PIPELINE_NAME = "Untitled pipeline";

/**
 * The id for a new step of `spec`: `fastqc_1`, then `fastqc_2`, … taking
 * the smallest number not in use. Spec ids are lowercase identifiers, so
 * the result is a valid Nextflow identifier, as node ids must be.
 */
export function nextStepId(canvas: Canvas, spec: string): string {
  const taken = new Set(canvas.nodes.map((node) => node.id));
  let n = 1;
  while (taken.has(`${spec}_${n}`)) n += 1;
  return `${spec}_${n}`;
}

export function samePort(a: PortRef, b: PortRef): boolean {
  return a.node === b.node && a.port === b.port;
}

export function applyOperation(canvas: Canvas, operation: Operation): Applied {
  // `switch` on the `op` field narrows the type: inside each `case`,
  // TypeScript knows which fields that operation has.
  switch (operation.op) {
    case "add_step": {
      const id = nextStepId(canvas, operation.spec);
      const node = { id, spec: operation.spec, version: operation.version };
      return { canvas: { ...canvas, nodes: [...canvas.nodes, node] }, added: id };
    }
    case "remove_step": {
      requireNode(canvas, operation.node);
      return {
        canvas: {
          nodes: canvas.nodes.filter((node) => node.id !== operation.node),
          edges: canvas.edges.filter(
            (edge) => edge.from.node !== operation.node && edge.to.node !== operation.node,
          ),
        },
      };
    }
    case "connect": {
      const { from, to } = operation;
      requireNode(canvas, from.node);
      requireNode(canvas, to.node);
      if (from.node === to.node) throw new OperationError("a step can't feed itself");
      if (canvas.edges.some((edge) => samePort(edge.to, to))) {
        throw new OperationError(`${to.node}.${to.port} is already connected`);
      }
      return { canvas: { ...canvas, edges: [...canvas.edges, { from, to }] } };
    }
    case "disconnect": {
      const { from, to } = operation;
      const edges = canvas.edges.filter(
        (edge) => !(samePort(edge.from, from) && samePort(edge.to, to)),
      );
      if (edges.length === canvas.edges.length) {
        throw new OperationError(
          `no connection from ${from.node}.${from.port} to ${to.node}.${to.port}`,
        );
      }
      return { canvas: { ...canvas, edges } };
    }
  }
}

function requireNode(canvas: Canvas, id: string) {
  if (!canvas.nodes.some((node) => node.id === id)) {
    throw new OperationError(`there is no step ${id}`);
  }
}
