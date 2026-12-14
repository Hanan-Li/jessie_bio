"use client";

import { Download } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { apiDownload } from "@/lib/api/client";

/**
 * Export the saved version as Nextflow projects in a zip (docs/design/
 * compiler.md §4), to run anywhere with plain Nextflow. Shown beside Run,
 * and like Run only without unsaved changes: the export is of a saved
 * version, compiled by the server.
 */
export function ExportButton({ versionId }: { versionId: string }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const download = async () => {
    setBusy(true);
    setError(null);
    try {
      const { blob, fileName } = await apiDownload(`/api/pipeline-versions/${versionId}/export`);
      // Hand the bytes to the browser as a temporary URL and "click" a
      // link to it: the usual way to save a fetched file. The URL is
      // released once the browser has started the download.
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = fileName;
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 0);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : "Export failed.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      {error && (
        <span className="text-xs text-destructive" role="alert">
          {error}
        </span>
      )}
      <Button
        size="sm"
        variant="outline"
        onClick={download}
        disabled={busy}
        title="Download this version as Nextflow projects, to run with plain Nextflow"
      >
        <Download />
        Export
      </Button>
    </>
  );
}
