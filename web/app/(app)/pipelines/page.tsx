import { Plus } from "lucide-react";
import Link from "next/link";

import { Button } from "@/components/ui/button";

import { PipelineList } from "./pipeline-list";
import { TemplateList } from "./template-list";

// The page itself is a Server Component with no data of its own: Next can
// prerender its frame, and the list (a Client Component) fetches in the
// browser.
export default function PipelinesPage() {
  return (
    <div className="max-w-4xl">
      <div className="flex items-center justify-between">
        <h1 className="text-xl font-semibold">Pipelines</h1>
        <Button asChild>
          <Link href="/pipelines/new">
            <Plus />
            New pipeline
          </Link>
        </Button>
      </div>
      <p className="mt-1 mb-6 text-sm text-muted-foreground">
        Each save makes a new version; runs always record the exact version they used.
      </p>
      <TemplateList />
      <PipelineList />
    </div>
  );
}
