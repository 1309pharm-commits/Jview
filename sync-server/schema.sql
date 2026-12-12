-- DejaView's own sync server: the tables MockCloud keeps in memory (src/sync/transport/mock.rs).
-- Safe to run again: every statement only creates what is missing.

-- The newest version of every record.
CREATE TABLE IF NOT EXISTS records (
  name TEXT PRIMARY KEY,
  schema_version INTEGER NOT NULL,
  revision INTEGER NOT NULL,
  origin_device TEXT NOT NULL,
  modified_ms INTEGER NOT NULL,
  payload BLOB NOT NULL,
  -- The change tag a save must name to write over this version.
  tag INTEGER NOT NULL
);

-- The change log. A device's checkpoint is the last seq it has fetched.
CREATE TABLE IF NOT EXISTS changes (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  -- 'saved', 'deleted' or 'zone_deleted'.
  kind TEXT NOT NULL,
  name TEXT,
  -- The device that made the change; a fetch leaves out a device's own changes.
  writer TEXT
);

-- 'next_tag' and 'zone_exists'.
CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value INTEGER NOT NULL
);

INSERT OR IGNORE INTO meta (key, value) VALUES ('next_tag', 0);
INSERT OR IGNORE INTO meta (key, value) VALUES ('zone_exists', 1);
