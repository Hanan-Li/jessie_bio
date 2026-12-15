# Jessie's Bioinformatics Platform — AI Assistant

**Status:** Design only, planned inside P1 after milestone M5 (decided 2026-12-09, DESIGN.md §10) · **Date:** 2026-11-29 · **Author:** David (with design assistance from Claude)

A chatbox on the pipeline builder (UX.md §4.4) where a scientist describes an analysis in plain words ("QC my paired reads and give me one report") and an AI assistant builds or changes the pipeline on the canvas while they watch. This is the first step towards the long-term goal of an integrated canvas where users can always see what the assistant is doing. The decisions below were made one at a time on 2026-11-29; each one lists what was considered.

**Naming.** In this codebase "agent" already means the runner agent (`crates/agent`, `/api/agent/*`). This feature is the **AI assistant**: `ai_assistant` in code, "AI assistant" in docs and the UI.

---

## 1. How the assistant changes the canvas

**Decided: an assistant with edit tools.** The assistant works in a loop and calls small tools that each make one edit. It sees validation errors and fixes them, and it can change a pipeline that already exists ("add trimming before FastQC").

The edits are a small, typed set of **canvas operations**, the same ones the builder's Zustand store uses for a person's edits (UX.md §10):

| Operation | Effect |
|---|---|
| `add_step { spec, version }` | Adds a node; the server picks its id (`fastp_1`), as the UI does |
| `remove_step { node }` | Removes the node and every edge touching it |
| `connect { from: { node, port }, to: { node, port } }` | Adds an edge |
| `disconnect { from, to }` | Removes an edge |
| `set_param { node, name, value }` | Sets a step's setting; `value: null` clears it back to the default (docs/design/compiler.md §4) |

Because a person's drag and the assistant's tool call are the same operation: the canvas can show each edit as it happens, one assistant turn becomes one undo entry, and the assistant can never build anything a person couldn't, since the server's validation still checks every result.

Considered: generating a whole canvas in one model call (simple and easy to test, but nothing to watch, and changing an existing pipeline means regenerating all of it); and planning first in words, then building (useful, and can be added later as an optional first turn on top of the operations).

## 2. Where the assistant runs

**Decided: in the Rust API server.** A new UI endpoint (user credential, never the agent token, docs/design/api.md) runs the loop:

```
POST /api/ai-assistant/turns { message, conversation, canvas, layout }
→ text/event-stream
```

- The tools are in-process calls to code that already exists: the node library, `can_connect`, and compiler validation. Nothing is re-implemented.
- The Claude API is called over HTTPS with `reqwest`, which the workspace already uses: there is no official Anthropic Rust SDK. Streaming the reply is server-sent events in both directions (from Claude, and to the browser).
- The API key, cost limits and logs stay on the server.

**How edits reach the browser.** Drafts live only in the browser (UX.md D2), so the server can't edit the draft directly. Each turn is self-contained:

1. The browser sends the message, the recent conversation, and the current draft canvas and layout.
2. The server keeps a working copy of that canvas for the turn. For each tool call it applies the operation to the copy, validates it, returns the result to the model, and streams an event to the browser.
3. The browser applies the same operation to its store.
4. The final event carries the server's final canvas, and the browser checks that its copy matches.

Events: `text` (narration), `operation` (the operation and the validation result after it), `done` (final canvas, a summary of the turn's changes, token usage), `error`. `EventSource` can't send a POST body, so the browser reads the stream with `fetch`. Check that the Next.js `/api` proxy (UX.md §6) passes the stream through without buffering.

The server holds nothing between turns. The operations are implemented twice, in Rust (`ai_assistant`) and TypeScript (the store); one shared file of "canvas + operation → expected canvas" cases, run by both test suites, keeps them in step.

Considered:
- **In the browser:** fits browser drafts, but the API key can't live there (a server proxy is needed anyway), the loop stops when the tab closes, and the interesting code would be TypeScript instead of Rust.
- **A separate Python or TypeScript service:** best SDK support, but a second backend language and a network hop for every validation, the seam DESIGN.md §9 avoids.
- **Anthropic's Managed Agents** (hosted loop): less code, but in beta, billed for session time on top of tokens, and built around a sandbox container this feature wouldn't use.

## 3. Watching it work

**Decided: the canvas is locked during a turn, with a Stop button.**

- **Narration:** a short line before each action ("Adding FastQC to check each sample's reads"), so a scientist learns why each step is there.
- **Placement:** the assistant never chooses positions. Layout is kept outside the canvas (UX.md D1), so the browser places each new step with the same elkjs auto-layout it uses for steps without a position, and pans to it. The model's tools stay about science and wiring.
- **Marking:** steps and edges added or changed in the turn get an "AI" outline until they are kept (§4).
- **Pace:** the browser plays operations at a readable pace (about a third of a second each), never holding one back longer than that, so bursts don't become a jump cut.
- **Locking:** while a turn runs, the canvas is read-only. **Stop** ends the turn (the browser aborts the request, and the server drops the loop when the stream closes); edits already applied stay and can be undone. A dropped connection is treated exactly like Stop.

Considered: editing freely during a turn. It feels more collaborative, but each operation would have to be checked against a canvas that may have changed under it, which needs rebasing or conflict rules. It can come later; the operations design doesn't rule it out.

## 4. Review and undo

**Decided: edits go into the draft, followed by a review bar.** The draft is already a safety layer: nothing runs until the user presses Save (an immutable version) and then Launch.

- When a turn ends, a bar summarises it ("Added fastp and 2 connections · Ready to run") with **Keep** and **Undo all**. Editing by hand, sending another message or pressing Save counts as Keep. The chat lists the turn's changes, each clickable to find it on the canvas.
- **Undo by snapshot:** at the start of each turn the store takes a snapshot of the canvas and layout, and Undo all restores it. Pipelines are a few kilobytes, so snapshots are cheap, and no operation needs an inverse (undoing `remove_step` would otherwise have to restore its edges too). The builder's ordinary undo uses snapshots as well, so there is one history: a person's edit is one entry, and a whole assistant turn is one entry.
- **The conversation** lives next to the draft in `localStorage` (D2), and each turn sends the recent part of it. When server-side drafts arrive with user accounts (P1), the conversation can move with them.

Considered: applying with plain undo (light, but it's easy to miss what changed); a proposal layer that is ghosted until accepted (safest, but a second canvas state to build and render, and a proposal can't be validated or tweaked before it is accepted).

## 5. Model, cost and testing

**What the model gets:** a system prompt explaining the type system (per-sample and per-dataset ports, gathers), then the whole node library (about twelve specs in P1, small enough that no search tool is needed), then the conversation, the current canvas and the user's message. The edit tools use strict schemas so every call is well-formed. Each edit's tool result includes the validation result for the canvas after it, so there is no separate "validate" tool.

**Model: Claude Sonnet 5.5 to start** (`claude-sonnet-5-5`, $2 / $10 per million input / output tokens as of 2026-11), with effort `medium`, which suits multi-step tool use. Decided by David. The model is a configuration value, so others (Claude Opus 5.5, Claude Haiku 5.5) can be compared on the eval set.

- **Caching:** the system prompt and node library are identical on every call, so they are cached; a turn of 5 to 8 calls mostly re-reads cached tokens. Estimated at a few cents per turn, not yet measured; the eval set measures it.
- **Refusals:** Anthropic's safety classifiers include a biology category. Ordinary pipeline building shouldn't trigger it, but the loop must handle a `refusal` stop reason (show "The assistant couldn't help with this request" and end the turn) and enables the API's server-side fallback.

**Testing, in two layers:**

1. **Deterministic tests in CI, free.** The loop talks to the model through a Rust trait, so tests use a fake model that replays recorded responses. This covers the loop, operations, events, Stop and the limits (§6) with no network and no cost.
2. **An eval set, run by hand or nightly** (it costs money). About 20 to 30 requests a scientist might type, each graded by code rather than by another model: is the final canvas valid, does it contain the expected steps, are the expected ports connected. The compiler answers most of that. The eval set decides model and prompt changes, and measures cost per turn.

## 6. Safety and limits

The design keeps the risk small: the worst the assistant can do is produce a bad draft, which the user reviews before anything is saved or run.

1. **Scope.** The assistant can only apply canvas operations to the draft it was sent. It can't save, launch, register datasets, or read data, outputs or other pipelines. Save and Launch stay human actions.
2. **Data stays out of the prompt.** The control plane holds metadata, not bytes (DESIGN.md §4), and the prompt holds less: the canvas, the node specs and what the user types. No file contents, paths or sample names in v1. The chatbox says that messages are sent to Anthropic. A workspace setting turns the assistant off, for institutions with strict sovereignty rules (DESIGN.md §4.2); calling Claude through AWS or Google Cloud regions is a later option for them.
3. **Prompt injection.** Spec text is written by us in the repo today, so it is trusted. Once institutions publish their own nodes (P3), spec text is untrusted input to the model. The blast radius stays the same (validated, reviewed canvas operations), but third-party spec text should be marked as data in the prompt.
4. **Limits per turn:** about 15 model calls, 50 operations, 2 minutes of wall-clock time, and a token cap; reaching one ends the turn with a message saying which. A daily budget per user comes with user accounts (P1). The API key is a server environment variable and is never logged.
5. **Logging:** every turn records tokens, cost, operation count, limits hit and outcome (kept, undone, stopped, failed). Full transcripts are kept only in development or with the user's opt-in, since they are the user's words.
6. **Valid isn't right.** The type system catches wiring mistakes, not scientific ones. The system prompt tells the assistant to ask rather than guess ("Are your reads paired-end?"), to explain each choice in its narration, and never to claim a setting it can't make yet (no parameters until specs declare them).

## 7. Depends on

- The builder modelling every edit as a typed operation, with snapshot undo (UX.md §8 steps 3 and 4). Cheap to do now, and needed for this.
- P1's larger node library and templates: with two steps the assistant has little to choose from. "Start from Standard RNA-seq and add DESeq2" is the natural first move once templates exist, so `start_from_template` is a likely early tool.
- Parameters in specs (docs/design/compiler.md §3) for `set_param`, which is where the assistant becomes most useful ("use a stricter quality cutoff").
- User accounts (P1) for per-user budgets and server-side conversations.
