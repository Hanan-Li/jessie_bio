/**
 * Validation errors in plain words, each pinned to what it is about
 * (docs/UX.md §5.2). The server's `422 invalid_pipeline` lists every
 * problem in `details`, typed by `code`; this turns each into a message a
 * scientist can act on and says where to draw it: on a step, or on an
 * edge.
 */
import type { PortRef, SemanticType } from "@/lib/api/types";

import { formatName } from "./words";

export type Problem = {
  code: string;
  message: string;
  /** The steps to mark. */
  nodes: string[];
  /** The setting to mark, when it is about one. */
  param?: string;
  /** The edge to mark, when it is about one. */
  edge?: { from: PortRef; to: PortRef };
};

/** One entry of `details`: the error's fields plus the server's message. */
type Detail = Record<string, unknown> & { code?: string; message?: string };

/** `"fastqc_1.zip"` → `{ node: "fastqc_1", port: "zip" }`. Node ids have no dots. */
function splitPort(text: unknown): PortRef {
  const value = String(text ?? "");
  const dot = value.indexOf(".");
  return dot < 0
    ? { node: value, port: "" }
    : { node: value.slice(0, dot), port: value.slice(dot + 1) };
}

export function toProblems(details: unknown): Problem[] {
  if (!Array.isArray(details)) return [];
  return details.map((raw: Detail) => {
    const node = typeof raw.node === "string" ? raw.node : "";
    const code = raw.code ?? "unknown";
    switch (code) {
      case "type_mismatch": {
        const from = splitPort(raw.from);
        const to = splitPort(raw.to);
        const output = raw.output as SemanticType | undefined;
        const input = raw.input as SemanticType | undefined;
        const gives = output ? formatName(output) : "its output";
        const needs = input ? formatName(input) : "another type";
        return {
          code,
          message: `${from.node}'s ${from.port} (${gives}) can't feed ${to.node}'s ${to.port}: it needs ${needs}.`,
          nodes: [from.node, to.node],
          edge: { from, to },
        };
      }
      case "input_connected_twice":
        return {
          code,
          message: `${node}'s ${raw.port} has more than one connection. Remove one.`,
          nodes: [node],
        };
      case "cycle":
        return {
          code,
          message: `${node} is part of a loop. Pipelines run in one direction.`,
          nodes: [node],
        };
      case "unknown_spec":
        return {
          code,
          message: `${node} uses ${raw.spec} ${raw.version}, which is no longer in the library. Replace the step.`,
          nodes: [node],
        };
      case "unknown_node":
      case "unknown_input_port":
      case "unknown_output_port":
        return {
          code,
          message: "A connection points to a step or port that doesn't exist. Remove it.",
          nodes: node ? [node] : [],
        };
      case "unknown_param":
        return {
          code,
          message: `${node} has a setting called ${raw.param}, which this step doesn't have.`,
          nodes: [node],
          param: String(raw.param),
        };
      case "invalid_param":
        // `reason` reads on from the setting's name: "must be at most 10".
        return {
          code,
          message: `${node}'s ${raw.param} setting ${raw.reason}.`,
          nodes: [node],
          param: String(raw.param),
        };
      default:
        // Includes the ids the UI generates itself (duplicate_node_id,
        // invalid_node_id): only a hand-edited draft gets these.
        return { code, message: raw.message ?? code, nodes: node ? [node] : [] };
    }
  });
}
