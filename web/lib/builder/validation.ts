/**
 * Live validation (docs/UX.md §4.4): the draft is sent to
 * `POST /api/validate` after 500 ms without changes. The answer is either
 * valid, or the list of problems; any other failure (the API is down)
 * is an error the toolbar shows separately.
 */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";

import { ApiError, api } from "@/lib/api/client";
import type { Canvas } from "@/lib/api/types";

import { toProblems, type Problem } from "./problems";

export type Verdict = { valid: true } | { valid: false; problems: Problem[] };

/** `value`, but only once it has stopped changing for `ms`. */
export function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = setTimeout(() => setSettled(value), ms);
    return () => clearTimeout(timer);
  }, [value, ms]);
  return settled;
}

export async function validateCanvas(canvas: Canvas): Promise<Verdict> {
  try {
    await api("/api/validate", { method: "POST", body: { canvas } });
    return { valid: true };
  } catch (error) {
    if (error instanceof ApiError && error.code === "invalid_pipeline") {
      return { valid: false, problems: toProblems(error.details) };
    }
    throw error;
  }
}

export function useValidation(canvas: Canvas) {
  const settled = useDebounced(canvas, 500);
  const query = useQuery({
    // The canvas itself is the key: the same canvas is checked once, and
    // undoing back to it reuses the earlier answer.
    queryKey: ["validate", settled],
    queryFn: () => validateCanvas(settled),
    // Keep showing the last answer while the next one is on its way, so
    // markers don't flicker off and on with every edit.
    placeholderData: keepPreviousData,
    staleTime: Infinity,
    retry: false,
  });
  // Still checking: the latest edit hasn't been sent yet, or its answer
  // hasn't arrived.
  const checking = settled !== canvas || query.isFetching;
  return { verdict: query.data, error: query.error, checking };
}
