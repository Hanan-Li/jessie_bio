/**
 * Which connections the canvas offers while a wire is dragged (docs/UX.md
 * §2: invalid pipelines can't be drawn). The type rule itself comes from
 * the server (`connects_to` on each output); this file only looks it up and
 * adds the structural rules a drag must respect.
 */
import type { Canvas, NodeSpec, PortRef } from "@/lib/api/types";

/** Specs by `id@version`, the way the canvas refers to them. */
export type SpecIndex = Map<string, NodeSpec>;

export function specKey(spec: string, version: string): string {
  return `${spec}@${version}`;
}

export function indexSpecs(specs: NodeSpec[]): SpecIndex {
  return new Map(specs.map((spec) => [specKey(spec.id, spec.version), spec]));
}

export function specOf(canvas: Canvas, specs: SpecIndex, node: string): NodeSpec | undefined {
  const found = canvas.nodes.find((n) => n.id === node);
  return found && specs.get(specKey(found.spec, found.version));
}

/** Can this output's data flow into that input? (The server's answer.) */
export function typesFit(canvas: Canvas, specs: SpecIndex, from: PortRef, to: PortRef): boolean {
  const source = specOf(canvas, specs, from.node);
  const target = specOf(canvas, specs, to.node);
  const output = source?.outputs.find((port) => port.name === from.port);
  if (!output || !target) return false;
  return output.connects_to.some(
    (ref) => ref.spec === target.id && ref.version === target.version && ref.port === to.port,
  );
}

/** Would an edge from `from` to `to` close a loop? */
export function wouldCycle(canvas: Canvas, from: string, to: string): boolean {
  // A loop appears if `from` can already be reached from `to`.
  const seen = new Set<string>();
  const stack = [to];
  while (stack.length > 0) {
    const node = stack.pop()!;
    if (node === from) return true;
    if (seen.has(node)) continue;
    seen.add(node);
    for (const edge of canvas.edges) if (edge.from.node === node) stack.push(edge.to.node);
  }
  return false;
}

export function isFed(canvas: Canvas, input: PortRef): boolean {
  return canvas.edges.some((edge) => edge.to.node === input.node && edge.to.port === input.port);
}

/**
 * Does this input take several edges? A `many` input (MultiQC's files, for
 * example) gathers everything wired to it; any other input takes one.
 */
export function takesMany(canvas: Canvas, specs: SpecIndex, input: PortRef): boolean {
  const port = specOf(canvas, specs, input.node)?.inputs.find((p) => p.name === input.port);
  return port?.many ?? false;
}

/** Is there already an edge from exactly this output to exactly this input? */
function isWired(canvas: Canvas, from: PortRef, to: PortRef): boolean {
  return canvas.edges.some(
    (edge) =>
      edge.from.node === from.node &&
      edge.from.port === from.port &&
      edge.to.node === to.node &&
      edge.to.port === to.port,
  );
}

/** Can one more edge attach to this input? */
function hasRoom(canvas: Canvas, specs: SpecIndex, from: PortRef, to: PortRef): boolean {
  if (takesMany(canvas, specs, to)) return !isWired(canvas, from, to);
  return !isFed(canvas, to);
}

/** Everything a new edge must satisfy to be drawn. */
export function canConnect(canvas: Canvas, specs: SpecIndex, from: PortRef, to: PortRef): boolean {
  return (
    from.node !== to.node &&
    hasRoom(canvas, specs, from, to) &&
    typesFit(canvas, specs, from, to) &&
    !wouldCycle(canvas, from.node, to.node)
  );
}
