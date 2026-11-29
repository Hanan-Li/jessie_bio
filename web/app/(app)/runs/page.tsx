import { ComingSoon } from "@/components/coming-soon";

export default function RunsPage() {
  return (
    <ComingSoon
      title="Runs"
      what="Every run, newest first, with its state and progress. Opening one shows each step as it runs, and its outputs."
      meanwhile="Not built yet. For now, a run's status is GET /api/runs/{id}."
    />
  );
}
