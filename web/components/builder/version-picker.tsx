"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import type { PipelineView } from "@/lib/api/types";
import { discardDraft } from "@/lib/builder/drafts";
import { dateTime } from "@/lib/format";

/**
 * Open another saved version. With unsaved changes, ask first: the draft
 * belongs to the version it started from, and only one draft is kept per
 * pipeline.
 */
export function VersionPicker({
  pipeline,
  current,
  changed,
}: {
  pipeline: PipelineView;
  current: number;
  changed: boolean;
}) {
  const router = useRouter();
  const [asking, setAsking] = useState<number | null>(null);
  const open = (version: number) => router.push(`/pipelines/${pipeline.id}?version=${version}`);

  return (
    <>
      <Select
        value={String(current)}
        onValueChange={(value) => {
          const version = Number(value);
          if (version === current) return;
          if (changed) setAsking(version);
          else open(version);
        }}
      >
        <SelectTrigger size="sm" aria-label="Version">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          {pipeline.versions.map((v) => (
            <SelectItem key={v.id} value={String(v.version)}>
              v{v.version} · {dateTime(v.created_at)}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <AlertDialog open={asking !== null} onOpenChange={(isOpen) => !isOpen && setAsking(null)}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Discard your draft?</AlertDialogTitle>
            <AlertDialogDescription>
              Your unsaved changes to v{current} will be lost. To keep them, save them as a new
              version first.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep editing</AlertDialogCancel>
            <AlertDialogAction
              onClick={() => {
                discardDraft(pipeline.id);
                if (asking !== null) open(asking);
                setAsking(null);
              }}
            >
              Discard and open v{asking}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
