import { describe, expect, it } from "vitest";

import type { SpecParam } from "@/lib/api/types";

import { multiqc2 } from "./fixtures";
import { checkTyped, currentValue, hint, isSet, valueInWords } from "./params";

const param = (name: string): SpecParam => multiqc2.params.find((p) => p.name === name)!;

describe("step settings", () => {
  it("uses the set value, or the default", () => {
    expect(currentValue(param("kmers"), { kmers: 9 })).toBe(9);
    expect(currentValue(param("kmers"), {})).toBe(7);
    expect(currentValue(param("kmers"), undefined)).toBe(7);
    expect(isSet(param("kmers"), { kmers: 7 })).toBe(true);
    expect(isSet(param("kmers"), {})).toBe(false);
  });

  it("checks numbers like the server", () => {
    const kmers = param("kmers");
    expect(checkTyped(kmers, " 9 ")).toEqual({ value: 9 });
    expect(checkTyped(kmers, "11")).toEqual({ error: "Must be at most 10." });
    expect(checkTyped(kmers, "1")).toEqual({ error: "Must be at least 2." });
    expect(checkTyped(kmers, "7.5")).toEqual({ error: "Enter a whole number." });
    expect(checkTyped(kmers, "")).toEqual({ error: "Enter a number." });
    expect(checkTyped(kmers, "abc")).toEqual({ error: "Enter a number." });
    expect(checkTyped(param("cutoff"), "0.01")).toEqual({ value: 0.01 });
    expect(hint(kmers)).toBe("2 to 10");
    expect(hint(param("title"))).toBeNull();
  });

  it("keeps text to characters that are safe in a shell", () => {
    const title = param("title");
    expect(checkTyped(title, "Gut samples, run 2")).toEqual({ value: "Gut samples, run 2" });
    expect(checkTyped(title, "Müller µ")).toEqual({ value: "Müller µ" });
    expect(checkTyped(title, "")).toEqual({ value: "" });
    for (const unsafe of ["x'; rm -rf ~", "$HOME", "`id`", "a\\b", 'a"b', "a\nb"]) {
      expect(checkTyped(title, unsafe), unsafe).toHaveProperty("error");
    }
    expect(checkTyped(title, "x".repeat(21))).toEqual({ error: "At most 20 characters." });
  });

  it("checks choices", () => {
    expect(checkTyped(param("mode"), "exact")).toEqual({ value: "exact" });
    expect(checkTyped(param("mode"), "slow")).toHaveProperty("error");
  });

  it("says values in words", () => {
    expect(valueInWords(true)).toBe("Yes");
    expect(valueInWords("")).toBe("(empty)");
    expect(valueInWords(0.05)).toBe("0.05");
    const mode = { ...multiqc2.params[4], labels: { fast: "Fast (approximate)" } } as SpecParam;
    expect(valueInWords("fast", mode)).toBe("Fast (approximate)");
    expect(valueInWords("exact", mode)).toBe("exact");
  });
});
