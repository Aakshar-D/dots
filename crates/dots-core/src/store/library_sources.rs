//! `library_sources`: where a Library item came from, for an item added from a GitHub
//! repository (add from GitHub spec section 10). One row per item; it goes with the item.

use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::Row;

use super::Store;
use crate::Result;

const COLUMNS: &str =
    "item_id, source, item_key, commit_sha, folder, ref_name, copy_path, report, added_at";

/// The repository and commit a Library item was added from, and the clean copy it reads.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct ItemSource {
    pub item_id: String,
    /// `https://github.com/<owner>/<repo>`.
    pub source: String,
    /// What it is in the repository: `plugin:<folder>` or `server:<file>#<name>`.
    pub item_key: String,
    /// 40 hex.
    pub commit: String,
    /// The linked folder; empty for the root.
    pub folder: String,
    /// The branch or tag of the link; `None` for a link to a commit.
    pub ref_name: Option<String>,
    pub copy_path: String,
    /// The rule report as JSON, as given.
    pub report: String,
    pub added_at: String,
}

fn from_row(row: &SqliteRow) -> Result<ItemSource> {
    Ok(ItemSource {
        item_id: row.try_get("item_id")?,
        source: row.try_get("source")?,
        item_key: row.try_get("item_key")?,
        commit: row.try_get("commit_sha")?,
        folder: row.try_get("folder")?,
        ref_name: row.try_get("ref_name")?,
        copy_path: row.try_get("copy_path")?,
        report: row.try_get("report")?,
        added_at: row.try_get("added_at")?,
    })
}

impl Store {
    /// Stores the row, replacing the item's earlier one. The item must exist.
    pub async fn put_library_source(&self, row: &ItemSource) -> Result<()> {
        sqlx::query(&format!(
            "INSERT OR REPLACE INTO library_sources ({COLUMNS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)"
        ))
        .bind(&row.item_id)
        .bind(&row.source)
        .bind(&row.item_key)
        .bind(&row.commit)
        .bind(&row.folder)
        .bind(&row.ref_name)
        .bind(&row.copy_path)
        .bind(&row.report)
        .bind(&row.added_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn library_source(&self, item_id: &str) -> Result<Option<ItemSource>> {
        let row = sqlx::query(&format!(
            "SELECT {COLUMNS} FROM library_sources WHERE item_id = ?"
        ))
        .bind(item_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(from_row).transpose()
    }

    /// Every row, by item id.
    pub async fn library_sources(&self) -> Result<Vec<ItemSource>> {
        sqlx::query(&format!(
            "SELECT {COLUMNS} FROM library_sources ORDER BY item_id"
        ))
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(from_row)
        .collect()
    }

    /// The rows that name `copy_path`, compared as stored, by item id.
    pub async fn library_sources_of_copy(&self, copy_path: &str) -> Result<Vec<ItemSource>> {
        sqlx::query(&format!(
            "SELECT {COLUMNS} FROM library_sources WHERE copy_path = ? ORDER BY item_id"
        ))
        .bind(copy_path)
        .fetch_all(&self.pool)
        .await?
        .iter()
        .map(from_row)
        .collect()
    }
}
