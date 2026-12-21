/**
 * The samplesheet builder's grid (docs/design/samplesheets.md §5, §6), as
 * plain data and pure functions, so every edit is easy to test.
 *
 * The grid starts from the API's proposal (samples paired and named from
 * the file names) and the scientist edits it: renames samples, swaps
 * files, leaves samples out, and fills in metadata columns. Whether the
 * result is a valid dataset is the API's call (`POST /api/datasets/check`);
 * nothing here judges it.
 */
import type { NewDataset, ProposedSamples, ScannedFile } from "@/lib/api/types";

export type GridRow = {
  /** Stable across edits, for React's `key`; never sent. */
  key: string;
  /** Left out of the dataset when unticked. */
  include: boolean;
  sample: string;
  /** File ids: [R1, R2] when paired, [file] when single-end; `null` until chosen. */
  files: (string | null)[];
  /** Column name → value. */
  metadata: Record<string, string>;
};

export type Grid = {
  /** Two files per sample, or one. */
  paired: boolean;
  /** Metadata column names, in order. */
  columns: string[];
  rows: GridRow[];
};

/** What most RNA-seq experiments record; a scientist can rename or remove them. */
export const DEFAULT_COLUMNS = ["condition", "replicate"];

export function gridFromProposal(proposed: ProposedSamples): Grid {
  // A scan with no pairs at all is single-end (the API proposes one file
  // per sample then); any pair makes the whole dataset paired.
  const paired = proposed.samples.some((sample) => sample.file_ids.length === 2);
  return {
    paired,
    columns: [...DEFAULT_COLUMNS],
    rows: proposed.samples.map((sample, index) => ({
      key: `p${index}`,
      include: true,
      sample: sample.sample,
      files: paired
        ? [sample.file_ids[0] ?? null, sample.file_ids[1] ?? null]
        : [sample.file_ids[0] ?? null],
      metadata: {},
    })),
  };
}

/** The request body for check and create: included rows only, chosen files only. */
export function datasetBody(name: string, agentId: string, grid: Grid): NewDataset {
  return {
    name,
    location: { agent_id: agentId },
    columns: grid.columns,
    samples: grid.rows
      .filter((row) => row.include)
      .map((row) => ({
        sample: row.sample.trim(),
        files: row.files.filter((id): id is string => id !== null).map((file_id) => ({ file_id })),
        metadata: Object.fromEntries(
          grid.columns
            .map((column) => [column, (row.metadata[column] ?? "").trim()] as const)
            .filter(([, value]) => value !== ""),
        ),
      })),
  };
}

export function updateRow(grid: Grid, key: string, change: Partial<Omit<GridRow, "key">>): Grid {
  return {
    ...grid,
    rows: grid.rows.map((row) => (row.key === key ? { ...row, ...change } : row)),
  };
}

export function setFile(grid: Grid, key: string, index: number, fileId: string | null): Grid {
  return {
    ...grid,
    rows: grid.rows.map((row) =>
      row.key === key
        ? { ...row, files: row.files.map((file, i) => (i === index ? fileId : file)) }
        : row,
    ),
  };
}

export function setValue(grid: Grid, key: string, column: string, value: string): Grid {
  return {
    ...grid,
    rows: grid.rows.map((row) =>
      row.key === key ? { ...row, metadata: { ...row.metadata, [column]: value } } : row,
    ),
  };
}

/** A new, empty sample at the end, for files the proposal left out. */
export function addRow(grid: Grid): Grid {
  const taken = new Set(grid.rows.map((row) => row.key));
  let n = grid.rows.length;
  while (taken.has(`n${n}`)) n += 1;
  return {
    ...grid,
    rows: [
      ...grid.rows,
      {
        key: `n${n}`,
        include: true,
        sample: "",
        files: grid.paired ? [null, null] : [null],
        metadata: {},
      },
    ],
  };
}

/** A new column, named `column_1`, `column_2`, … until renamed. */
export function addColumn(grid: Grid): Grid {
  let n = 1;
  while (grid.columns.includes(`column_${n}`)) n += 1;
  return { ...grid, columns: [...grid.columns, `column_${n}`] };
}

/** Rename a column, keeping every row's value for it. */
export function renameColumn(grid: Grid, index: number, name: string): Grid {
  const old = grid.columns[index];
  if (old === undefined || old === name) return grid;
  return {
    ...grid,
    columns: grid.columns.map((column, i) => (i === index ? name : column)),
    rows: grid.rows.map((row) => {
      const { [old]: value, ...rest } = row.metadata;
      return { ...row, metadata: value === undefined ? rest : { ...rest, [name]: value } };
    }),
  };
}

export function removeColumn(grid: Grid, index: number): Grid {
  const old = grid.columns[index];
  if (old === undefined) return grid;
  return {
    ...grid,
    columns: grid.columns.filter((_, i) => i !== index),
    rows: grid.rows.map((row) => ({
      ...row,
      metadata: Object.fromEntries(
        Object.entries(row.metadata).filter(([column]) => column !== old),
      ),
    })),
  };
}

/** Scanned files that no included sample uses, in scan order. */
export function unusedFiles(grid: Grid, files: ScannedFile[]): ScannedFile[] {
  const used = new Set(
    grid.rows.filter((row) => row.include).flatMap((row) => row.files.filter((id) => id !== null)),
  );
  return files.filter((file) => !used.has(file.file_id));
}

/** A file's path below the scanned folder: `run42/A_R1.fq.gz`. */
export function relativePath(path: string, folder: string): string {
  const prefix = folder.endsWith("/") ? folder : `${folder}/`;
  return path.startsWith(prefix) ? path.slice(prefix.length) : path;
}
