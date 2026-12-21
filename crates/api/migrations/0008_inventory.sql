-- Inventory requests and the files they find (docs/design/samplesheets.md
-- §3, §4): an agent browsing and hashing folders on its machine for the
-- samplesheet builder.

-- The folders each agent may read, as it reported them on its last
-- inventory poll. NULL until it polls: an older agent never does, and the
-- UI can't ask it to browse. For display only; the agent enforces its own.
ALTER TABLE agents ADD COLUMN data_roots TEXT[];

-- One request to look at one folder. A small queue of its own, with the
-- job queue's lease rules (control-plane.md §1): leased with
-- `FOR UPDATE SKIP LOCKED`, renewed by heartbeats, fenced by `attempt`,
-- taken back by the reaper.
CREATE TABLE inventories (
    id               UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    agent_id         UUID NOT NULL REFERENCES agents (id),
    kind             TEXT NOT NULL CHECK (kind IN ('browse', 'scan')),
    root             TEXT NOT NULL,          -- one of the agent's data roots
    path             TEXT NOT NULL,          -- relative to `root`; '' for the root
    state            TEXT NOT NULL DEFAULT 'queued'
                     CHECK (state IN ('queued', 'leased', 'done', 'failed')),
    attempt          INT NOT NULL DEFAULT 0 CHECK (attempt >= 0),
    max_attempts     INT NOT NULL DEFAULT 2 CHECK (max_attempts > 0),
    -- A queued request not leased by then fails: the agent is probably
    -- not running, and a scientist shouldn't wait forever to find out.
    start_by         TIMESTAMPTZ NOT NULL,
    lease_expires_at TIMESTAMPTZ,
    progress         TEXT,                   -- from heartbeats
    -- A browse's listing ({ folders, files, truncated }), or a scan's
    -- { truncated } (its files are in `inventory_files`).
    result           JSONB,
    error            TEXT,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at      TIMESTAMPTZ,
    CHECK ((state = 'leased') = (lease_expires_at IS NOT NULL))
);
CREATE INDEX inventories_queued ON inventories (agent_id, created_at) WHERE state = 'queued';
CREATE INDEX inventories_lease_expiry ON inventories (lease_expires_at) WHERE state = 'leased';

-- FileRecords (control-plane.md §2): a file an agent found and hashed.
-- A file that changes on disk gets a new row (a new digest); datasets keep
-- pointing at the bytes they were made from.
CREATE TABLE files (
    id            UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    agent_id      UUID NOT NULL REFERENCES agents (id),
    path          TEXT NOT NULL,
    size          BIGINT NOT NULL CHECK (size >= 0),
    digest        TEXT NOT NULL,
    modified_at   TIMESTAMPTZ NOT NULL,
    first_seen_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (agent_id, path, digest)
);

-- Which files each scan found, in the order the agent listed them.
CREATE TABLE inventory_files (
    inventory_id UUID NOT NULL REFERENCES inventories (id),
    position     INT NOT NULL CHECK (position >= 0),
    file_id      UUID NOT NULL REFERENCES files (id),
    PRIMARY KEY (inventory_id, position)
);
