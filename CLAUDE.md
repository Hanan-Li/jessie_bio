# Jessie's Bioinformatics Platform

A no-code, scientist-focused bioinformatics platform: a visual pipeline builder whose canvas compiles to Nextflow DSL2, a data platform with provenance, and hybrid cloud/on-prem execution through runner agents.

- `docs/DESIGN.md`: the design overview (vision, product, architecture, deployment tiers, trust model, stack, roadmap, risks, open questions). Read it before making architectural changes. Known gaps are listed in §12.
- `docs/design/`: one design doc per component: `compiler.md` (type system, compiler, node specs), `agent.md`, `protocol.md` (agent protocol, versioning), `control-plane.md` (queue, data model, auth), `api.md`, `reports.md` (report upload, storage, sandboxed viewing), `quantification.md` (references, fastp, Salmon, directory outputs) and `samplesheets.md` (data roots, inventory flow, pairing, sample metadata). New features get their own doc here as they are designed.
- Each fact lives in one doc; the others link to it. Update the doc that owns a decision when it changes.
- `docs/UX.md`: the initial web UI design (screens, state vocabulary, the API it needs) and the frontend architecture (§10). Built in the order of its §8.
- `docs/AI_ASSISTANT.md`: the AI assistant that builds pipelines from a chatbox (after P1, design only).
- `docs/CONTEXT.md`: why decisions were made, the progress log, and the development environment.
- `README.md`: how to build, check and run things.

## Goals and working style

- **This is primarily a project for learning Rust and system design.** David started with no Rust experience. A product that becomes real is a bonus. The idea came from a friend, who is the domain expert.
- When writing Rust, explain the language concepts involved (ownership, borrowing, enums and `match`, `Result` and `?`, traits, async) as they come up. Treat compiler errors as teaching moments, not something to fix silently.
- Prefer beginner-friendly idioms early on: owned types (`String` over `&str` in structs), clone freely, `anyhow` for errors, no custom lifetimes or heavy generics until they're needed.
- Build the systems-interesting parts properly (compiler, queue, agent protocol, cache, failure handling). Use existing services for undifferentiated parts (auth, UI components).

## Stack

- Backend: Rust 1.98 (pinned in `rust-toolchain.toml`), one Cargo workspace:
  - `crates/compiler`: canvas → validated graph → jobs → Nextflow projects, plus the `compiler` CLI (serde, petgraph, minijinja, clap).
  - `crates/agent`: runs a compiled job and records the result, the `agent` CLI (tokio, nix, sha2, clap, reqwest with rustls). Depends on `protocol`, never on `compiler`.
  - `crates/protocol`: formats that cross process boundaries: `job.json`, manifests, digests and the shared hasher, `result.json`, port types, the agent messages, blobs and trees, format versions (serde, csv, sha2). Versioning rules in `docs/design/protocol.md` §6: no `deny_unknown_fields` here, `format_version` on top-level documents.
  - `crates/api` (P0c, built per `docs/DESIGN.md` §4.3): the `api` server, axum + sqlx + Postgres, migrations in `crates/api/migrations/`; depends on `compiler` and `protocol`.
- Node library: `nodes/<id>/<version>/` (spec.json, vendored nf-core module, UPSTREAM.md).
- Frontend: `web/`, Next.js 16 (App Router, client-rendered) + TypeScript, Tailwind, shadcn/ui-style components, TanStack Query; React Flow and Zustand for the builder. Architecture in `docs/UX.md` §10. Add UI components with the shadcn CLI (`npx shadcn@4.22.2 add <name>` in `web/`), not by hand. Next 16 differs from older Next: read `web/AGENTS.md` and the docs in `web/node_modules/next/dist/docs/` before writing Next code.
- Workflow engine: Nextflow DSL2. Generated code targets strict syntax.
- Job queue: Postgres `FOR UPDATE SKIP LOCKED`, hand-rolled.

## Roadmap position

P0 is built inside-out:
1. **P0a — compiler core** (done): canvas JSON → `PipelineGraph` (the IR) → segments → DSL2 text, with golden-file tests; `compiler` CLI.
2. **P0b — agent in local mode** (done for batch jobs): `agent run` stages, runs and supervises Nextflow (clean stop on Ctrl-C, SIGTERM or a time limit), parses the trace, hashes outputs, writes output manifests and `result.json`.
3. **P0c — control plane** (done; designed in `docs/design/`: agent protocol in `protocol.md`, control-plane API in `api.md`, queue in `control-plane.md` §1; built in the order listed in `api.md`: PRs 1 (`protocol` messages), 2 (`api` skeleton), 3 (queue, agent endpoints, reaper), 4 (UI endpoints, launch), 5 (`agent serve`) and 6 (the end-to-end test, `scripts/e2e.sh`) done): axum + sqlx + queue; the agent leases jobs over HTTPS; GitHub Actions end-to-end test with Postgres, the API and `agent serve`, using stub runs.

## Conventions

- Run `cargo fmt`, `cargo clippy --all-targets -- -D warnings` and `cargo test` before calling work done. The api tests need Postgres: `scripts/dev-db.sh`, then `export DATABASE_URL=postgres://jessie:jessie@localhost:5433/jessie`.
- After changing `web/`: in `web/`, run `npm run format`, `npm run lint`, `npm run typecheck`, `npm test` and `npm run build` (CI's `web` job runs the same, with `format:check`). Check UI changes in a real browser against a running API.
- Run `nextflow lint nodes/` after changing any Nextflow module (Nextflow 26.10.5, Java 17; CI pins the same version).
- Run `scripts/stub-run.sh` after changing codegen or a module: it compiles the test canvas, lints the generated project and stub-runs it (no containers).
- Run `scripts/e2e.sh` (needs `DATABASE_URL` and Nextflow) after changing the API, the queue or `agent serve`: it launches a run through the API and has `agent serve` stub-run it.
- After changing a UI endpoint's request or response, regenerate the API's OpenAPI description with `UPDATE_EXPECTED=1 cargo test -p api` (`crates/api/openapi.json`; a test fails while it is stale), review the diff, then run `npm run generate` in `web/` for the TypeScript types (`web/lib/api/schema.d.ts`; CI fails while it is stale) and fix what `npm run typecheck` reports.
- Compiler output is tested with golden files: expected output is checked into `crates/compiler/testdata/expected/` and diffed in tests. After an intended change, regenerate with `UPDATE_EXPECTED=1 cargo test` and review the diff.
- Check that a new test can fail: break the code it guards, confirm the test fails, restore.
- Verify behaviour against real tools (Nextflow, Docker, `sha256sum`) when a claim depends on them, not just unit tests.
- Open each pull request against `main`. Don't stack PRs (see `docs/CONTEXT.md`).
