//! Updates: an item added from a branch or tag link follows its repository. The ref is read
//! again, the new commit is fetched and checked as any link is, and only a yes that names the
//! new commit and the new report's hash moves the item, and every item living on the same copy,
//! to a new clean copy. Nothing of the repository runs, here or ever.

use std::collections::HashSet;

use serde::Serialize;

use super::{text_of, Answer, Offer, RepoOffer, Repos, AGAIN};
use crate::fetch::found::FoundKind;
use crate::fetch::{parse_link, Finding, Report};
use crate::kit::plugin::read_plugin;
use crate::library::{LibraryConfig, LibraryItem};
use crate::store::ItemSource;
use crate::{Error, Result};

const PINNED: &str =
    "This item is pinned to a commit. Add it again from a branch link to follow updates.";
const NOT_FETCHED: &str = "This item was not added from GitHub.";
const NOT_AN_UPDATE: &str = "This read is not an update of that item.";

/// What a check for an update found: the new commit read as any link is, the warnings that are
/// new since the stored report, and the Library names of the items that move together.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct UpdateOffer {
    pub offer: RepoOffer,
    pub new_warnings: Vec<Finding>,
    /// Library names, sorted.
    pub items: Vec<String>,
}

/// Why an update stopped.
enum Stop {
    /// Nothing was changed; the offer may be tried again.
    Refused(Error),
    /// Some items moved and one did not; the offer is spent. The path is the old copy.
    Partial(Error, String),
}

impl From<Error> for Stop {
    fn from(e: Error) -> Stop {
        Stop::Refused(e)
    }
}

/// The rows on `row`'s copy that follow the same ref, with their items, by name. A row whose
/// item is gone is left out.
async fn siblings(repos: &Repos, row: &ItemSource) -> Result<Vec<(ItemSource, LibraryItem)>> {
    let mut out = Vec::new();
    for other in repos.store.library_sources_of_copy(&row.copy_path).await? {
        // An item added from a link to a commit, or to another ref, does not follow this one.
        if other.ref_name != row.ref_name {
            continue;
        }
        if let Ok(item) = repos.store.get_library_item(&other.item_id).await {
            out.push((other, item));
        }
    }
    out.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    Ok(out)
}

impl Repos {
    async fn source_of(&self, item_id: &str) -> Result<ItemSource> {
        self.store
            .library_source(item_id)
            .await?
            .ok_or_else(|| Error::NotFound(NOT_FETCHED.into()))
    }

    /// Reads the item's ref again. `None`: the ref is where the item is. Otherwise the new
    /// commit is downloaded, unpacked and checked as `read` does, and held as an offer.
    pub async fn update_check(&self, item_id: &str) -> Result<Option<UpdateOffer>> {
        self.check_for_update(item_id)
            .await
            .map_err(|e| self.safe(e, &[]))
    }

    async fn check_for_update(&self, item_id: &str) -> Result<Option<UpdateOffer>> {
        let row = self.source_of(item_id).await?;
        let Some(ref_name) = row.ref_name.clone() else {
            return Err(Error::Invalid(PINNED.into()));
        };
        let link = parse_link(&row.source)?;
        let at = self
            .github
            .resolve_ref(&link.owner, &link.repo, &ref_name, &row.folder)
            .await?;
        if at.commit == row.commit {
            return Ok(None);
        }
        let offer = self.read_at(at).await?;
        match self.what_moves(&row, &offer.report).await {
            Ok((items, new_warnings)) => Ok(Some(UpdateOffer {
                offer,
                new_warnings,
                items,
            })),
            Err(e) => {
                self.discard(&offer.id);
                Err(e)
            }
        }
    }

    /// The names of the items an update of `row` would move, and the warnings of `report` that
    /// the stored report of `row` lacks (all of them when it cannot be read).
    async fn what_moves(
        &self,
        row: &ItemSource,
        report: &Report,
    ) -> Result<(Vec<String>, Vec<Finding>)> {
        let items = siblings(self, row)
            .await?
            .into_iter()
            .map(|(_, item)| item.name)
            .collect();
        let stored: HashSet<(String, String, String)> =
            match serde_json::from_str::<Report>(&row.report) {
                Ok(old) => old
                    .warnings
                    .into_iter()
                    .map(|w| (w.rule, w.path, w.excerpt))
                    .collect(),
                Err(_) => HashSet::new(),
            };
        let new_warnings = report
            .warnings
            .iter()
            .filter(|w| !stored.contains(&(w.rule.clone(), w.path.clone(), w.excerpt.clone())))
            .cloned()
            .collect();
        Ok((items, new_warnings))
    }

    /// Moves the item, and every item on its copy that follows the same ref, to a clean copy of
    /// the offer. The offer is taken first, and the answer must name its commit and report hash
    /// in full. Everything is checked before anything changes; a refusal leaves the Library, the
    /// rows and the folders as they were, and keeps the offer. Plugins end with hooks off.
    /// Afterwards the old copy goes when no row names it.
    pub async fn update(
        &self,
        item_id: &str,
        offer_id: &str,
        answer: &Answer,
    ) -> Result<Vec<LibraryItem>> {
        let offer = self
            .take(offer_id)
            .ok_or_else(|| Error::NotFound(AGAIN.into()))?;
        let places = [(offer.holding.as_path(), "the holding folder")];
        match self.update_taken(item_id, &offer, answer).await {
            Ok(items) => {
                Self::drop_holdings(vec![offer]).await;
                Ok(items)
            }
            Err(Stop::Refused(e)) => {
                let e = self.safe(e, &places);
                let pushed_out = self.hold(offer);
                Self::drop_holdings(pushed_out).await;
                Err(e)
            }
            Err(Stop::Partial(e, _)) => {
                let e = self.safe(e, &places);
                Self::drop_holdings(vec![offer]).await;
                Err(e)
            }
        }
    }

    async fn update_taken(
        &self,
        item_id: &str,
        offer: &Offer,
        answer: &Answer,
    ) -> std::result::Result<Vec<LibraryItem>, Stop> {
        Self::refuse_unanswered(offer, answer)?;
        let report_json = serde_json::to_string(&offer.report).map_err(Error::from)?;
        // From before the rows are read until the last one is written: a second update of the
        // same copy waits, and then finds the rows moved.
        let guard = self.library.fetched_copies.lock().await;
        let done = self.update_locked(item_id, offer, &report_json).await;
        drop(guard);
        match done {
            Ok((items, old)) => {
                self.library.delete_unused_copy(&old).await;
                Ok(items)
            }
            Err(Stop::Partial(e, old)) => {
                self.library.delete_unused_copy(&old).await;
                Err(Stop::Partial(e, old))
            }
            Err(refused) => Err(refused),
        }
    }

    /// With the fetched-copies lock held. Returns the items moved and the old copy's path.
    async fn update_locked(
        &self,
        item_id: &str,
        offer: &Offer,
        report_json: &str,
    ) -> std::result::Result<(Vec<LibraryItem>, String), Stop> {
        let row = self.source_of(item_id).await?;
        if row.ref_name.is_none() {
            return Err(Error::Invalid(PINNED.into()).into());
        }
        if !offer.source.eq_ignore_ascii_case(&row.source)
            || offer.folder != row.folder
            || offer.ref_name != row.ref_name
            || offer.commit == row.commit
        {
            return Err(Error::Invalid(NOT_AN_UPDATE.into()).into());
        }
        let moving = siblings(self, &row).await?;
        let (copy_dir, copy_path) = self.copy_of(offer);
        let made = self.ensure_copy(offer, &copy_dir, &copy_path).await?;

        // Every item is looked at in the new copy before one is changed.
        let mut prepared: Vec<(ItemSource, LibraryItem, LibraryConfig)> = Vec::new();
        for (source, item) in moving {
            match self
                .prepare(offer, &source, &item, &copy_dir, &copy_path)
                .await
            {
                Ok(config) => prepared.push((source, item, config)),
                Err(e) => {
                    if made {
                        let _ = tokio::fs::remove_dir_all(&copy_dir).await;
                    }
                    return Err(Stop::Refused(e));
                }
            }
        }

        let mut moved: Vec<LibraryItem> = Vec::new();
        for (source, item, config) in prepared {
            match self
                .move_one(&source, &item, config, offer, &copy_path, report_json)
                .await
            {
                Ok(updated) => moved.push(updated),
                Err(e) => {
                    let why = text_of(self.safe(e, &[(&copy_dir, "the copy")]));
                    if moved.is_empty() {
                        if made {
                            let _ = tokio::fs::remove_dir_all(&copy_dir).await;
                        }
                        return Err(Stop::Refused(Error::Other(format!(
                            "{} could not be updated: {why}.",
                            item.name
                        ))));
                    }
                    let names: Vec<&str> = moved.iter().map(|i| i.name.as_str()).collect();
                    return Err(Stop::Partial(
                        Error::Other(format!(
                            "Updated {}. {} could not be updated: {why}. Update it again.",
                            names.join(", "),
                            item.name
                        )),
                        row.copy_path.clone(),
                    ));
                }
            }
        }
        Ok((moved, row.copy_path))
    }

    /// The config `item` would have in the new copy, or why it cannot move.
    async fn prepare(
        &self,
        offer: &Offer,
        source: &ItemSource,
        item: &LibraryItem,
        copy_dir: &std::path::Path,
        copy_path: &str,
    ) -> Result<LibraryConfig> {
        let Some(found) = offer
            .findings
            .found
            .iter()
            .find(|f| f.key == source.item_key)
        else {
            return Err(Error::Invalid(format!(
                "{} is no longer in the repository. Remove it from the Library, then update.",
                item.name
            )));
        };
        let cannot =
            |why: String| Error::Invalid(format!("{} cannot be updated: {why}", item.name));
        let config = self
            .new_config(found, &item.name, copy_dir, copy_path)
            .await
            .map_err(|e| cannot(text_of(self.safe(e, &[(copy_dir, "the copy")]))))?;
        if let (FoundKind::Plugin, LibraryConfig::Plugin(plugin)) = (&found.kind, &config) {
            let dir = std::path::PathBuf::from(&plugin.path);
            let readable = tokio::task::spawn_blocking(move || read_plugin(&dir).is_ok())
                .await
                .map_err(super::joined)?;
            if !readable {
                return Err(cannot("its folder in the new copy cannot be read".into()));
            }
        }
        Ok(config)
    }

    /// Changes one item to `config` through the Library and writes its row for the new commit.
    /// When the row cannot be written the item's earlier config is put back.
    async fn move_one(
        &self,
        source: &ItemSource,
        item: &LibraryItem,
        config: LibraryConfig,
        offer: &Offer,
        copy_path: &str,
        report_json: &str,
    ) -> Result<LibraryItem> {
        let updated = self.library.update(&item.id, config).await?;
        let row = ItemSource {
            item_id: item.id.clone(),
            source: source.source.clone(),
            item_key: source.item_key.clone(),
            commit: offer.commit.clone(),
            folder: source.folder.clone(),
            ref_name: source.ref_name.clone(),
            copy_path: copy_path.to_string(),
            report: report_json.to_string(),
            added_at: source.added_at.clone(),
        };
        if let Err(e) = self.store.put_library_source(&row).await {
            // An item that reads the new copy while its row names the old one would be lost
            // to the removal of either.
            let _ = self.library.update(&item.id, item.config.clone()).await;
            return Err(e);
        }
        Ok(updated)
    }
}
