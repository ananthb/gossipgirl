CREATE TABLE IF NOT EXISTS hugo_blob_cache (
  input_id TEXT NOT NULL REFERENCES inputs(id) ON DELETE CASCADE,
  path TEXT NOT NULL,
  blob_sha TEXT NOT NULL,
  item_json TEXT, -- NULL if parsed as draft/ignored
  updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
  PRIMARY KEY (input_id, path)
);
