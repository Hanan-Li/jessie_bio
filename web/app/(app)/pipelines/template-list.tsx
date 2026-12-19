"use client";

import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useRouter } from "next/navigation";

import { Button } from "@/components/ui/button";
import { api } from "@/lib/api/client";
import { queryKeys, usePipelines, useTemplates } from "@/lib/api/queries";
import type { PipelineCreated, Template } from "@/lib/api/types";
import { freeName } from "@/lib/builder/names";

/**
 * Pipelines to start from (docs/design/quantification.md §7). "Use" saves
 * the template's canvas as a new pipeline, under a name nobody uses yet,
 * and opens it in the builder: from there it is an ordinary pipeline.
 *
 * Templates are a shortcut, not the page's subject, so while they load or
 * if they fail the section simply isn't there.
 */
export function TemplateList() {
  const templates = useTemplates();
  const list = templates.data?.templates ?? [];
  if (list.length === 0) return null;
  return (
    <section className="mb-8">
      <h2 className="mb-2 text-sm font-medium">Start from a template</h2>
      <ul className="grid gap-3 sm:grid-cols-2">
        {list.map((template) => (
          <TemplateCard key={template.id} template={template} />
        ))}
      </ul>
    </section>
  );
}

function TemplateCard({ template }: { template: Template }) {
  const router = useRouter();
  const queryClient = useQueryClient();
  const pipelines = usePipelines();

  const use = useMutation({
    mutationFn: () => {
      const taken = (pipelines.data?.pipelines ?? []).map((p) => p.name);
      return api<PipelineCreated>("/api/pipelines", {
        method: "POST",
        body: {
          name: freeName(template.name, taken),
          canvas: template.canvas,
          layout: template.layout,
        },
      });
    },
    onSuccess: async (created) => {
      await queryClient.invalidateQueries({ queryKey: queryKeys.pipelines });
      router.push(`/pipelines/${created.pipeline_id}`);
    },
  });

  const steps = template.canvas.nodes.length;
  return (
    <li className="flex flex-col rounded-lg border p-4 text-sm">
      <p className="font-medium">{template.name}</p>
      <p className="mt-1 flex-1 text-muted-foreground">{template.description}</p>
      <div className="mt-3 flex items-center gap-3">
        <Button
          size="sm"
          variant="outline"
          onClick={() => use.mutate()}
          // The name must be checked against the list, so wait for it.
          disabled={use.isPending || !pipelines.data}
        >
          {use.isPending ? "Creating…" : "Use this template"}
        </Button>
        <span className="text-xs text-muted-foreground">
          {steps} step{steps === 1 ? "" : "s"}
        </span>
      </div>
      {use.error && (
        <p role="alert" className="mt-2 text-destructive">
          Couldn&apos;t create the pipeline: {use.error.message}
        </p>
      )}
    </li>
  );
}
