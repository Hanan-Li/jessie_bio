"use client";

import { Plus, X } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import type { ScannedFile } from "@/lib/api/types";
import {
  addColumn,
  addRow,
  type Grid,
  relativePath,
  removeColumn,
  renameColumn,
  setFile,
  setValue,
  updateRow,
} from "@/lib/datasets/grid";

/** Radix's Select can't hold an empty value, so "no file" has a name. */
const NO_FILE = "__none__";

/**
 * The samplesheet grid (docs/design/samplesheets.md §5, §6): one row per
 * sample, with its files and a value for each metadata column. Every edit
 * goes through `onChange` with a new grid; the page keeps it.
 */
export function SampleGrid({
  grid,
  files,
  folder,
  onChange,
}: {
  grid: Grid;
  /** Everything the scan found, for the file pickers. */
  files: ScannedFile[];
  /** The scanned folder, so files are shown relative to it. */
  folder: string;
  onChange: (grid: Grid) => void;
}) {
  const reads = grid.paired ? ["Read 1", "Read 2"] : ["File"];

  return (
    <div className="space-y-2">
      <div className="overflow-x-auto rounded-lg border">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead className="w-8">
                <span className="sr-only">Include</span>
              </TableHead>
              <TableHead className="min-w-36">Sample</TableHead>
              {reads.map((read) => (
                <TableHead key={read} className="min-w-48">
                  {read}
                </TableHead>
              ))}
              {grid.columns.map((column, index) => (
                <TableHead key={index} className="min-w-36">
                  <div className="flex items-center gap-1">
                    <Input
                      aria-label={`Column ${index + 1} name`}
                      value={column}
                      className="h-7 font-medium"
                      onChange={(event) => onChange(renameColumn(grid, index, event.target.value))}
                    />
                    <Button
                      variant="ghost"
                      size="icon"
                      className="size-7"
                      aria-label={`Remove column ${column}`}
                      onClick={() => onChange(removeColumn(grid, index))}
                    >
                      <X className="size-3.5" aria-hidden />
                    </Button>
                  </div>
                </TableHead>
              ))}
              <TableHead className="w-10">
                <Button
                  variant="ghost"
                  size="icon"
                  className="size-7"
                  aria-label="Add a column"
                  onClick={() => onChange(addColumn(grid))}
                >
                  <Plus className="size-4" aria-hidden />
                </Button>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {grid.rows.map((row) => (
              <TableRow key={row.key} className={row.include ? undefined : "opacity-50"}>
                <TableCell>
                  <Checkbox
                    aria-label={`Include ${row.sample || "this sample"}`}
                    checked={row.include}
                    onCheckedChange={(checked) =>
                      onChange(updateRow(grid, row.key, { include: checked === true }))
                    }
                  />
                </TableCell>
                <TableCell>
                  <Input
                    aria-label="Sample name"
                    value={row.sample}
                    placeholder="name"
                    className="h-8"
                    onChange={(event) =>
                      onChange(updateRow(grid, row.key, { sample: event.target.value }))
                    }
                  />
                </TableCell>
                {row.files.map((fileId, index) => (
                  <TableCell key={index}>
                    <Select
                      value={fileId ?? NO_FILE}
                      onValueChange={(value) =>
                        onChange(setFile(grid, row.key, index, value === NO_FILE ? null : value))
                      }
                    >
                      <SelectTrigger
                        aria-label={`${reads[index]} of ${row.sample || "this sample"}`}
                        className="h-8 w-full font-mono text-xs"
                      >
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value={NO_FILE}>
                          <span className="text-muted-foreground">No file</span>
                        </SelectItem>
                        {files.map((file) => (
                          <SelectItem key={file.file_id} value={file.file_id}>
                            <span className="font-mono text-xs">
                              {relativePath(file.path, folder)}
                            </span>
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  </TableCell>
                ))}
                {grid.columns.map((column, index) => (
                  <TableCell key={index}>
                    <Input
                      aria-label={`${column} of ${row.sample || "this sample"}`}
                      value={row.metadata[column] ?? ""}
                      className="h-8"
                      onChange={(event) =>
                        onChange(setValue(grid, row.key, column, event.target.value))
                      }
                    />
                  </TableCell>
                ))}
                <TableCell />
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
      <Button variant="outline" size="sm" onClick={() => onChange(addRow(grid))}>
        <Plus className="size-4" aria-hidden /> Add a sample
      </Button>
    </div>
  );
}
