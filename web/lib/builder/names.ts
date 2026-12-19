/**
 * A pipeline name nobody uses yet: `base`, else `base 2`, `base 3`, …
 * Saving under a taken name would add a version to that other pipeline,
 * so a pipeline made from a template gets a free name.
 */
export function freeName(base: string, taken: Iterable<string>): string {
  const used = new Set(taken);
  if (!used.has(base)) return base;
  let n = 2;
  while (used.has(`${base} ${n}`)) n += 1;
  return `${base} ${n}`;
}
