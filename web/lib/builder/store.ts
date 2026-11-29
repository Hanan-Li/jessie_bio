/**
 * The builder's state: one draft (name, canvas, layout) plus its undo
 * history (docs/UX.md §10, layer 3).
 *
 * Zustand keeps the state outside React. Components subscribe to the
 * slice they need (`useBuilder((s) => s.canvas)`) and re-render only when
 * that slice changes. Each builder page makes its own store
 * (`createBuilderStore`), handed down through React context, so two
 * pipelines open in the app never share a draft.
 *
 * Every change to the canvas is a typed operation (`operations.ts`).
 * Undo is by snapshot, not by inverse operations (David's decision,
 * docs/AI_ASSISTANT.md §4): at the start of a change the store copies the
 * canvas and layout, and undo puts the copy back. One history: a drag is
 * one entry, a group of operations is one entry, and later a whole AI
 * assistant turn will be one entry.
 */
import { createStore } from "zustand/vanilla";

import type { Canvas, Layout, Position } from "@/lib/api/types";

import { applyOperation, type Operation } from "./operations";
import { placeMissing } from "./layout";

/** What undo restores. Pipelines are a few kilobytes, so copies are cheap. */
export type Snapshot = { canvas: Canvas; layout: Layout };

export type Draft = Snapshot & { name: string };

/** Enough for a long session; the oldest entries fall off. */
const HISTORY_LIMIT = 100;

export type BuilderState = Draft & {
  past: Snapshot[];
  future: Snapshot[];
  /** The snapshot taken by `beginChange`, waiting for `endChange`. */
  pending: Snapshot | null;
  /** The step the inspector shows. View state: not in the draft or history. */
  selected: string | null;

  /**
   * Apply operations as one undo entry. `positions` places nodes the
   * operations add, by index into `operations` (a step dropped from the
   * palette lands where it was dropped); the rest are placed
   * automatically. Returns the ids `add_step` gave.
   */
  apply: (operations: Operation[], positions?: Record<number, Position>) => string[];
  /** Move steps without recording history; wrap a drag in begin/endChange. */
  moveSteps: (positions: Record<string, Position>) => void;
  /** Start a change that may take several updates (a drag). */
  beginChange: () => void;
  /** Finish it: one undo entry, or none if nothing changed. */
  endChange: () => void;
  rename: (name: string) => void;
  select: (node: string | null) => void;
  /** Start over from `draft`, forgetting the history (after a save). */
  reset: (draft: Draft) => void;
  undo: () => void;
  redo: () => void;
};

export type BuilderStore = ReturnType<typeof createBuilderStore>;

export function createBuilderStore(initial: Draft) {
  // `set` merges a partial state in; `get` reads the current state.
  return createStore<BuilderState>()((set, get) => {
    const snapshot = (): Snapshot => ({ canvas: get().canvas, layout: get().layout });

    /** Record `before` as an undo entry, unless nothing changed since. */
    const record = (before: Snapshot) => {
      const now = snapshot();
      if (now.canvas === before.canvas && now.layout === before.layout) return;
      set({ past: [...get().past, before].slice(-HISTORY_LIMIT), future: [] });
    };

    return {
      ...initial,
      layout: placeMissing(initial.canvas, initial.layout),
      past: [],
      future: [],
      pending: null,
      selected: null,

      apply: (operations, positions = {}) => {
        const before = snapshot();
        let { canvas } = before;
        const layout = { ...before.layout };
        const added: string[] = [];
        operations.forEach((operation, index) => {
          const result = applyOperation(canvas, operation);
          canvas = result.canvas;
          if (result.added) {
            added.push(result.added);
            if (positions[index]) layout[result.added] = positions[index];
          }
        });
        set({ canvas, layout: placeMissing(canvas, layout) });
        record(before);
        return added;
      },

      moveSteps: (positions) => set({ layout: { ...get().layout, ...positions } }),

      beginChange: () => set({ pending: snapshot() }),

      endChange: () => {
        const { pending } = get();
        if (!pending) return;
        set({ pending: null });
        record(pending);
      },

      rename: (name) => set({ name }),

      select: (node) => set({ selected: node }),

      reset: (draft) =>
        set({
          ...draft,
          layout: placeMissing(draft.canvas, draft.layout),
          past: [],
          future: [],
          pending: null,
          selected: null,
        }),

      undo: () => {
        const { past, future } = get();
        const previous = past.at(-1);
        if (!previous) return;
        set({ ...previous, past: past.slice(0, -1), future: [snapshot(), ...future] });
      },

      redo: () => {
        const { past, future } = get();
        const next = future[0];
        if (!next) return;
        set({ ...next, past: [...past, snapshot()], future: future.slice(1) });
      },
    };
  });
}
