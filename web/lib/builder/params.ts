/**
 * Step settings in the inspector (docs/design/compiler.md §4): what a field
 * shows, and whether what someone typed is a value the server will accept.
 *
 * The server is the authority: it checks every value again on validate and
 * launch. These checks mirror its rules so the form can say what's wrong
 * while the person is still typing, instead of after a round trip.
 */
import type { SpecParam } from "@/lib/api/types";

import type { ParamValue } from "./operations";

export type Checked = { value: ParamValue } | { error: string };

/** The value a step runs with: the one it set, or the default. */
export function currentValue(param: SpecParam, params: Record<string, unknown> | undefined) {
  const set = params?.[param.name];
  return set === undefined ? param.default : (set as ParamValue);
}

/** Whether the step sets this setting itself (rather than using the default). */
export function isSet(param: SpecParam, params: Record<string, unknown> | undefined) {
  return params?.[param.name] !== undefined;
}

/** Text a setting may hold: the same characters the compiler allows. */
const SAFE_TEXT = /^[\p{L}\p{N} _.,:+-]*$/u;

/**
 * Check what was typed into a field. Booleans and choices come from
 * controls that can only produce valid values, so only typed fields
 * (numbers and text) arrive here as strings.
 */
export function checkTyped(param: SpecParam, typed: string): Checked {
  switch (param.type) {
    case "integer":
    case "number": {
      const text = typed.trim();
      const number = Number(text);
      if (text === "" || !Number.isFinite(number)) return { error: "Enter a number." };
      if (param.type === "integer" && !Number.isInteger(number)) {
        return { error: "Enter a whole number." };
      }
      if (param.min != null && number < param.min) {
        return { error: `Must be at least ${param.min}.` };
      }
      if (param.max != null && number > param.max) {
        return { error: `Must be at most ${param.max}.` };
      }
      return { value: number };
    }
    case "text": {
      if ([...typed].length > param.max_length) {
        return { error: `At most ${param.max_length} characters.` };
      }
      if (!SAFE_TEXT.test(typed)) {
        return { error: "Only letters, digits, spaces and _ . , : + - are allowed." };
      }
      return { value: typed };
    }
    case "boolean":
      return { value: typed === "true" };
    case "choice":
      return param.choices.includes(typed)
        ? { value: typed }
        : { error: `Pick one of ${param.choices.join(", ")}.` };
  }
}

/** A short "what are the rules" line under a field, or nothing. */
export function hint(param: SpecParam): string | null {
  switch (param.type) {
    case "integer":
    case "number": {
      const { min, max } = param;
      if (min != null && max != null) return `${min} to ${max}`;
      if (min != null) return `At least ${min}`;
      if (max != null) return `At most ${max}`;
      return null;
    }
    default:
      return null;
  }
}

/** A value as a field shows it: `true` as "Yes", "" as "(empty)". */
export function valueInWords(value: ParamValue, param?: SpecParam): string {
  if (typeof value === "boolean") return value ? "Yes" : "No";
  // A choice's label, where the spec gives one ("Human (GRCh38, …)").
  if (param?.type === "choice" && typeof value === "string" && param.labels[value]) {
    return param.labels[value];
  }
  if (value === "") return "(empty)";
  return String(value);
}
