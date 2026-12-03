import { CircleAlert } from "lucide-react";

import type { Pill, Tone } from "@/lib/runs/states";
import { cn } from "@/lib/utils";

// Full class names, written out, so Tailwind finds them in the source.
const FILLED: Record<Tone, string> = {
  blue: "bg-sky-100 text-sky-800 dark:bg-sky-950 dark:text-sky-300",
  green: "bg-emerald-100 text-emerald-800 dark:bg-emerald-950 dark:text-emerald-300",
  red: "bg-red-100 text-red-800 dark:bg-red-950 dark:text-red-300",
  grey: "bg-muted text-muted-foreground",
};
const OUTLINED: Record<Tone, string> = {
  blue: "border-sky-400 text-sky-800 dark:text-sky-300",
  green: "border-emerald-400 text-emerald-800 dark:text-emerald-300",
  red: "border-red-400 text-red-800 dark:text-red-300",
  grey: "border-border text-muted-foreground",
};

/** One state, as docs/UX.md §5.1 names and colours it. */
export function StatePill({ pill, className }: { pill: Pill; className?: string }) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap",
        pill.outline ? OUTLINED[pill.tone] : ["border-transparent", FILLED[pill.tone]],
        pill.struck && "line-through",
        className,
      )}
    >
      {pill.alarm && <CircleAlert className="size-3" aria-hidden />}
      {pill.label}
    </span>
  );
}
