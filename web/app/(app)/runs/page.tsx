import { RunList } from "./run-list";

// The frame is static; the list (a Client Component) fetches and polls in
// the browser.
export default function RunsPage() {
  return (
    <div className="max-w-5xl">
      <h1 className="text-xl font-semibold">Runs</h1>
      <p className="mt-1 mb-6 text-sm text-muted-foreground">
        Newest first. Start a run from a pipeline with Run.
      </p>
      <RunList />
    </div>
  );
}
