"use client";

import { ReactFlowProvider } from "@xyflow/react";
import { ArrowLeft, Redo2, Undo2 } from "lucide-react";
import Link from "next/link";
import { useEffect } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { NodeSpec } from "@/lib/api/types";
import { discardDraft, sameContent, saveDraft } from "@/lib/builder/drafts";
import type { Draft } from "@/lib/builder/store";

import { useBuilder, useBuilderStore } from "./builder-context";
import { BuilderCanvas } from "./canvas";
import { Palette } from "./palette";

export type BuilderProps = {
  /** `null` for a pipeline that hasn't been saved yet. */
  pipelineId: string | null;
  /** The saved version the draft starts from, if any. */
  base: { id: string; version: number; draft: Draft } | null;
  /** What "no changes" means: the saved version, or an empty canvas. */
  baseline: Draft;
  specs: NodeSpec[];
  onDiscard: () => void;
};

/**
 * The pipeline builder (docs/UX.md §4.4): toolbar on top, the palette on
 * the left, the canvas filling the rest. Must sit inside a
 * `BuilderProvider`.
 */
export function Builder({ pipelineId, base, baseline, specs, onDiscard }: BuilderProps) {
  useDraftAutosave(pipelineId, base?.id, baseline);
  useUndoShortcuts();

  return (
    <div className="-mx-8 -my-6 flex h-screen flex-col">
      <Toolbar pipelineId={pipelineId} base={base} baseline={baseline} onDiscard={onDiscard} />
      <div className="flex min-h-0 flex-1">
        <Palette specs={specs} />
        <div className="min-w-0 flex-1">
          {/* Gives the canvas's hooks (screen ↔ canvas coordinates) their context. */}
          <ReactFlowProvider>
            <BuilderCanvas />
          </ReactFlowProvider>
        </div>
      </div>
    </div>
  );
}

function Toolbar({ pipelineId, base, baseline, onDiscard }: Omit<BuilderProps, "specs">) {
  const store = useBuilderStore();
  const name = useBuilder((s) => s.name);
  const canUndo = useBuilder((s) => s.past.length > 0);
  const canRedo = useBuilder((s) => s.future.length > 0);
  const changed = useBuilder((s) => !sameContent(s, baseline));

  return (
    <header className="flex items-center gap-3 border-b px-4 py-2.5">
      <Button asChild variant="ghost" size="icon-sm" aria-label="Back to pipelines">
        <Link href="/pipelines">
          <ArrowLeft />
        </Link>
      </Button>
      {pipelineId === null ? (
        <Input
          value={name}
          onChange={(event) => store.getState().rename(event.target.value)}
          className="h-8 w-56"
          aria-label="Pipeline name"
        />
      ) : (
        <h1 className="font-medium">{name}</h1>
      )}
      <span className="text-sm text-muted-foreground">
        {base ? `v${base.version}` : "New pipeline"}
        {changed && " · Draft kept in this browser"}
      </span>
      <div className="ml-auto flex items-center gap-1">
        {changed && (
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              discardDraft(pipelineId);
              onDiscard();
            }}
          >
            Discard draft
          </Button>
        )}
        <Button
          variant="ghost"
          size="icon-sm"
          onClick={() => store.getState().undo()}
          disabled={!canUndo}
          aria-label="Undo"
          title="Undo (Ctrl+Z)"
        >
          <Undo2 />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          onClick={() => store.getState().redo()}
          disabled={!canRedo}
          aria-label="Redo"
          title="Redo (Ctrl+Shift+Z)"
        >
          <Redo2 />
        </Button>
        <span className="ml-2 text-xs text-muted-foreground">Saving comes in the next update</span>
      </div>
    </header>
  );
}

/**
 * Keep the draft in `localStorage` as it changes (docs/UX.md D2), and
 * remove it once it matches the saved version again.
 */
function useDraftAutosave(
  pipelineId: string | null,
  baseVersionId: string | undefined,
  baseline: Draft,
) {
  const store = useBuilderStore();
  // An effect runs after rendering, which is the place for work outside
  // React such as storage. Its cleanup runs when the builder closes.
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const unsubscribe = store.subscribe((state, previous) => {
      const draftChanged =
        state.canvas !== previous.canvas ||
        state.layout !== previous.layout ||
        state.name !== previous.name;
      if (!draftChanged) return;
      clearTimeout(timer);
      timer = setTimeout(() => {
        const { name, canvas, layout } = store.getState();
        if (sameContent({ name, canvas, layout }, baseline)) discardDraft(pipelineId);
        else saveDraft(pipelineId, { name, canvas, layout, base_version_id: baseVersionId });
      }, 300);
    });
    return () => {
      unsubscribe();
      clearTimeout(timer);
    };
  }, [store, pipelineId, baseVersionId, baseline]);
}

/** Ctrl+Z / Cmd+Z undoes; adding Shift (or Ctrl+Y) redoes. Not while typing. */
function useUndoShortcuts() {
  const store = useBuilderStore();
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      const target = event.target as HTMLElement | null;
      if (target?.closest("input, textarea, [contenteditable=true]")) return;
      if (!(event.ctrlKey || event.metaKey)) return;
      const key = event.key.toLowerCase();
      if (key === "z" && !event.shiftKey) store.getState().undo();
      else if ((key === "z" && event.shiftKey) || key === "y") store.getState().redo();
      else return;
      event.preventDefault();
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [store]);
}
