//! A plugin a kit names by repository and commit. A kit is written by someone else, so this is
//! a trust path of its own: only the plugin of a bare `github.com` repository is fetched, only
//! at a commit that is in the repository's own main branch, the rule check must find no block,
//! and the plugin is added with its hooks off, whatever its files or the kit say. An item in
//! the Library is replaced only when it was added from that same repository, as the very plugin
//! that is picked now (the row's key and folder must match the pick). Nothing of the
//! repository runs, and nothing is kept but the clean copy and the Library's rows.

use std::path::Path;
use std::sync::Arc;

use super::update::copy_is_named;
use super::{remove_entry, text_of, Answer, Offer, Pick, Repos};
use crate::fetch::found::{find, Found, FoundKind, ServerFiles};
use crate::fetch::{
    parse_link, show, Findings, LinkAt, RepoLink, Report, Resolved, NAME_SHOWN, TEXT_SHOWN,
};
use crate::library::{LibraryConfig, LibraryItem};
use crate::store::ItemSource;
use crate::util::new_id;
use crate::{Error, Result};

/// Why a source that is not a bare `github.com` repository is not fetched.
pub const GITHUB_ONLY: &str = "this Sage fetches plugins from GitHub only";
const FULL_COMMIT: &str = "a kit must name a full commit";

/// What `add_pinned` made of the Library: the item, and how many warnings its check holds (the
/// report itself is stored with the item's row).
#[derive(Clone, PartialEq, Debug)]
pub struct Pinned {
    pub item: LibraryItem,
    pub warnings: usize,
}

/// The warnings of a stored report; none when it cannot be read.
fn warnings_of(report_json: &str) -> usize {
    serde_json::from_str::<Report>(report_json)
        .map(|report| report.warnings.len())
        .unwrap_or(0)
}

/// The plugin of `findings` a kit means by `name`: the one at the repository's root when its
/// name is `name` or when it is all there is, else the marketplace entry of that name. A server
/// is never the answer.
fn pick_plugin<'a>(findings: &'a Findings, name: &str) -> Option<&'a Found> {
    let plugins = || {
        findings
            .found
            .iter()
            .filter(|f| f.kind == FoundKind::Plugin)
    };
    if let Some(root) = plugins().find(|f| f.folder.is_empty()) {
        if root.name == name || findings.found.len() == 1 {
            return Some(root);
        }
    }
    plugins().find(|f| f.name == name)
}

impl Repos {
    /// Fetches the plugin `name` of the repository `source` at `commit` and adds it to the
    /// Library under that name, with its hooks off. `source` must be a bare `github.com`
    /// repository link and `commit` 40 hex digits that are in the main branch's history.
    ///
    /// With `replace` (an item's id) the item must be a plugin that was added from the same
    /// repository, as the plugin picked now (its row's `item_key` is the pick's and its folder
    /// is the root), else nothing changes. At the commit it already has it is returned as it is
    /// with its stored warning count; what `name` picks is then read from the item's own clean
    /// copy of that commit, and nothing is asked of GitHub unless the copy cannot tell. At
    /// another commit it moves to the new commit's copy, ends with hooks off, and its old copy
    /// goes when nothing names it. Items that share its old copy stay where they are.
    ///
    /// Any block of the check refuses, naming the first. Warnings do not: their number is
    /// returned and the report is stored with the item's row. The holding folder is removed in
    /// every case.
    pub async fn add_pinned(
        &self,
        name: &str,
        source: &str,
        commit: &str,
        replace: Option<&str>,
    ) -> Result<Pinned> {
        let link = parse_link(source)
            .ok()
            .filter(|link| link.at == LinkAt::Head)
            .ok_or_else(|| Error::Invalid(GITHUB_ONLY.into()))?;
        let commit = commit.to_ascii_lowercase();
        if commit.len() != 40 || !commit.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(Error::Invalid(FULL_COMMIT.into()));
        }
        let id = new_id();
        let archive = self.fetched.join(format!(".incoming-{id}.tar.gz"));
        let holding = self.fetched.join(format!(".incoming-{id}"));
        let outcome = self
            .pinned(name, &link, &commit, replace, &archive, &holding)
            .await;
        // Whatever happened, nothing of the download stays.
        let (gone_archive, gone_holding) = (archive.clone(), holding.clone());
        let _ = tokio::task::spawn_blocking(move || {
            remove_entry(&gone_archive);
            remove_entry(&gone_holding);
        })
        .await;
        outcome.map_err(|e| self.safe(e, &[(&holding, "the holding folder")]))
    }

    async fn pinned(
        &self,
        name: &str,
        link: &RepoLink,
        commit: &str,
        replace: Option<&str>,
        archive: &Path,
        holding: &Path,
    ) -> Result<Pinned> {
        let source = link.source();
        // Before any request: the item must be one this repository gave. That it is the plugin
        // that is picked now is known only once the repository has been read.
        if let Some(id) = replace {
            let (_, row) = self.replaceable(id, &source, name, None).await?;
            if row.commit == commit && row.folder.is_empty() {
                // The item's clean copy is this commit: what `name` picks there is read from it.
                // A copy that is gone, or that does not hold the plugin (a copy leaves `.git*`
                // behind), cannot tell; then the commit is fetched as below.
                let (copy, repo, wanted) = (
                    std::path::PathBuf::from(&row.copy_path),
                    link.repo.clone(),
                    name.to_string(),
                );
                let key = tokio::task::spawn_blocking(move || {
                    pick_plugin(&find(&copy, &repo), &wanted).map(|found| found.key.clone())
                })
                .await
                .ok()
                .flatten();
                if let Some(key) = key {
                    // The same refusal as below when it is another plugin of the repository.
                    let (item, row) = self.replaceable(id, &source, name, Some(&key)).await?;
                    return Ok(Pinned {
                        item,
                        warnings: warnings_of(&row.report),
                    });
                }
            }
        }
        self.github
            .own_commit(&link.owner, &link.repo, commit)
            .await
            .map_err(|e| match e {
                // The link's advice means nothing in a kit.
                Error::Invalid(m) => Error::Invalid(m.replace(
                    "Paste a link to a branch or a tag.",
                    "Ask who made the kit for a commit on the main branch.",
                )),
                other => other,
            })?;
        tokio::fs::create_dir_all(&self.fetched).await?;
        let at = Resolved {
            owner: link.owner.clone(),
            repo: link.repo.clone(),
            commit: commit.to_string(),
            ref_name: None,
            folder: String::new(),
        };
        let (findings, report) = self.unpack_into(&at, archive, holding).await?;
        let offer = Offer {
            id: String::new(),
            holding: holding.to_path_buf(),
            owner: link.owner.clone(),
            repo: link.repo.clone(),
            source,
            commit: commit.to_string(),
            folder: String::new(),
            ref_name: None,
            findings,
            report,
        };
        // Any block, anywhere in the repository, stops it.
        let shown = Answer {
            commit: offer.commit.clone(),
            report_hash: offer.report.hash.clone(),
        };
        Self::refuse_unanswered(&offer, &shown, "This cannot be added")?;
        let Some(found) = pick_plugin(&offer.findings, name) else {
            return Err(
                match offer.findings.cannot_add.iter().find(|c| c.name == name) {
                    Some(no) => Error::Invalid(format!(
                        "{} cannot be added: {}",
                        show(name, NAME_SHOWN),
                        show(&no.why, TEXT_SHOWN)
                    )),
                    None => Error::NotFound(format!(
                        "{} is not in that repository",
                        show(name, NAME_SHOWN)
                    )),
                },
            );
        };
        let report_json = serde_json::to_string(&offer.report)?;
        let warnings = offer.report.warnings.len();

        // From before the copy is looked for until the rows are written, as `add` does.
        let guard = self.library.fetched_copies.lock().await;
        let done = match replace {
            None => self
                .pinned_add(&offer, found, name, &report_json)
                .await
                .map(|item| (item, None, warnings)),
            Some(id) => {
                self.pinned_move(&offer, found, id, name, &report_json)
                    .await
            }
        };
        drop(guard);
        let (item, old_copy, warnings) = done?;
        if let Some((old, before)) = old_copy {
            self.delete_old_copy(&old, &[before]).await;
        }
        Ok(Pinned { item, warnings })
    }

    /// The item `id` and its row when it is a plugin added from `source` (whatever the case) and,
    /// when `key` is given, is what `key` names in the repository.
    async fn replaceable(
        &self,
        id: &str,
        source: &str,
        name: &str,
        key: Option<&str>,
    ) -> Result<(LibraryItem, ItemSource)> {
        let not_from = || {
            Error::Invalid(format!(
                "{name} in the Library was not added from that repository"
            ))
        };
        let item = self.store.get_library_item(id).await?;
        let row = self.store.library_source(id).await?.ok_or_else(not_from)?;
        let plugin = matches!(item.config, LibraryConfig::Plugin(_));
        if !plugin || !row.source.eq_ignore_ascii_case(source) {
            return Err(not_from());
        }
        // It must be the plugin that is picked now, not another one of the repository.
        if key.is_some_and(|key| row.item_key != key || !row.folder.is_empty()) {
            return Err(Error::Invalid(format!(
                "{name} in the Library is another plugin of that repository"
            )));
        }
        Ok((item, row))
    }

    /// A new item from the copy of the offer, under `name`. With the lock held. A copy this call
    /// made is taken back when nothing was added.
    async fn pinned_add(
        &self,
        offer: &Offer,
        found: &Found,
        name: &str,
        report_json: &str,
    ) -> Result<LibraryItem> {
        let (copy_dir, copy_path) = self.copy_of(offer);
        let made = self.ensure_copy(offer, &copy_dir, &copy_path).await?;
        let pick = Pick {
            key: found.key.clone(),
            name: name.to_string(),
        };
        let files = Arc::new(ServerFiles::new(&copy_dir));
        match self
            .add_one(
                offer,
                &pick,
                found,
                &copy_dir,
                &copy_path,
                &files,
                report_json,
            )
            .await
        {
            Ok(item) => Ok(item),
            Err(e) => {
                if made {
                    let _ = tokio::fs::remove_dir_all(&copy_dir).await;
                }
                Err(self.safe(e, &[(&copy_dir, "the copy")]))
            }
        }
    }

    /// Moves the item `id` to the copy of the offer, as an update moves one item, with the lock
    /// held. Returns the item, the old copy's path with the item as it was (for the old copy to
    /// be deleted after the lock is released) and the warnings. Every refusal leaves the Library
    /// and its rows as they were.
    async fn pinned_move(
        &self,
        offer: &Offer,
        found: &Found,
        id: &str,
        name: &str,
        report_json: &str,
    ) -> Result<(LibraryItem, Option<(String, LibraryItem)>, usize)> {
        // Looked at again: it may have moved since the first look.
        let (item, row) = self
            .replaceable(id, &offer.source, name, Some(&found.key))
            .await?;
        if row.commit == offer.commit {
            let warnings = warnings_of(&row.report);
            return Ok((item, None, warnings));
        }
        let (copy_dir, copy_path) = self.copy_of(offer);
        let made = self.ensure_copy(offer, &copy_dir, &copy_path).await?;
        let drop_new_copy = || async {
            if made {
                let _ = tokio::fs::remove_dir_all(&copy_dir).await;
            }
        };
        // The row it ends with: the kit's plugin of the repository's root, pinned.
        let mut next = row.clone();
        next.item_key = found.key.clone();
        next.folder = String::new();
        next.ref_name = None;
        let files = Arc::new(ServerFiles::new(&copy_dir));
        let config = match self
            .prepare(offer, &next, &item, &copy_dir, &copy_path, &files)
            .await
        {
            Ok(config) => config,
            Err(e) => {
                drop_new_copy().await;
                return Err(e);
            }
        };
        match self
            .move_one(&next, &item, config, offer, &copy_path, report_json)
            .await
        {
            Ok(updated) => Ok((
                updated,
                Some((row.copy_path, item)),
                offer.report.warnings.len(),
            )),
            Err((e, _)) => {
                let why = text_of(self.safe(e, &[(&copy_dir, "the copy")]));
                if made
                    && !copy_is_named(&self.store, &copy_path, std::slice::from_ref(&item)).await
                {
                    drop_new_copy().await;
                }
                Err(Error::Other(format!(
                    "{} could not be updated: {why}.",
                    item.name
                )))
            }
        }
    }
}
