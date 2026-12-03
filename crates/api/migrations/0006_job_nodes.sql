-- Which canvas nodes (steps) each job runs, for the run page (docs/UX.md
-- §11, step 7). The compiler decides this at launch (segmentation), so it
-- is recorded then: recomputing it later from the canvas would quietly
-- change if the compiler's segmentation rules change.
ALTER TABLE jobs ADD COLUMN nodes TEXT[] NOT NULL DEFAULT '{}';

-- Jobs launched before this column existed: every node of a job has
-- output ports, and the interface lists every output with its node.
UPDATE jobs SET nodes = ARRAY(
    SELECT DISTINCT output ->> 'node'
    FROM jsonb_array_elements(interface -> 'outputs') AS output
    ORDER BY 1
);

-- The runs list: newest first, optionally one state.
CREATE INDEX runs_created ON runs (created_at DESC);
