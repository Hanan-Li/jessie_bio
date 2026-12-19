"use client";

import type { NodeSpec } from "@/lib/api/types";
import { isFed, specKey } from "@/lib/builder/connect";
import { typeInWords } from "@/lib/builder/words";

import { useBuilder, useSpecs } from "./builder-context";
import { useProblems } from "./problems-context";
import { compareVersions, latestVersions } from "./palette";
import { StepSettings } from "./step-settings";

/**
 * The right-hand panel (docs/UX.md §4.4): the selected step, or with
 * nothing selected, the pipeline's run inputs (what a launch will ask for).
 */
export function Inspector() {
  const canvas = useBuilder((s) => s.canvas);
  const selected = useBuilder((s) => s.selected);
  const specs = useSpecs();
  const node = canvas.nodes.find((n) => n.id === selected);

  return (
    <aside className="w-72 shrink-0 overflow-y-auto border-l p-4 text-sm" aria-label="Inspector">
      {node ? (
        <StepDetails
          id={node.id}
          version={node.version}
          spec={specs.get(specKey(node.spec, node.version))}
          newer={newerVersion(specs, node.spec, node.version)}
          name={node.spec}
          values={node.params}
        />
      ) : (
        <Overview />
      )}
    </aside>
  );
}

/** The newest version of `spec` in the library, when it is newer than `version`. */
function newerVersion(specs: Map<string, NodeSpec>, spec: string, version: string) {
  const newest = latestVersions([...specs.values()]).find((s) => s.id === spec);
  return newest && compareVersions(newest.version, version) > 0 ? newest.version : undefined;
}

function StepDetails({
  id,
  name,
  version,
  spec,
  newer,
  values,
}: {
  id: string;
  name: string;
  version: string;
  spec: NodeSpec | undefined;
  newer: string | undefined;
  values: Record<string, unknown> | undefined;
}) {
  const problems = useProblems().byNode.get(id) ?? [];
  return (
    <div className="flex flex-col gap-4">
      <div>
        <h2 className="font-medium">{name}</h2>
        <p className="text-xs text-muted-foreground">
          {id} · version {version}
        </p>
      </div>
      {problems.length > 0 && (
        <ul className="flex flex-col gap-1 text-destructive">
          {problems.map((problem, i) => (
            <li key={i}>{problem.message}</li>
          ))}
        </ul>
      )}
      {spec ? (
        <>
          <PortList title="Inputs" ports={spec.inputs} />
          <PortList title="Outputs" ports={spec.outputs} />
          {spec.class === "analysis" && (
            <p className="text-muted-foreground">
              An analysis step: it can be saved, but not run yet.
            </p>
          )}
          {spec.class === "reference" && (
            <p className="text-muted-foreground">
              A reference: when a run starts, the computer running it downloads the chosen
              genome&apos;s files once, checks them, and keeps them for later runs.
            </p>
          )}
        </>
      ) : (
        <p className="text-destructive">This version isn&apos;t in the library.</p>
      )}
      <div>
        <h3 className="mb-2 text-xs font-medium text-muted-foreground uppercase">Settings</h3>
        {spec && spec.params.length > 0 ? (
          <StepSettings node={id} params={spec.params} values={values} />
        ) : (
          <p className="text-muted-foreground">
            This version has no settings.
            {newer &&
              ` Version ${newer} has some: remove this step and add it again from the left.`}
          </p>
        )}
        {!spec && values && Object.keys(values).length > 0 && (
          <StepSettings node={id} params={[]} values={values} />
        )}
      </div>
    </div>
  );
}

function PortList({ title, ports }: { title: string; ports: NodeSpec["inputs"] }) {
  if (ports.length === 0) return null;
  return (
    <div>
      <h3 className="mb-1 text-xs font-medium text-muted-foreground uppercase">{title}</h3>
      <ul className="flex flex-col gap-1">
        {ports.map((port) => (
          <li key={port.name}>
            <span className="font-medium">{port.name}</span>
            <span className="text-muted-foreground">
              {" "}
              · {typeInWords(port.type, port.cardinality)}
              {port.many && ", takes several connections"}
            </span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function Overview() {
  const canvas = useBuilder((s) => s.canvas);
  const specs = useSpecs();
  const inputs = canvas.nodes.flatMap((node) =>
    (specs.get(specKey(node.spec, node.version))?.inputs ?? [])
      .filter((port) => !isFed(canvas, { node: node.id, port: port.name }))
      .map((port) => ({ node: node.id, port })),
  );

  if (canvas.nodes.length === 0) {
    return (
      <p className="text-muted-foreground">
        Drag a step from the left onto the canvas, or press its +. Then connect outputs to inputs.
      </p>
    );
  }
  return (
    <div className="flex flex-col gap-3">
      <p className="text-muted-foreground">
        {canvas.nodes.length === 1 ? "1 step" : `${canvas.nodes.length} steps`}. Select a step to
        see its details.
      </p>
      <div>
        <h3 className="mb-1 text-xs font-medium text-muted-foreground uppercase">Run inputs</h3>
        {inputs.length === 0 ? (
          <p className="text-muted-foreground">None: every input is connected.</p>
        ) : (
          <ul className="flex flex-col gap-1">
            {inputs.map(({ node, port }) => (
              <li key={`${node}.${port.name}`}>
                <span className="font-medium">
                  {node} · {port.name}
                </span>
                <span className="text-muted-foreground">
                  {" "}
                  · {typeInWords(port.type, port.cardinality)}
                </span>
              </li>
            ))}
          </ul>
        )}
        <p className="mt-2 text-xs text-muted-foreground">
          Each one gets a dataset when the pipeline is run.
        </p>
      </div>
    </div>
  );
}
