-- Where a Library item came from, when it was added from a GitHub repository (add from GitHub
-- spec section 10). The row belongs to the item and goes with it.
CREATE TABLE library_sources (
  item_id     TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
  source      TEXT NOT NULL,
  item_key    TEXT NOT NULL,
  commit_sha  TEXT NOT NULL,
  folder      TEXT NOT NULL,
  ref_name    TEXT NULL,
  copy_path   TEXT NOT NULL,
  report      TEXT NOT NULL,
  added_at    TEXT NOT NULL
);
CREATE INDEX library_sources_copy ON library_sources(copy_path);
