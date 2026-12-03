/**
 * The setup commands the UI shows but can't run itself (docs/UX.md §4.6,
 * §4.7): registering files happens on the machine that holds them, and
 * creating an agent hands out a token, so both stay on the command line.
 */

/** Quotes a value for a POSIX shell, unless it is plainly safe as is. */
export function shellQuote(value: string): string {
  if (/^[A-Za-z0-9_./:=,@+-]+$/.test(value)) return value;
  return `'${value.replaceAll("'", `'\\''`)}'`;
}

/** `scripts/register-dataset.sh` for one agent, with sample arguments to fill in. */
export function registerDatasetCommand(name: string, agentId: string): string {
  return [
    `JESSIE_DEV_TOKEN=<token> scripts/register-dataset.sh \\`,
    `  --name ${shellQuote(name.trim() || "My dataset")} --agent ${agentId} \\`,
    `  sample1=path/to/sample1_R1.fq.gz,path/to/sample1_R2.fq.gz \\`,
    `  sample2=path/to/sample2_R1.fq.gz,path/to/sample2_R2.fq.gz`,
  ].join("\n");
}

/** `api create-agent`, which prints the new agent's token once. */
export function createAgentCommand(env: string, name: string): string {
  return `cargo run -p api -- create-agent ${shellQuote(env)} --name ${shellQuote(name.trim() || "my-agent")}`;
}
