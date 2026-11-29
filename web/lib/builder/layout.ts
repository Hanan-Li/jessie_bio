/**
 * Placing steps that have no saved position (docs/UX.md §7 D1): a version
 * saved without a layout, or a step added from the palette without being
 * dragged to a spot.
 *
 * A small layered layout rather than elkjs (UX §10 named it): each step
 * goes one column right of the steps that feed it, below whatever already
 * sits in that column. Pipelines are a handful of steps, and this is a few
 * lines with no dependency; elkjs can replace it if wiring gets dense.
 */
import type { Canvas, Layout, Position } from "@/lib/api/types";

export const COLUMN_WIDTH = 300;
export const ROW_HEIGHT = 170;
export const ORIGIN: Position = { x: 40, y: 40 };

/** Each node's column: 0 for steps nothing feeds, else one more than its feeders'. */
export function columns(canvas: Canvas): Map<string, number> {
  const column = new Map<string, number>();
  const visit = (id: string, path: Set<string>): number => {
    const known = column.get(id);
    if (known !== undefined) return known;
    if (path.has(id)) return 0; // a cycle: the server reports it; just don't loop
    path.add(id);
    const feeders = canvas.edges.filter((edge) => edge.to.node === id);
    const value =
      feeders.length === 0 ? 0 : 1 + Math.max(...feeders.map((e) => visit(e.from.node, path)));
    path.delete(id);
    column.set(id, value);
    return value;
  };
  for (const node of canvas.nodes) visit(node.id, new Set());
  return column;
}

/**
 * The layout with a position for every node: saved positions are kept,
 * positions for nodes that no longer exist are dropped, and missing ones
 * are placed in their column, in the first free row.
 */
export function placeMissing(canvas: Canvas, layout: Layout): Layout {
  const placed: Layout = {};
  for (const node of canvas.nodes) {
    const position = layout[node.id];
    if (position) placed[node.id] = position;
  }
  const column = columns(canvas);
  for (const node of canvas.nodes) {
    if (placed[node.id]) continue;
    const x = ORIGIN.x + (column.get(node.id) ?? 0) * COLUMN_WIDTH;
    let y = ORIGIN.y;
    while (Object.values(placed).some((p) => overlaps(p, { x, y }))) y += ROW_HEIGHT;
    placed[node.id] = { x, y };
  }
  return placed;
}

function overlaps(a: Position, b: Position): boolean {
  return Math.abs(a.x - b.x) < COLUMN_WIDTH * 0.8 && Math.abs(a.y - b.y) < ROW_HEIGHT * 0.8;
}
