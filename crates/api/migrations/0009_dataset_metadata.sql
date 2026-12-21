-- Sample metadata and datasets made from FileRecords
-- (docs/design/samplesheets.md §4, §6).

-- The dataset's metadata columns, in the order the grid shows them
-- (`condition`, `replicate`, …).
ALTER TABLE datasets ADD COLUMN columns TEXT[] NOT NULL DEFAULT '{}';

-- One row per sample, in grid order, with its value for each column.
-- Samples were implied by `dataset_files.sample` until now.
CREATE TABLE dataset_samples (
    dataset_id UUID NOT NULL REFERENCES datasets (id),
    sample     TEXT NOT NULL CHECK (sample <> ''),
    position   INT NOT NULL CHECK (position >= 0),
    -- { "condition": "treated", "replicate": "1" }: text values, keyed
    -- by `datasets.columns`.
    metadata   JSONB NOT NULL DEFAULT '{}',
    PRIMARY KEY (dataset_id, sample),
    UNIQUE (dataset_id, position)
);

-- Existing datasets get their samples in name order, with no metadata.
INSERT INTO dataset_samples (dataset_id, sample, position)
SELECT dataset_id, sample,
       (row_number() OVER (PARTITION BY dataset_id ORDER BY sample) - 1)::INT
FROM (SELECT DISTINCT dataset_id, sample FROM dataset_files) AS samples;

-- Every file belongs to a sample that exists.
ALTER TABLE dataset_files
    ADD FOREIGN KEY (dataset_id, sample) REFERENCES dataset_samples (dataset_id, sample);

-- The FileRecord a file came from, for datasets made in the samplesheet
-- builder; NULL for those registered with a raw path
-- (`scripts/register-dataset.sh`). The uri, digest and size are copied
-- from it, so launch reads every dataset the same way.
ALTER TABLE dataset_files ADD COLUMN file_id UUID REFERENCES files (id);
