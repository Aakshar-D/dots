//! Reads a GitHub link into an offer, says what a yes would do, and on a yes makes a clean copy
//! and adds the picked items to the Library. This is where the feature's trust sits: nothing
//! from a repository runs here, and nothing is added without an answer that names the commit
//! and the report that were shown.
//!
//! An offer lives in a holding folder, `<fetched>/.incoming-<id>/`, until it is added,
//! discarded or pushed out by a newer one. No path of this machine is in anything a person is
//! shown: messages name the repository, the commit and paths inside the linked folder.

mod copy;
mod question;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

pub use self::copy::copy_name;
pub use self::question::{AddQuestion, Send};
use crate::engine::claude::once::OnceRunner;
use crate::fetch::found::{find, server_config, CannotAdd, Found, FoundKind};
use crate::fetch::review::{review as ask_model, ReviewNote};
use crate::fetch::unpack::{unpack, Limits};
use crate::fetch::{check, parse_link, Findings, GitHub, Report, Resolved};
use crate::kit::plugin::read_plugin;
use crate::library::{LibraryConfig, LibraryItem, McpServerConfig, PluginConfig};
use crate::library_service::LibraryService;
use crate::skill_creator::is_link;
use crate::store::{ItemSource, Store};
use crate::util::{new_id, now};
use crate::{Error, Result};

/// The offers held at once; a fifth discards the oldest.
pub const MAX_OFFERS: usize = 4;

const AGAIN: &str = "Read the link again.";
const NOT_READ: &str = "not part of what was read";
const OUTSIDE: &str = "its command points outside the copy";

/// What a link offers: what can be added, what cannot, and the rule report the yes is tied to.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct RepoOffer {
    pub id: String,
    /// `https://github.com/<owner>/<repo>`.
    pub source: String,
    /// 40 hex.
    pub commit: String,
    /// The linked folder, relative with `/`; empty for the root.
    pub folder: String,
    pub ref_name: Option<String>,
    pub found: Vec<Found>,
    pub cannot_add: Vec<CannotAdd>,
    pub report: Report,
}

/// One thing to add: what it is in the repository and the name the person gave it.
#[derive(Deserialize, Clone, Debug)]
pub struct Pick {
    pub key: String,
    pub name: String,
}

/// The yes: the commit and the report hash the person was shown.
#[derive(Deserialize, Clone, Debug)]
pub struct Answer {
    pub commit: String,
    pub report_hash: String,
}

/// What an add did. `not_added` is (the name picked, why). `sends` is what the added http
/// servers read and where they send it, for the origins to be recorded after the yes.
#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct Added {
    pub items: Vec<LibraryItem>,
    pub not_added: Vec<(String, String)>,
    pub sends: Vec<Send>,
}

#[derive(Clone)]
struct Offer {
    id: String,
    holding: PathBuf,
    owner: String,
    repo: String,
    source: String,
    commit: String,
    folder: String,
    ref_name: Option<String>,
    findings: Findings,
    report: Report,
}

impl Offer {
    fn view(&self) -> RepoOffer {
        RepoOffer {
            id: self.id.clone(),
            source: self.source.clone(),
            commit: self.commit.clone(),
            folder: self.folder.clone(),
            ref_name: self.ref_name.clone(),
            found: self.findings.found.clone(),
            cannot_add: self.findings.cannot_add.clone(),
            report: self.report.clone(),
        }
    }
}

pub struct Repos {
    store: Store,
    library: LibraryService,
    github: GitHub,
    once: Arc<OnceRunner>,
    /// `<data>/fetched`: holding folders, clean copies.
    fetched: PathBuf,
    limits: Limits,
    /// Oldest first. Never held across an await.
    offers: Mutex<VecDeque<Offer>>,
}

/// An error that is not for a person's eyes (it may hold a path) as one that is.
fn plain(e: Error) -> Error {
    match e {
        Error::Io(_) => Error::Other("Sage could not read the repository's files.".into()),
        other => other,
    }
}

fn joined(error: tokio::task::JoinError) -> Error {
    Error::Other(format!("reading the repository failed: {error}"))
}

/// Deletes the folder or file `path`, never through a link. Best effort.
fn remove_entry(path: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if is_link(path) {
        // Only the link itself goes; what it leads to is left alone.
        if std::fs::remove_file(path).is_err() {
            let _ = std::fs::remove_dir(path);
        }
    } else if meta.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

impl Repos {
    /// `library` should be a clone of the Library service the runtime uses, so that the lock
    /// for clean copies is the same one `remove` takes.
    pub fn new(
        store: Store,
        library: LibraryService,
        github: GitHub,
        once: Arc<OnceRunner>,
        fetched: PathBuf,
    ) -> Repos {
        Repos {
            store,
            library,
            github,
            once,
            fetched,
            limits: Limits::default(),
            offers: Mutex::new(VecDeque::new()),
        }
    }

    fn offers(&self) -> std::sync::MutexGuard<'_, VecDeque<Offer>> {
        self.offers.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn take(&self, offer_id: &str) -> Option<Offer> {
        let mut offers = self.offers();
        let at = offers.iter().position(|o| o.id == offer_id)?;
        offers.remove(at)
    }

    fn get(&self, offer_id: &str) -> Result<Offer> {
        self.offers()
            .iter()
            .find(|o| o.id == offer_id)
            .cloned()
            .ok_or_else(|| Error::NotFound(AGAIN.into()))
    }

    /// Holds `offer` as the newest; the oldest beyond `MAX_OFFERS` go, with their folders.
    fn hold(&self, offer: Offer) {
        let pushed_out: Vec<Offer> = {
            let mut offers = self.offers();
            offers.push_back(offer);
            let mut out = Vec::new();
            while offers.len() > MAX_OFFERS {
                out.extend(offers.pop_front());
            }
            out
        };
        for old in pushed_out {
            remove_entry(&old.holding);
        }
    }

    /// Reads the link: resolves it, downloads the commit, unpacks the linked folder into a
    /// holding folder, finds what it offers and checks it. Nothing of it is run. Whatever was
    /// made is deleted when anything fails.
    pub async fn read(&self, link: &str) -> Result<RepoOffer> {
        let link = parse_link(link)?;
        let at = self.github.resolve(&link).await?;
        tokio::fs::create_dir_all(&self.fetched)
            .await
            .map_err(|e| plain(e.into()))?;
        let id = new_id();
        let archive = self.fetched.join(format!(".incoming-{id}.tar.gz"));
        let holding = self.fetched.join(format!(".incoming-{id}"));
        let made = self.unpack_into(&at, &archive, &holding).await;
        let _ = tokio::fs::remove_file(&archive).await;
        let (findings, report) = match made {
            Ok(made) => made,
            Err(e) => {
                let _ = tokio::fs::remove_dir_all(&holding).await;
                return Err(plain(e));
            }
        };
        let offer = Offer {
            id,
            holding,
            owner: at.owner.clone(),
            repo: at.repo.clone(),
            source: format!("https://github.com/{}/{}", at.owner, at.repo),
            commit: at.commit,
            folder: at.folder,
            ref_name: at.ref_name,
            findings,
            report,
        };
        let view = offer.view();
        self.hold(offer);
        Ok(view)
    }

    /// Downloads and unpacks; the network part holds no lock.
    async fn unpack_into(
        &self,
        at: &Resolved,
        archive: &Path,
        holding: &Path,
    ) -> Result<(Findings, Report)> {
        self.github
            .download(at, archive, self.limits.packed)
            .await?;
        let (archive, holding) = (archive.to_path_buf(), holding.to_path_buf());
        let (commit, folder, repo) = (at.commit.clone(), at.folder.clone(), at.repo.clone());
        let limits = self.limits.clone();
        tokio::task::spawn_blocking(move || {
            std::fs::create_dir(&holding)?;
            let unpacked = unpack(&archive, &commit, &folder, &holding, &limits)?;
            let findings = find(&holding, &repo);
            let report = check(&holding, &commit, &unpacked, &findings);
            Ok((findings, report))
        })
        .await
        .map_err(joined)?
    }

    /// Asks the model for a note on the offer's files. It changes nothing in the offer.
    pub async fn review(&self, offer_id: &str, model: &str) -> Result<ReviewNote> {
        let offer = self.get(offer_id)?;
        Ok(ask_model(
            &self.once,
            offer_id,
            model,
            &offer.holding,
            &offer.report,
            &offer.findings,
        )
        .await)
    }

    /// Cancels the model's note for the offer, if it is being asked for.
    pub fn review_cancel(&self, offer_id: &str) {
        self.once.cancel(offer_id);
    }

    /// What a yes to `picks` would do. It reads the offer and nothing else; a pick that is not
    /// part of the offer is left out.
    pub fn question(&self, offer_id: &str, picks: &[Pick]) -> Result<AddQuestion> {
        let offer = self.get(offer_id)?;
        Ok(question::build(&offer, picks))
    }

    /// Adds the picks. The offer is taken out first, so a second add of it finds nothing. The
    /// answer must name the offer's commit and report hash, in full, and no block may stand. A
    /// pick that cannot be added is named in `not_added` and the others go on. After anything
    /// was added the offer and its holding folder are gone; otherwise the offer is kept.
    pub async fn add(&self, offer_id: &str, picks: &[Pick], answer: &Answer) -> Result<Added> {
        let offer = self
            .take(offer_id)
            .ok_or_else(|| Error::NotFound(AGAIN.into()))?;
        let outcome = self.add_taken(&offer, picks, answer).await;
        match outcome {
            Ok(added) if !added.items.is_empty() => {
                let _ = tokio::fs::remove_dir_all(&offer.holding).await;
                Ok(added)
            }
            other => {
                self.hold(offer);
                other
            }
        }
    }

    async fn add_taken(&self, offer: &Offer, picks: &[Pick], answer: &Answer) -> Result<Added> {
        if answer.commit != offer.commit || answer.report_hash != offer.report.hash {
            return Err(Error::Conflict(
                "What was shown is not what this link holds now. Read the link again.".into(),
            ));
        }
        if let Some(block) = offer.report.blocks.first() {
            let place = if block.path.is_empty() || block.path == "." {
                String::new()
            } else {
                format!(" at {}", block.path)
            };
            let why = if block.excerpt.is_empty() {
                String::new()
            } else {
                format!(": {}", block.excerpt)
            };
            return Err(Error::Invalid(format!(
                "This cannot be added ({}{place}{why}).",
                block.rule
            )));
        }
        if picks.is_empty() {
            return Err(Error::Invalid("Pick something to add.".into()));
        }

        let mut not_added: Vec<(String, String)> = Vec::new();
        let mut wanted: Vec<(&Pick, &Found)> = Vec::new();
        for pick in picks {
            match offer.findings.found.iter().find(|f| f.key == pick.key) {
                Some(found) => wanted.push((pick, found)),
                None => not_added.push((pick.name.clone(), NOT_READ.into())),
            }
        }
        if wanted.is_empty() {
            return Ok(Added {
                items: Vec::new(),
                not_added,
                sends: Vec::new(),
            });
        }

        // From before the copy is looked for until the rows are written, so that a removal
        // cannot delete the copy this add is about to rely on.
        let _copies = self.library.fetched_copies.lock().await;
        let name = copy_name(&offer.owner, &offer.repo, &offer.commit, &offer.folder);
        let copy_dir = self.fetched.join(name);
        // The one spelling of the copy's folder: every row holds this string.
        let copy_path = copy_dir.to_string_lossy().into_owned();
        let made = self.ensure_copy(&offer.holding, &copy_dir).await?;

        let mut items = Vec::new();
        for (pick, found) in wanted {
            match self
                .add_one(offer, pick, found, &copy_dir, &copy_path)
                .await
            {
                Ok(item) => items.push(item),
                Err(e) => not_added.push((
                    pick.name.clone(),
                    self.reason(
                        e,
                        &[
                            (&copy_dir, "the copy"),
                            (&offer.holding, "the holding folder"),
                        ],
                    ),
                )),
            }
        }
        if items.is_empty() && made {
            // Only a copy this call made is taken back; a copy that was there is left alone.
            let _ = tokio::fs::remove_dir_all(&copy_dir).await;
        }
        let sends = self.sends_of(&items).await;
        Ok(Added {
            items,
            not_added,
            sends,
        })
    }

    /// Makes the copy of `holding` at `copy_dir` unless a folder is there already, which is
    /// used as it is. True when this call made it.
    async fn ensure_copy(&self, holding: &Path, copy_dir: &Path) -> Result<bool> {
        let (holding, copy_dir) = (holding.to_path_buf(), copy_dir.to_path_buf());
        let tmp = self.fetched.join(format!(".tmp-{}", new_id()));
        tokio::task::spawn_blocking(move || {
            if std::fs::symlink_metadata(&copy_dir).is_ok() {
                return Ok(false);
            }
            if let Err(e) = copy::make_copy(&holding, &tmp) {
                remove_entry(&tmp);
                return Err(e);
            }
            match std::fs::rename(&tmp, &copy_dir) {
                Ok(()) => Ok(true),
                // Another process made it in the meantime: its copy is the one.
                Err(_) if copy_dir.exists() => {
                    remove_entry(&tmp);
                    Ok(false)
                }
                Err(_) => {
                    remove_entry(&tmp);
                    Err(Error::Other("Sage could not put the copy in place.".into()))
                }
            }
        })
        .await
        .map_err(joined)?
    }

    /// Adds one pick from the copy and records where it came from.
    async fn add_one(
        &self,
        offer: &Offer,
        pick: &Pick,
        found: &Found,
        copy_dir: &Path,
        copy_path: &str,
    ) -> Result<LibraryItem> {
        let config = match found.kind {
            FoundKind::Plugin => {
                let dir = found
                    .folder
                    .split('/')
                    .filter(|part| !part.is_empty())
                    .fold(copy_dir.to_path_buf(), |dir, part| dir.join(part));
                let (read, copy_text) = (dir.clone(), copy_path.to_string());
                let outside = tokio::task::spawn_blocking(move || {
                    read_plugin(&read).is_ok_and(|info| {
                        info.servers
                            .iter()
                            .any(|s| copy::points_outside(&s.config, &copy_text))
                    })
                })
                .await
                .map_err(joined)?;
                if outside {
                    return Err(Error::Invalid(OUTSIDE.into()));
                }
                // Whatever its files say: no hooks, and not one of the installed plugins.
                LibraryConfig::Plugin(PluginConfig {
                    path: dir.to_string_lossy().into_owned(),
                    installed_id: None,
                    run_hooks: false,
                })
            }
            FoundKind::Server => {
                let (holding, key, copy) = (
                    offer.holding.clone(),
                    found.key.clone(),
                    copy_dir.to_path_buf(),
                );
                let config: McpServerConfig =
                    tokio::task::spawn_blocking(move || server_config(&holding, &key, &copy))
                        .await
                        .map_err(joined)??;
                if copy::points_outside(&config, copy_path) {
                    return Err(Error::Invalid(OUTSIDE.into()));
                }
                LibraryConfig::McpServer(config)
            }
        };
        // The Library's own add: its name rule, its literal secrets moved into Personal, a
        // plugin's servers made items of their own, and a server left unchecked.
        let item = self.library.add(&pick.name, config, None).await?;
        let row = ItemSource {
            item_id: item.id.clone(),
            source: offer.source.clone(),
            item_key: found.key.clone(),
            commit: offer.commit.clone(),
            folder: offer.folder.clone(),
            ref_name: offer.ref_name.clone(),
            copy_path: copy_path.to_string(),
            report: serde_json::to_string(&offer.report)?,
            added_at: now(),
        };
        if let Err(e) = self.store.put_library_source(&row).await {
            // An item that does not say where it came from would leave its copy unowned.
            let _ = self.library.forget_added(&item.id).await;
            return Err(e);
        }
        Ok(item)
    }

    /// What the added http servers read and where they send it: the servers themselves, and
    /// the servers of an added plugin.
    async fn sends_of(&self, items: &[LibraryItem]) -> Vec<Send> {
        let mut servers: Vec<LibraryItem> = Vec::new();
        for item in items {
            match &item.config {
                LibraryConfig::McpServer(_) => servers.push(item.clone()),
                LibraryConfig::Plugin(_) => {
                    if let Ok(owned) = self.store.owned_library_items(&item.id).await {
                        servers.extend(owned);
                    }
                }
                _ => {}
            }
        }
        servers
            .iter()
            .filter_map(|s| match &s.config {
                LibraryConfig::McpServer(config) => question::send_of(&s.name, config),
                _ => None,
            })
            .collect()
    }

    /// The text of `e` for a person, with the folders of this machine named by `places`
    /// (and the fetched folder) replaced by words.
    fn reason(&self, e: Error, places: &[(&Path, &str)]) -> String {
        let mut text = match e {
            Error::Invalid(m)
            | Error::Conflict(m)
            | Error::NotFound(m)
            | Error::Other(m)
            | Error::NotAllowed(m) => m,
            other => other.to_string(),
        };
        let fetched = (self.fetched.as_path(), "the fetched folder");
        for (path, label) in places.iter().copied().chain(std::iter::once(fetched)) {
            let own = path.to_string_lossy().into_owned();
            // As written, with `/`, and as a `{:?}` shows it (`\\` doubled).
            for spelling in [
                own.clone(),
                own.replace('\\', "/"),
                own.replace('\\', "\\\\"),
            ] {
                if !spelling.is_empty() {
                    text = text.replace(&spelling, label);
                }
            }
        }
        text
    }

    /// Drops the offer and its holding folder.
    pub fn discard(&self, offer_id: &str) {
        if let Some(offer) = self.take(offer_id) {
            remove_entry(&offer.holding);
        }
    }

    /// At start: deletes what an earlier run left in the fetched folder, which is every entry
    /// named `.incoming-*` (holding folders and their archives) and `.tmp-*` (copies that were
    /// being made), and nothing else. A clean copy is never touched, and neither is anything a
    /// link leads to.
    pub fn sweep(&self) {
        let Ok(read) = std::fs::read_dir(&self.fetched) else {
            return;
        };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(".incoming-") || name.starts_with(".tmp-") {
                remove_entry(&entry.path());
            }
        }
    }
}
