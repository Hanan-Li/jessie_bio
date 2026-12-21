import { describe, expect, it } from "vitest";

import type { ScannedFile } from "@/lib/api/types";

import {
  addColumn,
  addRow,
  datasetBody,
  gridFromProposal,
  relativePath,
  removeColumn,
  renameColumn,
  setFile,
  setValue,
  unusedFiles,
  updateRow,
} from "./grid";

const paired = gridFromProposal({
  samples: [
    { sample: "ctrl", file_ids: ["c1", "c2"] },
    { sample: "ko", file_ids: ["k1", "k2"] },
  ],
  left_out: ["x"],
  warnings: [],
});

function file(file_id: string): ScannedFile {
  return { file_id, path: `/d/${file_id}.fq`, size: 1, digest: "sha256:00" };
}

describe("gridFromProposal", () => {
  it("starts paired, with the default columns, every sample included", () => {
    expect(paired.paired).toBe(true);
    expect(paired.columns).toEqual(["condition", "replicate"]);
    expect(paired.rows.map((row) => [row.sample, row.files, row.include])).toEqual([
      ["ctrl", ["c1", "c2"], true],
      ["ko", ["k1", "k2"], true],
    ]);
  });

  it("is single-end when no sample has two files", () => {
    const single = gridFromProposal({
      samples: [{ sample: "a", file_ids: ["a"] }],
      left_out: [],
      warnings: [],
    });
    expect(single.paired).toBe(false);
    expect(single.rows[0].files).toEqual(["a"]);
  });
});

describe("datasetBody", () => {
  it("sends included rows, chosen files and filled-in values only", () => {
    let grid = setValue(paired, "p0", "condition", " control ");
    grid = setValue(grid, "p0", "replicate", "  ");
    grid = updateRow(grid, "p1", { include: false });
    grid = addRow(grid);
    grid = updateRow(grid, grid.rows[2].key, { sample: " extra " });
    grid = setFile(grid, grid.rows[2].key, 0, "x");

    expect(datasetBody("Knockout", "agent-1", grid)).toEqual({
      name: "Knockout",
      location: { agent_id: "agent-1" },
      columns: ["condition", "replicate"],
      samples: [
        {
          sample: "ctrl",
          files: [{ file_id: "c1" }, { file_id: "c2" }],
          metadata: { condition: "control" },
        },
        { sample: "extra", files: [{ file_id: "x" }], metadata: {} },
      ],
    });
  });
});

describe("columns", () => {
  it("renaming keeps each row's value", () => {
    const grid = renameColumn(setValue(paired, "p0", "condition", "control"), 0, "group");
    expect(grid.columns).toEqual(["group", "replicate"]);
    expect(grid.rows[0].metadata).toEqual({ group: "control" });
  });

  it("removing drops the values too", () => {
    const grid = removeColumn(setValue(paired, "p0", "condition", "control"), 0);
    expect(grid.columns).toEqual(["replicate"]);
    expect(grid.rows[0].metadata).toEqual({});
  });

  it("new columns get names that aren't taken", () => {
    const grid = addColumn(addColumn(paired));
    expect(grid.columns).toEqual(["condition", "replicate", "column_1", "column_2"]);
  });
});

describe("rows", () => {
  it("a new row is empty and has the grid's number of files", () => {
    const grid = addRow(paired);
    expect(grid.rows[2]).toMatchObject({ sample: "", files: [null, null], include: true });
    expect(new Set(grid.rows.map((row) => row.key)).size).toBe(3);
  });

  it("unused files are those no included row has", () => {
    const grid = updateRow(paired, "p1", { include: false });
    const unused = unusedFiles(grid, ["c1", "c2", "k1", "k2", "x"].map(file));
    expect(unused.map((f) => f.file_id)).toEqual(["k1", "k2", "x"]);
  });
});

it("shows paths below the scanned folder", () => {
  expect(relativePath("/data/run42/A_R1.fq", "/data")).toBe("run42/A_R1.fq");
  expect(relativePath("/data/run42/A_R1.fq", "/data/")).toBe("run42/A_R1.fq");
  expect(relativePath("/other/A.fq", "/data")).toBe("/other/A.fq");
});
