/**
 * The launch dialog's rules and words (docs/UX.md §4.5), kept out of React
 * so they are easy to test. The server still decides: these only explain
 * its answers and keep the dialog from offering choices it would refuse.
 */
import type {
  ComputeEnvView,
  DatasetSummary,
  LaunchProblemDetail,
  RunInput,
} from "@/lib/api/types";

/** "1 online", "No agent online", "No agents yet". */
export function agentsInWords(env: ComputeEnvView): string {
  if (env.agents.length === 0) return "No agents yet";
  const online = env.agents.filter((agent) => agent.status === "online").length;
  return online === 0 ? "No agent online" : `${online} online`;
}

export function hasOnlineAgent(env: ComputeEnvView): boolean {
  return env.agents.some((agent) => agent.status === "online");
}

/**
 * Environments with an agent online first, then those with agents, then
 * empty ones; by name within each. Stable, so the page doesn't jump about
 * between refreshes unless an agent comes or goes.
 */
export function envsByReadiness(envs: ComputeEnvView[]): ComputeEnvView[] {
  const rank = (env: ComputeEnvView) => (hasOnlineAgent(env) ? 0 : env.agents.length > 0 ? 1 : 2);
  return [...envs].sort((a, b) => rank(a) - rank(b) || a.id.localeCompare(b.id));
}

/** Preselect an environment that can start the run now, else the first. */
export function defaultEnv(envs: ComputeEnvView[]): string | undefined {
  return (envs.find(hasOnlineAgent) ?? envs[0])?.id;
}

/**
 * Why a dataset can't be used in `env`, or `null` if it can. Launch only
 * accepts datasets on an agent of the run's environment, because the
 * files never leave that agent's disk.
 */
export function datasetUnavailable(dataset: DatasetSummary, env: string): string | null {
  const { agent_name, compute_env } = dataset.location;
  return compute_env === env ? null : `On ${agent_name} in ${compute_env}, not in this environment`;
}

/** "1 sample, 2 files, 1.4 MB". */
export function datasetInWords(dataset: DatasetSummary): string {
  return [
    plural(dataset.samples, "sample"),
    plural(dataset.files, "file"),
    formatBytes(dataset.total_size),
  ].join(", ");
}

/** "Reads for fastqc_1": the port, then the step it feeds. */
export function inputLabel(input: RunInput): string {
  const port = input.port.replaceAll("_", " ");
  return `${port[0].toUpperCase()}${port.slice(1)} for ${input.node}`;
}

/** Why Launch can't be pressed yet, or `null`. */
export function launchBlocker(state: {
  env: string | undefined;
  inputs: RunInput[];
  chosen: Record<string, string | undefined>;
}): string | null {
  if (!state.env) return "Choose where to run";
  const missing = state.inputs.filter((input) => !state.chosen[input.name]).length;
  if (missing === 0) return null;
  return missing === 1 ? "Choose a dataset for the input" : `Choose datasets for ${missing} inputs`;
}

/**
 * A `422 invalid_launch` in plain words, split into problems that belong
 * to one input (shown on its row) and the rest (shown above the rows).
 */
export function launchProblems(details: LaunchProblemDetail[]): {
  byInput: Record<string, string[]>;
  general: string[];
} {
  const byInput: Record<string, string[]> = {};
  const general: string[] = [];
  for (const detail of details) {
    const words = problemInWords(detail);
    // `"input" in detail` narrows the union to the problems that name an
    // input; an unknown input has no row to show it on.
    if ("input" in detail && detail.code !== "unknown_input") {
      (byInput[detail.input] ??= []).push(words);
    } else {
      general.push(words);
    }
  }
  return { byInput, general };
}

/**
 * Each `case` narrows `detail` to that problem's own fields, so
 * `detail.expected` only type-checks where the server sends it.
 */
function problemInWords(detail: LaunchProblemDetail): string {
  switch (detail.code) {
    case "missing_input":
      return "Choose a dataset.";
    case "unknown_dataset":
      return "That dataset no longer exists. Choose another.";
    case "dataset_elsewhere":
      return `This dataset is in ${detail.dataset_env}, not ${detail.compute_env}.`;
    case "wrong_file_count":
      return (
        `Sample ${detail.sample} has ${plural(detail.found, "file")}, but this ` +
        `input takes ${detail.expected === 1 ? "1 file" : `${detail.expected} files`} per sample (${detail.ty}).`
      );
    case "inputs_on_different_agents":
      return "Some inputs are on different agents, and one step needs them together. Register them on one agent.";
    case "unknown_compute_env":
      return "That compute environment no longer exists. Choose another.";
    case "reads_dont_fit": {
      // "fastqc_1.reads" → "fastqc_1": the step, as the canvas names it.
      const step = detail.to.split(".")[0];
      return (
        `${step} takes ${detail.needed} reads, but with the chosen dataset it gets ${detail.given} reads. ` +
        `Choose a dataset of ${detail.needed} reads, or use a version of ${step} that takes either.`
      );
    }
    case "analysis_not_supported":
      return `${detail.node} can't run yet: analysis steps aren't supported.`;
    default:
      // The server's own words for anything else (`unknown_input`, or a
      // problem added after this UI was built).
      return detail.message;
  }
}

function plural(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

/** Decimal units, as file browsers show them: 1 kB = 1000 B. */
export function formatBytes(bytes: number): string {
  const units = ["B", "kB", "MB", "GB", "TB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  const digits = unit === 0 || value >= 10 ? 0 : 1;
  return `${value.toFixed(digits)} ${units[unit]}`;
}
