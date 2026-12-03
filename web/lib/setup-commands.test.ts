import { describe, expect, it } from "vitest";

import { createAgentCommand, registerDatasetCommand, shellQuote } from "./setup-commands";

describe("shellQuote", () => {
  it("leaves plain words alone and quotes the rest", () => {
    expect(shellQuote("lab-server")).toBe("lab-server");
    expect(shellQuote("Chicken gut")).toBe("'Chicken gut'");
    expect(shellQuote("Jo's reads")).toBe(`'Jo'\\''s reads'`);
    expect(shellQuote("$(rm -rf ~)")).toBe("'$(rm -rf ~)'");
  });
});

describe("registerDatasetCommand", () => {
  it("fills in the name and agent", () => {
    const command = registerDatasetCommand("Gut reads", "e1209e50");
    expect(command).toContain("--name 'Gut reads' --agent e1209e50");
    expect(command.startsWith("JESSIE_DEV_TOKEN=<token> scripts/register-dataset.sh")).toBe(true);
  });
  it("suggests a name when none is typed", () => {
    expect(registerDatasetCommand("  ", "a")).toContain("--name 'My dataset'");
  });
});

describe("createAgentCommand", () => {
  it("names the environment and the agent", () => {
    expect(createAgentCommand("laptop", "spare box")).toBe(
      "cargo run -p api -- create-agent laptop --name 'spare box'",
    );
  });
});
