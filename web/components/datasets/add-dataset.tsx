"use client";

import { Plus } from "lucide-react";
import { useId, useState } from "react";

import { CommandBlock } from "@/components/command-block";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useComputeEnvs } from "@/lib/api/queries";
import { agentPill } from "@/lib/runs/states";
import { registerDatasetCommand } from "@/lib/setup-commands";

/**
 * "Add dataset" (docs/UX.md §4.6): datasets are registered from the machine
 * that holds the files, so this explains how, with the command filled in
 * for the chosen agent. The samplesheet builder replaces it in P1.
 */
export function AddDataset() {
  return (
    <Dialog>
      <DialogTrigger asChild>
        <Button size="sm">
          <Plus className="size-4" aria-hidden /> Add dataset
        </Button>
      </DialogTrigger>
      <DialogContent className="sm:max-w-2xl">
        <AddDatasetBody />
      </DialogContent>
    </Dialog>
  );
}

function AddDatasetBody() {
  const envs = useComputeEnvs();
  const agents = envs.data?.compute_envs.flatMap((env) => env.agents) ?? [];
  const [agentId, setAgentId] = useState<string | undefined>(undefined);
  const [name, setName] = useState("");
  const nameId = useId();
  const agentFieldId = useId();
  // Until one is picked, the first agent online, else the first.
  const chosen = agentId ?? (agents.find((agent) => agent.status === "online") ?? agents[0])?.id;

  return (
    <>
      <DialogHeader>
        <DialogTitle>Add a dataset</DialogTitle>
        <DialogDescription>
          The files stay where they are. On the machine that holds them, the one running the agent,
          a script reads each file&apos;s size and digest and registers them here.
        </DialogDescription>
      </DialogHeader>
      {envs.isPending ? (
        <p className="text-sm text-muted-foreground">Loading agents…</p>
      ) : agents.length === 0 ? (
        <p className="text-sm">
          A dataset belongs to an agent, and there are none yet. Add one on the Compute page first.
        </p>
      ) : (
        <div className="space-y-4 text-sm">
          <div className="grid gap-4 sm:grid-cols-2">
            <div className="space-y-1.5">
              <Label htmlFor={nameId}>Name</Label>
              <Input
                id={nameId}
                value={name}
                placeholder="My dataset"
                onChange={(event) => setName(event.target.value)}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor={agentFieldId}>Agent with the files</Label>
              <Select value={chosen} onValueChange={setAgentId}>
                <SelectTrigger id={agentFieldId} className="w-full">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {envs.data?.compute_envs
                    .filter((env) => env.agents.length > 0)
                    .map((env) => (
                      <SelectGroup key={env.id}>
                        <SelectLabel>{env.id}</SelectLabel>
                        {env.agents.map((agent) => (
                          <SelectItem key={agent.id} value={agent.id}>
                            {agent.name}
                            <span className="text-muted-foreground">{agentPill(agent).label}</span>
                          </SelectItem>
                        ))}
                      </SelectGroup>
                    ))}
                </SelectContent>
              </Select>
            </div>
          </div>
          <div className="space-y-1.5">
            <p>
              Then run this from the repository on that machine, with one{" "}
              <code className="font-mono text-xs">sample=file,file</code> per sample (read 1 before
              read 2):
            </p>
            {chosen && <CommandBlock command={registerDatasetCommand(name, chosen)} />}
            <p className="text-muted-foreground">
              <code className="font-mono text-xs">JESSIE_DEV_TOKEN</code> is the token the API was
              started with. Set <code className="font-mono text-xs">JESSIE_API</code> if the API
              isn&apos;t on that machine. The dataset appears here once it&apos;s registered.
            </p>
          </div>
        </div>
      )}
    </>
  );
}
