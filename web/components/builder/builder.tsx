"use client";

import { ReactFlowProvider } from "@xyflow/react";
import { ArrowLeft, Redo2, Undo2 } from "lucide-react";
import Link from "next/link";
import { useEffect, useState } from "react";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { LaunchDialog } from "@/components/launch/launch-dialog";
import type { NodeSpec, PipelineView } from "@/lib/api/types";
import { discardDraft, sameContent, saveDraft } from "@/lib/builder/drafts";
import type { Draft } from "@/lib/builder/store";
import { useValidation, type Verdict } from "@/lib/builder/validation";

import { useBuilder, useBuilderStore } from "./builder-context";
import { BuilderCanvas } from "./canvas";
import { ExportButton } from "./export-button";
import { Inspector } from "./inspector";
import { Palette } from "./palette";
import { ProblemsDrawer } from "./problems-drawer";
import { ProblemsProvider } from "./problems-context";
import { SaveButton } from "./save";
import { VersionPicker } from "./version-picker";

export type BuilderProps = {
  /** `null` for a pipeline that hasn't been saved yet. */
  pipelineId: string | null;
  /** The saved version the draft starts from, if any, and its pipeline. */
  base: { id: string; version: number; pipeline: PipelineView } | null;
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
  const canvas = useBuilder((s) => s.canvas);
  const { verdict, error, checking } = useValidation(canvas);
  const problems = verdict && !verdict.valid ? verdict.problems : [];

  return (
    <ProblemsProvider problems={problems}>
      <div className="-mx-8 -my-6 flex h-screen flex-col">
        <Toolbar
          pipelineId={pipelineId}
          base={base}
          baseline={baseline}
          onDiscard={onDiscard}
          check={{ verdict, checking, failed: error !== null }}
        />
        <div className="flex min-h-0 flex-1">
          <Palette specs={specs} />
          {/* Gives the canvas's hooks (screen ↔ canvas coordinates) their context. */}
          <ReactFlowProvider>
            <div className="relative min-w-0 flex-1">
              <BuilderCanvas />
              <ProblemsDrawer />
            </div>
          </ReactFlowProvider>
          <Inspector />
        </div>
      </div>
    </ProblemsProvider>
  );
}

type Check = { verdict: Verdict | undefined; checking: boolean; failed: boolean };

/** "Ready to run", "2 problems", "Checking…" (docs/UX.md §4.4). */
function CheckStatus({ check, empty }: { check: Check; empty: boolean }) {
  if (empty) return null;
  if (check.failed) return <span className="text-xs text-destructive">Couldn&apos;t check</span>;
  if (!check.verdict || check.checking)
    return <span className="text-xs text-muted-foreground">Checking…</span>;
  if (check.verdict.valid)
    return <span className="text-xs text-emerald-700 dark:text-emerald-400">Ready to run</span>;
  const n = check.verdict.problems.length;
  return (
    <span className="text-xs font-medium text-destructive">
      {n === 1 ? "1 problem" : `${n} problems`}
    </span>
  );
}

function Toolbar({
  pipelineId,
  base,
  baseline,
  onDiscard,
  check,
}: Omit<BuilderProps, "specs"> & { check: Check }) {
  const store = useBuilderStore();
  const name = useBuilder((s) => s.name);
  const canUndo = useBuilder((s) => s.past.length > 0);
  const canRedo = useBuilder((s) => s.future.length > 0);
  const changed = useBuilder((s) => !sameContent(s, baseline));
  const empty = useBuilder((s) => s.canvas.nodes.length === 0);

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
      {base ? (
        <VersionPicker pipeline={base.pipeline} current={base.version} changed={changed} />
      ) : (
        <span className="text-sm text-muted-foreground">New pipeline</span>
      )}
      {changed && <span className="text-xs text-muted-foreground">Draft kept in this browser</span>}
      <CheckStatus check={check} empty={empty} />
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
        <div className="ml-3 flex items-center gap-2">
          <SaveButton
            pipelineId={pipelineId}
            baseVersion={base?.version}
            changed={changed}
            checking={check.checking}
            checkFailed={check.failed}
            verdict={check.verdict}
          />
          {base && !changed && <ExportButton versionId={base.id} />}
          {base && !changed && <RunButton versionId={base.id} check={check} />}
        </div>
      </div>
    </header>
  );
}

/**
 * Run the saved version this builder shows (docs/UX.md §4.5). Only shown
 * when there are no unsaved changes: a run uses a saved, immutable
 * version, so with edits, Save comes first.
 */
function RunButton({ versionId, check }: { versionId: string; check: Check }) {
  const [open, setOpen] = useState(false);
  // A saved version was valid when saved; it stops being runnable only if
  // a step's version later leaves the library, which the check reports.
  const runnable = check.verdict?.valid === true && !check.failed;
  return (
    <>
      <Button
        size="sm"
        onClick={() => setOpen(true)}
        disabled={!runnable}
        title={runnable ? undefined : "Fix the problems first"}
      >
        Run
      </Button>
      <LaunchDialog versionId={versionId} open={open} onOpenChange={setOpen} />
    </>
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
