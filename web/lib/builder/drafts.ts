/**
 * Drafts kept in this browser (docs/UX.md §7 D2): the server stores only
 * valid, immutable versions, so unsaved work lives in `localStorage`, one
 * draft per pipeline. Clearing browser data loses it, and the builder says
 * so ("Draft kept in this browser").
 */
import type { Canvas, Layout } from "@/lib/api/types";

export type StoredDraft = {
  /** Bumped if the shape changes, so an old draft is ignored, not misread. */
  format: 1;
  name: string;
  canvas: Canvas;
  layout: Layout;
  /** The saved version the draft started from; absent for a new pipeline. */
  base_version_id?: string;
  saved_at: string;
};

/** The key for a pipeline's draft; `null` is a pipeline not yet saved. */
export function draftKey(pipelineId: string | null): string {
  return `jessie.draft.${pipelineId ?? "new"}`;
}

export function loadDraft(pipelineId: string | null): StoredDraft | null {
  try {
    const text = window.localStorage.getItem(draftKey(pipelineId));
    if (!text) return null;
    const draft = JSON.parse(text) as StoredDraft;
    return draft.format === 1 && draft.canvas && draft.layout ? draft : null;
  } catch {
    return null; // unreadable or blocked storage: start from the saved version
  }
}

export function saveDraft(
  pipelineId: string | null,
  draft: Omit<StoredDraft, "format" | "saved_at">,
) {
  const stored: StoredDraft = { format: 1, ...draft, saved_at: new Date().toISOString() };
  try {
    window.localStorage.setItem(draftKey(pipelineId), JSON.stringify(stored));
  } catch {
    // Full or blocked storage: the draft lives only as long as the tab.
  }
}

export function discardDraft(pipelineId: string | null) {
  try {
    window.localStorage.removeItem(draftKey(pipelineId));
  } catch {
    // Nothing to remove.
  }
}

/**
 * Same pipeline? Compared as JSON, with layout keys sorted, so a draft that
 * was edited back to the saved version counts as unchanged.
 */
export function sameContent(
  a: { name: string; canvas: Canvas; layout: Layout },
  b: { name: string; canvas: Canvas; layout: Layout },
): boolean {
  const canonical = (x: typeof a) =>
    JSON.stringify([
      x.name,
      // Settings in key order, and none the same as `{}`: the server
      // writes `params` out even when empty and keeps keys sorted.
      x.canvas.nodes.map(({ id, spec, version, params }) => [
        id,
        spec,
        version,
        Object.entries(params ?? {}).sort(([k1], [k2]) => k1.localeCompare(k2)),
      ]),
      x.canvas.edges,
      Object.entries(x.layout).sort(([k1], [k2]) => k1.localeCompare(k2)),
    ]);
  return canonical(a) === canonical(b);
}
