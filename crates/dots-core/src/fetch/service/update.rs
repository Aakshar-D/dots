//! Updates: an item added from a branch or tag link follows its repository. The ref is read
//! again, the new commit is fetched and checked as any link is, and only a yes that names the
//! new commit and the new report's hash moves the item, and every item living on the same copy,
//! to a new clean copy. Nothing of the repository runs, here or ever.

use std::collections::HashSet;
use std::sync::Arc;

use serde::Serialize;

use super::{text_of, Answer, Offer, RepoOffer, Repos, AGAIN};
use crate::fetch::found::{FoundKind, ServerFiles};
use crate::fetch::{parse_link, show, Finding, Report, NAME_SHOWN, TEXT_SHOWN};
use crate::kit::plugin::read_plugin;
use crate::library::{LibraryConfig, LibraryItem, McpServerConfig};
use crate::store::{ItemSource, Store};
use crate::{Error, Result};

const PINNED: &str =
    "This item is pinned to a commit. Add it again from a branch link to follow updates.";
const NOT_FETCHED: &str = "This item was not added from GitHub.";
const NOT_AN_UPDATE: &str = "This read is not an update of that item.";

/// What a check for an update found: the new commit read as any link is, the warnings that are
/// new since the stored report, and the items that move together.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct UpdateOffer {
    pub offer: RepoOffer,
    pub new_warnings: Vec<Finding>,
    /// Sorted by name. Each item's `key` and `name` are the pick `Repos::question` takes for it
    /// on this offer, so the update's question is built from the offer alone.
    pub items: Vec<UpdateItem>,
}

/// An item an update moves: its Library id and name, and its key in the repository.
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
pub struct UpdateItem {
    pub id: String,
    /// What it is in the repository, as `Found.key`: `plugin:<folder>`, `server:<file>#<name>`.
    pub key: String,
    pub name: String,
}

/// Why an update stopped.
enum Stop {
    /// Nothing was changed; the offer may be tried again.
    Refused(Error),
    /// Some items moved and one did not; the offer is spent. The path is the old copy, the items
    /// are every sibling of the update.
    Partial(Error, String, Vec<LibraryItem>),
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

    /// The items an update of `row` would move, and the warnings of `report` that the stored
    /// report of `row` lacks (all of them when it cannot be read).
    async fn what_moves(
        &self,
        row: &ItemSource,
        report: &Report,
    ) -> Result<(Vec<UpdateItem>, Vec<Finding>)> {
        let items = siblings(self, row)
            .await?
            .into_iter()
            .map(|(source, item)| UpdateItem {
                id: item.id,
                key: source.item_key,
                name: item.name,
            })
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
            Err(Stop::Partial(e, _, _)) => {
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
        Self::refuse_unanswered(offer, answer, "This update cannot be applied")?;
        let report_json = serde_json::to_string(&offer.report).map_err(Error::from)?;
        // From before the rows are read until the last one is written: a second update of the
        // same copy waits, and then finds the rows moved.
        let guard = self.library.fetched_copies.lock().await;
        let done = self.update_locked(item_id, offer, &report_json).await;
        drop(guard);
        match done {
            Ok((items, old, all)) => {
                self.delete_old_copy(&old, &all).await;
                Ok(items)
            }
            Err(Stop::Partial(e, old, all)) => {
                self.delete_old_copy(&old, &all).await;
                Err(Stop::Partial(e, old, all))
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
    ) -> std::result::Result<(Vec<LibraryItem>, String, Vec<LibraryItem>), Stop> {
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
        let files = Arc::new(ServerFiles::new(&copy_dir));

        // Every item is looked at in the new copy before one is changed.
        let mut prepared: Vec<(ItemSource, LibraryItem, LibraryConfig)> = Vec::new();
        for (source, item) in moving {
            match self
                .prepare(offer, &source, &item, &copy_dir, &copy_path, &files)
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

        // The invariant, on every path out of here: each sibling's row and stored config name
        // the same copy, and that copy exists. A sibling that was not reached stays on the old
        // copy (config and row); one that moved is on the new copy (config and row); one that
        // failed is put back on the old one, or, when that cannot be done, its row follows its
        // config to the new copy. The new copy goes only when nothing stored names it, and the
        // old copy only when no row does (`delete_unused_copy`, after the lock is released).
        let mut moved: Vec<LibraryItem> = Vec::new();
        let all: Vec<LibraryItem> = prepared.iter().map(|(_, item, _)| item.clone()).collect();
        let mut reached: Vec<LibraryItem> = Vec::new();
        for (source, item, config) in prepared {
            reached.push(item.clone());
            match self
                .move_one(&source, &item, config, offer, &copy_path, report_json)
                .await
            {
                Ok(updated) => moved.push(updated),
                Err((e, stuck)) => {
                    let why = text_of(self.safe(e, &[(&copy_dir, "the copy")]));
                    if made && !copy_is_named(&self.store, &copy_path, &reached).await {
                        let _ = tokio::fs::remove_dir_all(&copy_dir).await;
                    }
                    if moved.is_empty() && !stuck {
                        return Err(Stop::Refused(Error::Other(format!(
                            "{} could not be updated: {why}.",
                            item.name
                        ))));
                    }
                    let done = if moved.is_empty() {
                        String::new()
                    } else {
                        let names: Vec<&str> = moved.iter().map(|i| i.name.as_str()).collect();
                        format!("Updated {}. ", names.join(", "))
                    };
                    let message = if stuck {
                        format!(
                            "{done}{} moved to the new commit, but its servers could not all be \
                             set up: {why}. Open it in the Library and refresh it.",
                            item.name
                        )
                    } else {
                        format!(
                            "{done}{} could not be updated: {why}. Update it again.",
                            item.name
                        )
                    };
                    return Err(Stop::Partial(
                        Error::Other(message),
                        row.copy_path.clone(),
                        all,
                    ));
                }
            }
        }
        Ok((moved, row.copy_path, all))
    }

    /// Deletes the old copy unless something stored still names it: a row (which
    /// `delete_unused_copy` checks itself), or the stored config of a sibling or of a server
    /// its plugin owns.
    pub(super) async fn delete_old_copy(&self, old: &str, siblings: &[LibraryItem]) {
        if !copy_is_named(&self.store, old, siblings).await {
            self.library.delete_unused_copy(old).await;
        }
    }

    /// The config `item` would have in the new copy, or why it cannot move. `files` are the
    /// server files of the new copy.
    pub(super) async fn prepare(
        &self,
        offer: &Offer,
        source: &ItemSource,
        item: &LibraryItem,
        copy_dir: &std::path::Path,
        copy_path: &str,
        files: &Arc<ServerFiles>,
    ) -> Result<LibraryConfig> {
        let Some(found) = offer
            .findings
            .found
            .iter()
            .find(|f| f.key == source.item_key)
        else {
            // Still in the repository, but as something that cannot be added now.
            let tail = source
                .item_key
                .rsplit(['#', '/', ':'])
                .next()
                .unwrap_or_default();
            if let Some(no) = offer
                .findings
                .cannot_add
                .iter()
                .find(|c| c.name == item.name || (!tail.is_empty() && c.name == tail))
            {
                return Err(Error::Invalid(format!(
                    "{} can no longer be added: {}. Remove it from the Library, then update.",
                    show(&item.name, NAME_SHOWN),
                    show(&no.why, TEXT_SHOWN)
                )));
            }
            return Err(Error::Invalid(format!(
                "{} is no longer in the repository. Remove it from the Library, then update.",
                item.name
            )));
        };
        let cannot =
            |why: String| Error::Invalid(format!("{} cannot be updated: {why}", item.name));
        let config = self
            .new_config(found, &item.name, copy_dir, copy_path, files)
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
    /// `LibraryService::update` is not atomic (the config is stored before the plugin's servers
    /// are brought in line), so on any failure the stored config is looked at again and, when it
    /// is no longer the old one, the old one is put back. When that cannot be done either, the
    /// item reads the new copy: its row is written for it too, and `true` says so.
    pub(super) async fn move_one(
        &self,
        source: &ItemSource,
        item: &LibraryItem,
        config: LibraryConfig,
        offer: &Offer,
        copy_path: &str,
        report_json: &str,
    ) -> std::result::Result<LibraryItem, (Error, bool)> {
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
        let failure = match self.library.update(&item.id, config).await {
            Ok(updated) => match self.store.put_library_source(&row).await {
                Ok(()) => return Ok(updated),
                Err(e) => e,
            },
            Err(e) => e,
        };
        let changed = match self.store.get_library_item(&item.id).await {
            Ok(now) => now.config != item.config,
            Err(_) => false,
        };
        if changed {
            let _ = self.library.update(&item.id, item.config.clone()).await;
        }
        let stuck = match self.store.get_library_item(&item.id).await {
            Ok(now) => names_copy(&now.config, copy_path),
            Err(_) => false,
        };
        if stuck {
            let _ = self.store.put_library_source(&row).await;
        }
        Err((failure, stuck))
    }
}

/// Whether anything stored names the copy: a row, the stored config of one of `items` (read
/// again now), or the stored config of a server one of them owns (a plugin's servers are
/// written with the plugin's folder in their commands). Not knowing counts as named.
pub(super) async fn copy_is_named(store: &Store, copy_path: &str, items: &[LibraryItem]) -> bool {
    match store.library_sources_of_copy(copy_path).await {
        Ok(rows) if rows.is_empty() => {}
        _ => return true,
    }
    for item in items {
        let mut stored = Vec::new();
        match store.get_library_item(&item.id).await {
            Ok(now) => stored.push(now),
            Err(Error::NotFound(_)) => {}
            Err(_) => return true,
        }
        match store.owned_library_items(&item.id).await {
            Ok(owned) => stored.extend(owned),
            Err(_) => return true,
        }
        if stored.iter().any(|i| names_copy(&i.config, copy_path)) {
            return true;
        }
    }
    false
}

/// Whether `config` reads the folder `copy_path` or something inside it.
fn names_copy(config: &LibraryConfig, copy_path: &str) -> bool {
    let inside = |text: &str| {
        text.contains(copy_path)
            || text
                .replace('\\', "/")
                .contains(&copy_path.replace('\\', "/"))
    };
    match config {
        LibraryConfig::Plugin(plugin) => inside(&plugin.path),
        LibraryConfig::McpServer(McpServerConfig::Stdio {
            command,
            args,
            cwd,
            env,
        }) => {
            inside(command)
                || args.iter().any(|a| inside(a))
                || cwd.as_deref().is_some_and(inside)
                || env.values().any(|v| inside(v))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::PluginConfig;

    #[tokio::test]
    async fn a_copy_named_by_a_plugins_own_server_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("dots.db")).await.unwrap();
        let (old, new) = (
            "/fetched/acme-x-aaaaaaaaaaaa",
            "/fetched/acme-x-bbbbbbbbbbbb",
        );
        let plugin = store
            .add_library_item(
                "p",
                &LibraryConfig::Plugin(PluginConfig {
                    path: old.into(),
                    installed_id: None,
                    run_hooks: false,
                }),
                None,
            )
            .await
            .unwrap();
        // Its own server was moved to the other copy; the plugin itself is on the old one.
        store
            .add_library_item(
                "p-server",
                &LibraryConfig::McpServer(McpServerConfig::Stdio {
                    command: "node".into(),
                    args: vec![format!("{new}/srv.js")],
                    cwd: None,
                    env: Default::default(),
                }),
                Some(&plugin.id),
            )
            .await
            .unwrap();
        let items = [plugin];
        assert!(
            copy_is_named(&store, old, &items).await,
            "the plugin's folder"
        );
        assert!(
            copy_is_named(&store, new, &items).await,
            "its server's command"
        );
        assert!(!copy_is_named(&store, "/fetched/acme-x-cccccccccccc", &items).await);
        assert!(!copy_is_named(&store, new, &[]).await);
    }
}
