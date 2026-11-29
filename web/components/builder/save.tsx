"use client";

import { useMutation, useQueryClient } from "@tanstack/react-query";
import Link from "next/link";
import { useRouter } from "next/navigation";

import { Button } from "@/components/ui/button";
import { api } from "@/lib/api/client";
import { queryKeys, usePipelines } from "@/lib/api/queries";
import { discardDraft } from "@/lib/builder/drafts";
import { NEW_PIPELINE_NAME, emptyCanvas } from "@/lib/builder/operations";
import type { Verdict } from "@/lib/builder/validation";

import { useBuilder, useBuilderStore } from "./builder-context";

type Created = { pipeline_id: string; pipeline_version_id: string; version: number };

/**
 * Why Save is unavailable right now, in words shown next to the button
 * (docs/UX.md §1: never a disabled control without a reason), or `null`
 * when it can be pressed.
 */
export function saveBlocker(state: {
  steps: number;
  name: string;
  isNew: boolean;
  changed: boolean;
  baseVersion?: number;
  nameTaken: boolean;
  checking: boolean;
  checkFailed: boolean;
  verdict: Verdict | undefined;
}): string | null {
  if (state.steps === 0) return "Add a step first";
  if (state.isNew && state.name.trim() === "") return "Name the pipeline first";
  if (state.isNew && state.nameTaken) return "That name is taken";
  if (!state.isNew && !state.changed) return `No changes since v${state.baseVersion}`;
  if (state.checking || !state.verdict) return "Checking…";
  if (state.checkFailed) return "Couldn't check the pipeline";
  if (!state.verdict.valid) {
    const n = state.verdict.problems.length;
    return n === 1 ? "Fix the problem first" : `Fix the ${n} problems first`;
  }
  return null;
}

/**
 * Save as a new version (docs/UX.md §4.4). Versions are immutable, so a
 * save never overwrites: it adds version N+1, and the builder reopens on it.
 */
export function SaveButton({
  pipelineId,
  baseVersion,
  changed,
  checking,
  checkFailed,
  verdict,
}: {
  pipelineId: string | null;
  baseVersion?: number;
  changed: boolean;
  checking: boolean;
  checkFailed: boolean;
  verdict: Verdict | undefined;
}) {
  const store = useBuilderStore();
  const name = useBuilder((s) => s.name);
  const steps = useBuilder((s) => s.canvas.nodes.length);
  const router = useRouter();
  const queryClient = useQueryClient();
  const pipelines = usePipelines();
  const isNew = pipelineId === null;
  // Saving a new pipeline under an existing name would quietly add a
  // version to that other pipeline, so it is refused here.
  const taken = isNew ? pipelines.data?.pipelines.find((p) => p.name === name.trim()) : undefined;

  const save = useMutation({
    mutationFn: () => {
      const { canvas, layout } = store.getState();
      return api<Created>("/api/pipelines", {
        method: "POST",
        body: { name: name.trim(), canvas, layout },
      });
    },
    onSuccess: async (created) => {
      // Lists and this pipeline's versions are out of date now. Wait for
      // the refetch: the page picks the version to open from the
      // pipeline's version list, and without vN+1 in it, it would fall
      // back to the old version and keep the edits as a draft. (Save
      // keeps showing "Saving…" meanwhile.)
      await queryClient.invalidateQueries({ queryKey: queryKeys.pipelines });
      discardDraft(pipelineId);
      // Next keeps a page's state when you navigate away (React
      // <Activity>), so "New pipeline" would otherwise reopen on what was
      // just saved. Start it over.
      if (isNew)
        store.getState().reset({ name: NEW_PIPELINE_NAME, canvas: emptyCanvas, layout: {} });
      router.replace(`/pipelines/${created.pipeline_id}?version=${created.version}`);
    },
  });

  const blocker = saveBlocker({
    steps,
    name,
    isNew,
    changed,
    baseVersion,
    nameTaken: taken !== undefined,
    checking,
    checkFailed,
    verdict,
  });

  return (
    <div className="flex items-center gap-2">
      {save.error ? (
        <span role="alert" className="text-xs text-destructive">
          Couldn&apos;t save: {save.error.message}
        </span>
      ) : taken ? (
        <span className="text-xs text-muted-foreground">
          <Link href={`/pipelines/${taken.id}`} className="underline">
            {taken.name}
          </Link>{" "}
          already exists. Choose another name.
        </span>
      ) : (
        blocker && <span className="text-xs text-muted-foreground">{blocker}</span>
      )}
      <Button
        size="sm"
        // With nothing to save, Run is the main action and Save steps back.
        variant={!isNew && !changed ? "outline" : "default"}
        onClick={() => save.mutate()}
        disabled={blocker !== null || save.isPending}
      >
        {save.isPending ? "Saving…" : isNew ? "Save" : "Save as new version"}
      </Button>
    </div>
  );
}
