import { Suspense } from "react";

import { BuilderMessage } from "@/components/builder/open-builder";

import { PipelineBuilder } from "./pipeline-builder";

// Reading the URL (`?version=`) in the browser needs a Suspense boundary,
// so Next can prerender the rest of the page without it.
export default function PipelinePage() {
  return (
    <Suspense fallback={<BuilderMessage title="Loading the builder…" />}>
      <PipelineBuilder />
    </Suspense>
  );
}
