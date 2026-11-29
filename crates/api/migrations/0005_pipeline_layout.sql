-- Where the builder drew each node (docs/UX.md §7, D1): `{ "fastqc_1":
-- { "x": 230, "y": 50 } }`. Kept beside the canvas, not inside it, so the
-- compiler never sees it and moving a box can never change a run. As
-- immutable as the canvas. NULL for versions saved without one (the UI
-- places those nodes itself).
ALTER TABLE pipeline_versions ADD COLUMN layout JSONB;
