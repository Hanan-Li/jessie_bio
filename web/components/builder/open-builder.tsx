"use client";

import { useMemo, useState } from "react";

import { Button } from "@/components/ui/button";
import type { NodeSpec, PipelineVersionView, PipelineView } from "@/lib/api/types";
import { indexSpecs } from "@/lib/builder/connect";
import { loadDraft } from "@/lib/builder/drafts";
import { placeMissing } from "@/lib/builder/layout";
import { NEW_PIPELINE_NAME, emptyCanvas } from "@/lib/builder/operations";
import type { Draft } from "@/lib/builder/store";

import { Builder } from "./builder";
import { BuilderProvider } from "./builder-context";

/**
 * Starts the builder on the browser's draft for this pipeline if there is
 * one, else on the saved version (or an empty canvas). Only rendered in
 * the browser, since drafts live in `localStorage`.
 */
export function OpenBuilder({
  pipelineId,
  pipeline,
  version,
  specs,
}: {
  pipelineId: string | null;
  pipeline: PipelineView | null;
  version: PipelineVersionView | null;
  specs: NodeSpec[];
}) {
  // Bumping `generation` after "Discard draft" gives the provider a new
  // `key`, which makes React throw the old builder away and mount a fresh
  // one from the saved version.
  const [generation, setGeneration] = useState(0);
  const index = useMemo(() => indexSpecs(specs), [specs]);

  const baseline: Draft = useMemo(
    () =>
      version
        ? {
            name: version.pipeline_name,
            canvas: version.canvas,
            layout: placeMissing(version.canvas, version.layout ?? {}),
          }
        : { name: NEW_PIPELINE_NAME, canvas: emptyCanvas, layout: {} },
    [version],
  );

  const initial: Draft = useMemo(() => {
    const stored = loadDraft(pipelineId);
    return stored ? { name: stored.name, canvas: stored.canvas, layout: stored.layout } : baseline;
    // `generation` is listed so a discarded draft is read again (and gone).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pipelineId, baseline, generation]);

  return (
    <BuilderProvider key={generation} initial={initial} specs={index}>
      <Builder
        pipelineId={pipelineId}
        base={version && pipeline && { id: version.id, version: version.version, pipeline }}
        baseline={baseline}
        specs={specs}
        onDiscard={() => setGeneration((n) => n + 1)}
      />
    </BuilderProvider>
  );
}

/** Loading and failure, shown where the builder will be. */
export function BuilderMessage({
  title,
  detail,
  onRetry,
}: {
  title: string;
  detail?: string;
  onRetry?: () => void;
}) {
  return (
    <div role={onRetry ? "alert" : "status"} className="max-w-xl rounded-md border p-4 text-sm">
      <p className="font-medium">{title}</p>
      {detail && <p className="mt-1 text-muted-foreground">{detail}</p>}
      {onRetry && (
        <Button variant="outline" size="sm" className="mt-3" onClick={onRetry}>
          Try again
        </Button>
      )}
    </div>
  );
}
