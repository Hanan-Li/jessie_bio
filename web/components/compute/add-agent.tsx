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
import { createAgentCommand } from "@/lib/setup-commands";

/**
 * "Add agent" (docs/UX.md §4.7): creating an agent hands out its token, so
 * it's a setup command run next to the API, never a button here.
 */
export function AddAgent({ env }: { env: string }) {
  const [name, setName] = useState("");
  const nameId = useId();
  return (
    <Dialog>
      <DialogTrigger asChild>
        <Button size="sm" variant="outline">
          <Plus className="size-4" aria-hidden /> Add agent
        </Button>
      </DialogTrigger>
      <DialogContent className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>Add an agent to {env}</DialogTitle>
          <DialogDescription>
            An agent runs the steps on a machine of this environment. Creating one prints its token
            once, so it&apos;s done from the command line where the API runs.
          </DialogDescription>
        </DialogHeader>
        <div className="space-y-4 text-sm">
          <div className="space-y-1.5">
            <Label htmlFor={nameId}>Agent name</Label>
            <Input
              id={nameId}
              value={name}
              placeholder="my-agent"
              onChange={(event) => setName(event.target.value)}
            />
          </div>
          <div className="space-y-1.5">
            <p>1. Where the API runs, create it and keep the token it prints:</p>
            <CommandBlock command={createAgentCommand(env, name)} />
          </div>
          <div className="space-y-1.5">
            <p>2. On the machine that will run the steps, start it with that token:</p>
            <CommandBlock
              command={
                "JESSIE_AGENT_TOKEN=<token> cargo run -p agent -- serve \\\n  --server <API address> --work-dir out/agent"
              }
            />
            <p className="text-muted-foreground">
              It shows as Online here once it first checks in.
            </p>
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}
