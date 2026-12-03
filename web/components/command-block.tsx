"use client";

import { Check, Copy } from "lucide-react";
import { useState } from "react";

import { Button } from "@/components/ui/button";

/**
 * A shell command to copy and run elsewhere: setup steps the UI can't do
 * itself (registering files on another machine, handing out a token).
 */
export function CommandBlock({ command }: { command: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(command);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      // No clipboard (a plain-HTTP origin): the text can still be selected.
    }
  };
  return (
    <div className="relative rounded-md bg-muted">
      <pre className="overflow-x-auto p-3 pr-12 font-mono text-xs whitespace-pre-wrap">
        {command}
      </pre>
      <Button
        variant="ghost"
        size="icon"
        className="absolute top-1 right-1 size-8"
        onClick={copy}
        aria-label={copied ? "Copied" : "Copy the command"}
      >
        {copied ? (
          <Check className="size-4" aria-hidden />
        ) : (
          <Copy className="size-4" aria-hidden />
        )}
      </Button>
    </div>
  );
}
