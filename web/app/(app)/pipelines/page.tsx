import { PipelineList } from "./pipeline-list";

// The page itself is a Server Component with no data of its own: Next can
// prerender its frame, and the list (a Client Component) fetches in the
// browser.
export default function PipelinesPage() {
  return (
    <div className="max-w-4xl">
      <h1 className="text-xl font-semibold">Pipelines</h1>
      <p className="mt-1 mb-6 text-sm text-muted-foreground">
        Each save makes a new version; runs always record the exact version they used.
      </p>
      <PipelineList />
    </div>
  );
}
