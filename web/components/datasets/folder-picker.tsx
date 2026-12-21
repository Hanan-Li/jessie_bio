"use client";

import { ChevronRight, FileText, Folder, Loader2 } from "lucide-react";

import { Button } from "@/components/ui/button";
import { useBrowse } from "@/lib/api/queries";
import { formatBytes } from "@/lib/launch/launch";

/**
 * Browse the folders inside one of an agent's data roots
 * (docs/design/samplesheets.md §3). Each folder opened is a browse request
 * the agent answers, usually within a couple of seconds. `path` is relative
 * to `root`, `""` for the root itself.
 */
export function FolderPicker({
  agentId,
  agentName,
  root,
  path,
  onOpen,
  onScan,
  scanning,
}: {
  agentId: string;
  agentName: string;
  root: string;
  path: string;
  onOpen: (path: string) => void;
  onScan: () => void;
  scanning: boolean;
}) {
  const browse = useBrowse(agentId, root, path);
  const parts = path === "" ? [] : path.split("/");
  const listing = browse.data?.state === "done" ? browse.data.listing : null;
  const failed = browse.data?.state === "failed" ? browse.data.error : null;

  return (
    <div className="rounded-lg border">
      <nav
        aria-label="Folder"
        className="flex flex-wrap items-center gap-1 border-b px-3 py-2 font-mono text-xs"
      >
        <button type="button" className="hover:underline" onClick={() => onOpen("")}>
          {root}
        </button>
        {parts.map((part, index) => (
          <span key={index} className="flex items-center gap-1">
            <ChevronRight className="size-3 text-muted-foreground" aria-hidden />
            <button
              type="button"
              className="hover:underline"
              onClick={() => onOpen(parts.slice(0, index + 1).join("/"))}
            >
              {part}
            </button>
          </span>
        ))}
      </nav>

      <div className="max-h-72 overflow-y-auto p-1 text-sm">
        {browse.isPending ? (
          <p className="flex items-center gap-2 p-2 text-muted-foreground">
            <Loader2 className="size-4 animate-spin" aria-hidden /> Asking {agentName} what&apos;s
            here…
          </p>
        ) : browse.error ? (
          <p role="alert" className="p-2 text-destructive">
            {browse.error.message}
          </p>
        ) : failed ? (
          <p role="alert" className="p-2 text-destructive">
            {failed}
          </p>
        ) : listing ? (
          <ul aria-label="Folder contents">
            {parts.length > 0 && (
              <li>
                <button
                  type="button"
                  className="flex w-full items-center gap-2 rounded px-2 py-1 text-left hover:bg-muted"
                  onClick={() => onOpen(parts.slice(0, -1).join("/"))}
                >
                  <Folder className="size-4 text-muted-foreground" aria-hidden /> ..
                </button>
              </li>
            )}
            {listing.folders.map((folder) => (
              <li key={folder}>
                <button
                  type="button"
                  className="flex w-full items-center gap-2 rounded px-2 py-1 text-left hover:bg-muted"
                  onClick={() => onOpen(path === "" ? folder : `${path}/${folder}`)}
                >
                  <Folder className="size-4 text-sky-600" aria-hidden /> {folder}
                </button>
              </li>
            ))}
            {listing.files.map((file) => (
              <li
                key={file.name}
                className="flex items-center gap-2 px-2 py-1 text-muted-foreground"
              >
                <FileText className="size-4" aria-hidden />
                <span className="font-mono text-xs">{file.name}</span>
                <span className="ml-auto text-xs tabular-nums">{formatBytes(file.size)}</span>
              </li>
            ))}
            {listing.folders.length === 0 && listing.files.length === 0 && (
              <li className="p-2 text-muted-foreground">No folders or FASTQ files here.</li>
            )}
            {listing.truncated && (
              <li className="p-2 text-xs text-muted-foreground">
                This folder has more entries than can be listed; some aren&apos;t shown.
              </li>
            )}
          </ul>
        ) : null}
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3 border-t px-3 py-2">
        <p className="text-xs text-muted-foreground">
          {listing
            ? `${listing.files.length} FASTQ file${listing.files.length === 1 ? "" : "s"} here. A scan also looks in subfolders, up to 3 levels down.`
            : "Only FASTQ files (.fastq, .fq, optionally .gz) are shown."}
        </p>
        <Button size="sm" onClick={onScan} disabled={!listing || scanning}>
          Scan this folder
        </Button>
      </div>
    </div>
  );
}
