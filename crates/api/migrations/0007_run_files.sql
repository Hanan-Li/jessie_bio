-- Reports and logs uploaded by agents (docs/design/reports.md). The bytes
-- live in the file store (src/files.rs), by digest; these tables say who
-- uploaded what, and which run, step and sample each file belongs to.

-- Every file an agent uploaded for one attempt of a job. A result may only
-- link files uploaded for the same job and attempt (reports.md §2, step 4),
-- so an agent can't attach another project's file by naming its digest.
CREATE TABLE job_uploads (
    job_id     UUID NOT NULL REFERENCES jobs (id),
    attempt    INT NOT NULL CHECK (attempt > 0),
    digest     TEXT NOT NULL,
    size       BIGINT NOT NULL CHECK (size >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (job_id, attempt, digest)
);

-- One row per report or log of a run, linked when the job's result is
-- accepted. What the run page shows.
CREATE TABLE run_files (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    run_id     UUID NOT NULL REFERENCES runs (id),
    job_id     UUID NOT NULL REFERENCES jobs (id),
    attempt    INT NOT NULL CHECK (attempt > 0),
    kind       TEXT NOT NULL CHECK (kind IN ('report', 'log')),
    -- The canvas node, and for reports the output port and (per-sample
    -- outputs) the sample. A log belongs to the whole job, which may run
    -- several nodes, so it has none.
    node       TEXT,
    output     TEXT,
    sample     TEXT,
    -- The file name, e.g. `gut_1_fastqc.html` or `nextflow.log`.
    name       TEXT NOT NULL,
    media_type TEXT NOT NULL,
    digest     TEXT NOT NULL,
    size       BIGINT NOT NULL CHECK (size >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((kind = 'report') = (node IS NOT NULL AND output IS NOT NULL))
);

CREATE INDEX run_files_run ON run_files (run_id);
