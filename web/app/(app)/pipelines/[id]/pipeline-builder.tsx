"use client";

import { useParams, useSearchParams } from "next/navigation";

import { BuilderMessage, OpenBuilder } from "@/components/builder/open-builder";
import { useNodeSpecs, usePipeline, usePipelineVersion } from "@/lib/api/queries";
import type { PipelineView } from "@/lib/api/types";
import { loadDraft } from "@/lib/builder/drafts";
import { useIsClient } from "@/lib/use-is-client";

/**
 * Which version to open: the one this browser's draft started from, if
 * there is a draft (so unsaved work is never hidden); else `?version=N`;
 * else the latest.
 */
function chooseVersion(pipeline: PipelineView, requested: string | null): string | undefined {
  const draft = loadDraft(pipeline.id);
  const drafted = pipeline.versions.find((v) => v.id === draft?.base_version_id);
  if (drafted) return drafted.id;
  const asked = pipeline.versions.find((v) => String(v.version) === requested);
  return (asked ?? pipeline.versions[0])?.id;
}

export function PipelineBuilder() {
  const { id } = useParams<{ id: string }>();
  const requested = useSearchParams().get("version");
  const isClient = useIsClient();
  const specs = useNodeSpecs();
  const pipeline = usePipeline(id);
  const versionId = pipeline.data && isClient ? chooseVersion(pipeline.data, requested) : undefined;
  const version = usePipelineVersion(versionId);

  const failed = specs.error ?? pipeline.error ?? version.error;
  if (failed) {
    const missing = "status" in failed && failed.status === 404;
    return (
      <BuilderMessage
        title={missing ? "This pipeline doesn't exist." : "Couldn't open the pipeline."}
        detail={missing ? undefined : failed.message}
        onRetry={
          missing
            ? undefined
            : () => {
                specs.refetch();
                pipeline.refetch();
                version.refetch();
              }
        }
      />
    );
  }
  if (!specs.data || !pipeline.data || !version.data) {
    return <BuilderMessage title="Loading the builder…" />;
  }
  // Keyed by version: opening another version (the picker, or a save)
  // starts a fresh builder instead of reusing this one's state.
  return (
    <OpenBuilder
      key={version.data.id}
      pipelineId={id}
      pipeline={pipeline.data}
      version={version.data}
      specs={specs.data.specs}
    />
  );
}
