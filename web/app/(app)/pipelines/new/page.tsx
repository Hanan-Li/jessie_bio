"use client";

import { BuilderMessage, OpenBuilder } from "@/components/builder/open-builder";
import { useNodeSpecs } from "@/lib/api/queries";
import { useIsClient } from "@/lib/use-is-client";

export default function NewPipelinePage() {
  const isClient = useIsClient();
  const specs = useNodeSpecs();

  if (specs.error) {
    return (
      <BuilderMessage
        title="Couldn't load the steps."
        detail={specs.error.message}
        onRetry={() => specs.refetch()}
      />
    );
  }
  if (!specs.data || !isClient) return <BuilderMessage title="Loading the builder…" />;
  return <OpenBuilder pipelineId={null} pipeline={null} version={null} specs={specs.data.specs} />;
}
