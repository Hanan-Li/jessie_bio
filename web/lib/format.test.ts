import { describe, expect, it } from "vitest";

import { timeAgo } from "./format";

describe("timeAgo", () => {
  const now = new Date("2026-11-28T12:00:00Z");
  const ago = (seconds: number) => new Date(now.getTime() - seconds * 1000).toISOString();

  it("rounds to the largest unit that fits", () => {
    expect(timeAgo(ago(10), now)).toBe("just now");
    expect(timeAgo(ago(50), now)).toBe("1 minute ago");
    expect(timeAgo(ago(5 * 60), now)).toBe("5 minutes ago");
    expect(timeAgo(ago(3 * 3600), now)).toBe("3 hours ago");
    expect(timeAgo(ago(24 * 3600), now)).toBe("yesterday");
    expect(timeAgo(ago(40 * 24 * 3600), now)).toBe("last month");
  });

  it("is empty for a time it can't read", () => {
    expect(timeAgo("not a time", now)).toBe("");
  });
});
