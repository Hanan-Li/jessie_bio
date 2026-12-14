"use client";

import { ExternalLink, FileText } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { Skeleton } from "@/components/ui/skeleton";
import { useRunFileLink, useRunFileText } from "@/lib/api/queries";
import type { JobView, RunFileView } from "@/lib/api/types";
import { formatBytes } from "@/lib/launch/launch";
import { logsOf, reportLabel, reportsByStep, tail } from "@/lib/runs/files";
import { cn } from "@/lib/utils";

/**
 * A job's reports, by step (docs/design/reports.md §5): one button per
 * report, which opens it in a wide dialog. The run page's side panel would
 * be too narrow for MultiQC.
 */
export function Reports({ job }: { job: JobView }) {
  const [open, setOpen] = useState<RunFileView | null>(null);
  const byStep = reportsByStep(job);
  if (byStep.size === 0) return null;
  return (
    <div className="space-y-2">
      <h4 className="text-sm font-medium">Reports</h4>
      {[...byStep].map(([step, reports]) => (
        <div key={step} className="flex flex-wrap items-center gap-2">
          {/* The step's name only when the job has several steps. */}
          {job.nodes.length > 1 && <span className="text-xs text-muted-foreground">{step}</span>}
          {reports.map((report) => (
            <Button
              key={report.id}
              variant="outline"
              size="sm"
              onClick={() => setOpen(report)}
              title={`${report.name} · ${formatBytes(report.size)}`}
            >
              <FileText aria-hidden />
              {reportLabel(report)}
            </Button>
          ))}
        </div>
      ))}
      {open && <ReportDialog report={open} onClose={() => setOpen(null)} />}
    </div>
  );
}

/**
 * One report, in a sandboxed iframe (docs/design/reports.md §4). Two
 * layers keep its scripts away from the user's session: the iframe's
 * `sandbox` (scripts allowed, never `allow-same-origin`, so the report
 * gets an opaque origin of its own) and the CSP the API sends with the
 * file, which does the same when the report is opened in a new tab.
 */
function ReportDialog({ report, onClose }: { report: RunFileView; onClose: () => void }) {
  const link = useRunFileLink(report.id);
  const where = [report.node, report.sample].filter(Boolean).join(" · ");
  return (
    <Dialog open onOpenChange={(isOpen) => !isOpen && onClose()}>
      <DialogContent className="flex h-[90vh] flex-col gap-3 sm:max-w-[95vw]">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-1 pr-10">
          <DialogTitle>{where || report.name}</DialogTitle>
          <DialogDescription className="font-mono text-xs">{report.name}</DialogDescription>
          {link.data && (
            <a
              href={link.data.url}
              target="_blank"
              rel="noopener noreferrer"
              className="ml-auto inline-flex items-center gap-1 text-sm underline"
            >
              Open in new tab <ExternalLink className="size-3.5" aria-hidden />
            </a>
          )}
        </div>
        {link.error ? (
          <p role="alert" className="text-sm text-destructive">
            Couldn&apos;t open the report: {link.error.message}
          </p>
        ) : link.data ? (
          <iframe
            src={link.data.url}
            title={`Report: ${where || report.name}`}
            sandbox="allow-scripts"
            referrerPolicy="no-referrer"
            className="min-h-0 w-full flex-1 rounded-md border bg-white"
          />
        ) : (
          <Skeleton className="flex-1" />
        )}
      </DialogContent>
    </Dialog>
  );
}

/** How much of a log is shown before "Show all". */
const LOG_LINES = 60;

/**
 * A job's logs (uploaded when it failed or timed out). The console output
 * comes first: it holds Nextflow's error summary, with the failing
 * command's own error output.
 */
export function Logs({ job }: { job: JobView }) {
  const logs = logsOf(job);
  const [selected, setSelected] = useState<string | undefined>(undefined);
  if (logs.length === 0) return null;
  const current = logs.find((log) => log.id === selected) ?? logs[0];
  const attempts = new Set(logs.map((log) => log.attempt)).size;
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-2">
        <h4 className="text-sm font-medium">Logs</h4>
        {logs.map((log) => (
          <Button
            key={log.id}
            variant={log.id === current.id ? "secondary" : "ghost"}
            size="sm"
            onClick={() => setSelected(log.id)}
            aria-pressed={log.id === current.id}
          >
            {log.name}
            {attempts > 1 && ` (attempt ${log.attempt})`}
          </Button>
        ))}
      </div>
      {/* A key per log: switching logs starts again with the short view. */}
      <LogText key={current.id} log={current} />
    </div>
  );
}

function LogText({ log }: { log: RunFileView }) {
  const text = useRunFileText(log.id);
  const [all, setAll] = useState(false);
  if (text.error) {
    return (
      <p role="alert" className="text-sm text-destructive">
        Couldn&apos;t load {log.name}: {text.error.message}
      </p>
    );
  }
  if (text.data === undefined) return <Skeleton className="h-32" />;
  const shown = all ? { text: text.data, cut: false } : tail(text.data, LOG_LINES);
  return (
    <div className="space-y-1">
      {shown.cut && (
        <Button variant="link" size="sm" className="h-auto p-0" onClick={() => setAll(true)}>
          Show all {formatBytes(log.size)} (the last {LOG_LINES} lines are below)
        </Button>
      )}
      <pre
        className={cn(
          "overflow-auto rounded-md border bg-muted p-3 font-mono text-xs whitespace-pre-wrap",
          all ? "max-h-[70vh]" : "max-h-96",
        )}
      >
        {shown.text}
      </pre>
    </div>
  );
}
