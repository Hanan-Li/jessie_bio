import { describe, expect, it } from "vitest";

import type {
  AgentView,
  ComputeEnvView,
  DatasetSummary,
  LaunchProblemDetail,
  RunInput,
} from "@/lib/api/types";

import {
  agentsInWords,
  datasetInWords,
  datasetUnavailable,
  defaultEnv,
  envsByReadiness,
  formatBytes,
  inputLabel,
  launchBlocker,
  launchProblems,
} from "./launch";

function agent(status: AgentView["status"]): AgentView {
  return {
    id: status,
    name: status,
    agent_version: null,
    last_seen_at: null,
    data_roots: null,
    status,
    current_jobs: [],
  };
}

function env(id: string, agents: AgentView[]): ComputeEnvView {
  return { id, nextflow_version: "26.10.5", time_limit_secs: null, created_at: "", agents };
}

const reads: DatasetSummary = {
  id: "d1",
  name: "ggal reads",
  location: { agent_id: "a1", agent_name: "dev", compute_env: "laptop" },
  samples: 4,
  files: 8,
  total_size: 1_400_000,
  created_at: "",
};

const input: RunInput = {
  name: "fastqc_1__reads",
  node: "fastqc_1",
  port: "reads",
  type: { format: "fastq", paired: true },
  cardinality: "per_sample",
};

describe("environments", () => {
  it("counts online agents", () => {
    expect(agentsInWords(env("e", []))).toBe("No agents yet");
    expect(agentsInWords(env("e", [agent("offline"), agent("never_connected")]))).toBe(
      "No agent online",
    );
    expect(agentsInWords(env("e", [agent("online"), agent("offline")]))).toBe("1 online");
  });

  it("preselects one that can start now", () => {
    const envs = [env("cluster", [agent("offline")]), env("laptop", [agent("online")])];
    expect(defaultEnv(envs)).toBe("laptop");
    expect(defaultEnv([env("cluster", [])])).toBe("cluster");
    expect(defaultEnv([])).toBeUndefined();
  });

  it("lists ready environments first, then by name", () => {
    const envs = [
      env("a-empty", []),
      env("b-offline", [agent("offline")]),
      env("d-online", [agent("online")]),
      env("c-online", [agent("offline"), agent("online")]),
    ];
    expect(envsByReadiness(envs).map((e) => e.id)).toEqual([
      "c-online",
      "d-online",
      "b-offline",
      "a-empty",
    ]);
  });
});

describe("datasets", () => {
  it("says why one in another environment can't be used", () => {
    expect(datasetUnavailable(reads, "laptop")).toBeNull();
    expect(datasetUnavailable(reads, "cluster")).toBe("On dev in laptop, not in this environment");
  });

  it("summarises a dataset", () => {
    expect(datasetInWords(reads)).toBe("4 samples, 8 files, 1.4 MB");
    expect(datasetInWords({ ...reads, samples: 1, files: 1, total_size: 28 })).toBe(
      "1 sample, 1 file, 28 B",
    );
  });

  it("formats sizes", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(999)).toBe("999 B");
    expect(formatBytes(1500)).toBe("1.5 kB");
    expect(formatBytes(25_000_000)).toBe("25 MB");
    expect(formatBytes(3e15)).toBe("3000 TB");
  });
});

describe("launch", () => {
  it("names an input by its port and step", () => {
    expect(inputLabel(input)).toBe("Reads for fastqc_1");
    expect(inputLabel({ ...input, port: "multiqc_files", node: "multiqc_1" })).toBe(
      "Multiqc files for multiqc_1",
    );
  });

  it("says what is missing", () => {
    const two = [input, { ...input, name: "other" }];
    expect(launchBlocker({ env: undefined, inputs: two, chosen: {} })).toBe("Choose where to run");
    expect(launchBlocker({ env: "laptop", inputs: two, chosen: {} })).toBe(
      "Choose datasets for 2 inputs",
    );
    expect(launchBlocker({ env: "laptop", inputs: two, chosen: { other: "d1" } })).toBe(
      "Choose a dataset for the input",
    );
    expect(
      launchBlocker({ env: "laptop", inputs: two, chosen: { other: "d1", [input.name]: "d1" } }),
    ).toBeNull();
    expect(launchBlocker({ env: "laptop", inputs: [], chosen: {} })).toBeNull();
  });

  it("puts each server problem on the row it concerns", () => {
    const { byInput, general } = launchProblems([
      {
        code: "wrong_file_count",
        message: "…",
        input: "fastqc_1__reads",
        sample: "gut",
        ty: "paired reads",
        expected: 2,
        found: 1,
      },
      {
        code: "dataset_elsewhere",
        message: "…",
        input: "fastqc_1__reads",
        dataset: "d1",
        dataset_env: "cluster",
        compute_env: "laptop",
      },
      { code: "unknown_input", message: "`x` is not an input of this pipeline", input: "x" },
      { code: "inputs_on_different_agents", message: "…", job: 0 },
      // A code added to the API after this UI was built: not in the
      // generated types, so it takes a cast to write here.
      {
        code: "something_new",
        message: "A problem this UI doesn't know yet",
      } as unknown as LaunchProblemDetail,
    ]);
    expect(byInput).toEqual({
      fastqc_1__reads: [
        "Sample gut has 1 file, but this input takes 2 files per sample (paired reads).",
        "This dataset is in cluster, not laptop.",
      ],
    });
    expect(general).toEqual([
      "`x` is not an input of this pipeline",
      "Some inputs are on different agents, and one step needs them together. Register them on one agent.",
      "A problem this UI doesn't know yet",
    ]);
  });

  it("names the step that can't take the dataset's reads", () => {
    const { general } = launchProblems([
      {
        code: "reads_dont_fit",
        message: "…",
        from: "fastp_1.reads",
        to: "fastqc_1.reads",
        given: "single-end",
        needed: "paired",
      },
    ]);
    expect(general).toEqual([
      "fastqc_1 takes paired reads, but with the chosen dataset it gets single-end reads. " +
        "Choose a dataset of paired reads, or use a version of fastqc_1 that takes either.",
    ]);
  });
});
