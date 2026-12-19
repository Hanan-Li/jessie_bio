"use client";

import { useId, useState } from "react";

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
import type { SpecParam } from "@/lib/api/types";
import type { ParamValue } from "@/lib/builder/operations";
import { checkTyped, currentValue, hint, isSet, valueInWords } from "@/lib/builder/params";

import { useBuilder } from "./builder-context";
import { useProblems } from "./problems-context";

/**
 * The inspector's Settings section (docs/design/compiler.md §4): one field
 * per setting the step's spec declares. Each change is a `set_param`
 * operation, so it is one undo entry, like a drag.
 *
 * Typed fields (numbers, text) change the canvas when the person leaves
 * the field or presses Enter, not on every keystroke: half-typed values
 * like "1" on the way to "10" would otherwise fill the undo history and
 * flash errors.
 */
export function StepSettings({
  node,
  params,
  values,
}: {
  node: string;
  params: SpecParam[];
  values: Record<string, unknown> | undefined;
}) {
  const apply = useBuilder((s) => s.apply);
  const problems = useProblems().byNode.get(node) ?? [];
  const set = (name: string, value: ParamValue | null) =>
    apply([{ op: "set_param", node, name, value }]);

  // Values the canvas holds for settings this version doesn't have (a
  // hand-edited draft, say). The server refuses them, so offer removal.
  const unknown = Object.keys(values ?? {}).filter(
    (name) => !params.some((param) => param.name === name),
  );

  return (
    <div className="flex flex-col gap-4">
      {params.map((param) => (
        <Field
          // Remount when the value changes from outside (undo, redo), so a
          // typed field starts again from the canvas's value.
          key={`${param.name}:${String(currentValue(param, values))}`}
          param={param}
          value={currentValue(param, values)}
          changed={isSet(param, values)}
          serverError={
            problems.find((p) => p.code === "invalid_param" && p.param === param.name)?.message
          }
          onChange={(value) => set(param.name, value)}
        />
      ))}
      {unknown.map((name) => (
        <div key={name} className="flex items-center justify-between gap-2 text-destructive">
          <span>
            <span className="font-medium">{name}</span> isn&apos;t a setting of this step.
          </span>
          <Button size="xs" variant="outline" onClick={() => set(name, null)}>
            Remove
          </Button>
        </div>
      ))}
    </div>
  );
}

function Field({
  param,
  value,
  changed,
  serverError,
  onChange,
}: {
  param: SpecParam;
  value: ParamValue;
  changed: boolean;
  serverError: string | undefined;
  onChange: (value: ParamValue | null) => void;
}) {
  // `useId` gives a unique id per field, linking the label and help text
  // to the control for screen readers.
  const id = useId();
  const [error, setError] = useState<string | null>(null);
  const shownError = error ?? serverError;
  const rules = hint(param);

  let control;
  switch (param.type) {
    case "boolean":
      control = (
        <Checkbox
          id={id}
          checked={value === true}
          onCheckedChange={(checked) => onChange(checked === true)}
          aria-describedby={`${id}-help`}
        />
      );
      break;
    case "choice":
      control = (
        <Select value={String(value)} onValueChange={(choice) => onChange(choice)}>
          <SelectTrigger id={id} size="sm" className="w-full" aria-describedby={`${id}-help`}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {param.choices.map((choice) => (
              <SelectItem key={choice} value={choice}>
                {param.labels[choice] ?? choice}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      );
      break;
    default:
      control = (
        <TypedInput
          id={id}
          param={param}
          value={value}
          invalid={Boolean(shownError)}
          onError={setError}
          onChange={onChange}
        />
      );
  }

  const boolean = param.type === "boolean";
  return (
    <div className="flex flex-col gap-1">
      <div className={boolean ? "flex items-center gap-2" : "flex flex-col gap-1"}>
        {boolean && control}
        <label htmlFor={id} className="font-medium">
          {param.label}
        </label>
        {!boolean && control}
      </div>
      <p id={`${id}-help`} className="text-xs text-muted-foreground">
        {param.help}
      </p>
      <div className="flex items-center justify-between gap-2 text-xs text-muted-foreground">
        <span>
          {[rules, `Default: ${valueInWords(param.default, param)}`].filter(Boolean).join(" · ")}
          {param.arg && <span className="font-mono"> · {param.arg}</span>}
        </span>
        {changed && (
          <button
            type="button"
            className="underline underline-offset-2 hover:text-foreground"
            onClick={() => onChange(null)}
          >
            Reset
          </button>
        )}
      </div>
      {shownError && (
        <p className="text-xs text-destructive" role="alert">
          {shownError}
        </p>
      )}
    </div>
  );
}

/** A number or text field, committed on blur or Enter once it checks out. */
function TypedInput({
  id,
  param,
  value,
  invalid,
  onError,
  onChange,
}: {
  id: string;
  param: SpecParam;
  value: ParamValue;
  invalid: boolean;
  onError: (error: string | null) => void;
  onChange: (value: ParamValue) => void;
}) {
  const [text, setText] = useState(String(value));
  const commit = () => {
    const checked = checkTyped(param, text);
    if ("error" in checked) {
      onError(checked.error);
      return;
    }
    onError(null);
    if (checked.value !== value) onChange(checked.value);
  };
  const numeric = param.type === "integer" || param.type === "number";
  return (
    <Input
      id={id}
      value={text}
      inputMode={numeric ? "decimal" : undefined}
      aria-invalid={invalid || undefined}
      aria-describedby={`${id}-help`}
      onChange={(event) => {
        setText(event.target.value);
        onError(null);
      }}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.key === "Enter") commit();
      }}
    />
  );
}
