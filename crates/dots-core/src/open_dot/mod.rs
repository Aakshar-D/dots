//! Open Dot, the voice assistant: its quick matcher, its reply reader, the picture of now, the
//! prompt, its thinking through the CLI, acting on checked records, and the mind that runs one
//! spoken turn.
//!
//! The mind holds what waits on the person between turns: a confirmation, a question with
//! options, or the setup of a new dot. Approving, denying, running, creating, and sending or
//! answering where the person did not name the target, happen only after the person says yes
//! (or clicks Yes) to a question Dots built from the record. Nothing the model writes can pass
//! one: a model's own question is answered back to the model, never to a deed.
//!
//! Nothing heard, said or pictured is logged; only timings and the kind of step.

pub mod act;
pub mod desk;
pub mod documents;
pub mod memory;
pub mod picture;
pub mod prompt;
pub mod quick;
pub mod reply;
mod status;
pub mod think;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::engine::claude::once::OnceFailure;
use crate::schedule::{Rule, Schedule};
use crate::setup::{SetupAnswer, SetupProposal, SetupRequest, SetupRound};
use crate::{Error, Runtime};
use act::{
    needs_confirmation, outcome, plain_error, plan, AskFor, Deed, OpenTarget, Outcome, Step,
    DOT_GONE, HANDLED,
};
use picture::{Picture, View, NAME_BYTES};
use prompt::{prompt_with, Turn, INSTRUCTIONS};
use quick::{
    asks_for_a_deed, common_word, firm_for_another, firm_yes, quick, status_ask, unclear_yes,
    words_of, ConfirmKind, Quick, StatusAsk,
};
use reply::{read_reply, HeldWords, SpeechGate, Wish};
use think::{cap_hit, Thinker};

/// What the mind tells the stage, in order.
///
/// One turn (one `hear` or `pick`) sends, in this order, each only when it applies:
///
/// 1. `Cleared` (a step that waited was dropped: the idle period passed, it went stale, the
///    view moved to another account or workspace, or this turn answers or drops it);
/// 2. `Thinking` (a model request or a setup round starts);
/// 3. `Filler` (at most once, before any `Say`, when nothing was said by `FILLER_AFTER`);
/// 4. `Say` deltas, interleaved with `Card` and `Open` as the step needs them (a confirmation
///    sends its `Card` and, when the target is on screen, its `Open` before its `Ask`; a dot
///    created sends `Open` after its words);
/// 5. `Ask` (at most one: the question that now waits);
/// 6. `SayEnd`, exactly once, last. It is sent also when the turn fails or its thinker panics
///    (`Rest`). Nothing of the turn is sent after it.
///
/// `Step` comes anywhere before `SayEnd`, any number of times: a few plain words on what the
/// mind is about to do ("Looking at your workspace", "Opening the Inbox"), for the stage to
/// show. It is never spoken, and it names only what a question or an outcome says aloud: a
/// sol's cleaned name, a screen, an app, a note's title, a site; never a command, a tool's
/// target or a message's words. A step for a deed is sent only once the deed is sure to be
/// tried: after the checks that can still drop it. A `Step` with no text says the step under
/// way is over: it is sent when the first words of the turn are streamed, when a deed was
/// carried out (before its `Did`) and before `SayEnd`, each only while a step is under way.
///
/// A question about the sols that Sage answers itself (`quick::status_ask`) sends the step
/// "Looking at your workspace", as a model turn does, then its `Say` and `SayEnd`, with no
/// `Thinking`: no model is asked. "Catch me up" is one of them; when a sol's run ended since
/// the person last spoke, a `Card` listing those sols comes between its `Say` and `SayEnd`.
///
/// A turn ended by a newer turn, `lapse` or `reset` before its end sends nothing more, so it
/// has no `SayEnd`; the newer turn's events follow. A deed already carried out is the one
/// exception: its outcome and `SayEnd` are always sent, and a newer turn begins only after
/// them. A click on an option that is not offered, or a second yes or click for a step a yes
/// already took, is no turn and sends nothing (no `SayEnd` either); like a newer turn, it ends
/// an older turn still in flight, which then sends nothing more.
///
/// `Did` is sent once right after a deed (approve, deny, run, send, answer, create) was
/// carried out, before the `Say` of its outcome, whether or not the turn is still the
/// current one. It carries the outcome sentence, also said through `Say`: a stage that
/// dropped the turn (a newer one began) still tells the person what was done.
///
/// `Handed` follows the `Did` of a deed that gave a sol a run (send, run), whatever became of
/// the turn: the run goes on either way.
// Sent once each, by value: not boxed, so the stage matches on it plainly.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MindEvent {
    Thinking,
    /// "One moment." once, when nothing was said within `FILLER_AFTER`.
    Filler {
        text: String,
    },
    Say {
        delta: String,
    },
    SayEnd {
        then: Then,
    },
    /// Spoken by the app; the options are shown.
    Ask {
        question: String,
        options: Vec<String>,
    },
    Card {
        card: Card,
    },
    Open {
        target: OpenTarget,
    },
    /// The step that waited was dropped: the stage clears its options and card.
    Cleared,
    /// A deed was carried out; `said` is its outcome sentence (also said through `Say`).
    Did {
        said: String,
    },
    /// What the mind is doing now, in a few words, to show and never to say. No text: the
    /// step under way is over.
    Step {
        text: String,
    },
    /// A deed gave a sol the run `run_id` for the person (a message sent, a sol run now): the
    /// app says aloud when it ends. Never shown or said itself.
    Handed {
        run_id: String,
    },
}

/// What the stage does after a turn's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Then {
    /// Stop listening.
    #[default]
    Rest,
    /// Listen a little while for a follow-up.
    FollowUp,
    /// Listen for the answer to the question asked.
    Ask,
}

/// A question the mind asks of its own accord (`Mind::offer`): what the app says and shows.
/// The step it is about waits in the mind already.
#[derive(Debug, Clone, PartialEq)]
pub struct Offer {
    pub question: String,
    pub options: Vec<String>,
    pub card: Card,
}

/// What the stage shows beside the words.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Card {
    Proposal { proposal: SetupProposal },
    Confirm { deed: Deed },
    List { title: String, lines: Vec<String> },
}

/// The steps shown while a turn is worked on (`MindEvent::Step`).
const STEP_LOOKING: &str = "Looking at your workspace";
const STEP_THINKING: &str = "Thinking it over";
const STEP_NEEDS: &str = "Checking what needs you";
const STEP_SETUP: &str = "Working out the new sol";
const STEP_REMEMBER: &str = "Saving that to memory";
const STEP_READING: &str = "Reading what you attached";

/// Turns and what waits are forgotten after this long without a turn.
pub const IDLE_FORGET: Duration = Duration::from_secs(600);
/// The furthest back "catch me up" tells: what happened before it is not news any more.
const CATCH_UP_REACH: chrono::Duration = chrono::Duration::hours(24);
/// A step that waits on the person is dropped this long after it was asked: silence is no,
/// whether or not the app calls `lapse`.
pub const PENDING_LIMIT: Duration = Duration::from_secs(60);
/// How many times "say that again" starts a step's asking time again.
const MAX_RENEWS: u8 = 2;
/// The longest a step waits in all, in pending limits, however often its time was renewed.
const MAX_WAITS: u32 = 3;
/// "One moment." is said when nothing was said this long after the request started.
pub const FILLER_AFTER: Duration = Duration::from_millis(1500);
/// Most turns kept, and the longest record of what was said in one.
const KEPT_TURNS: usize = 12;
const SAID_BYTES: usize = 800;
/// Most lines of what a command printed that are shown, and the longest of them.
const OUTPUT_LINES: usize = 12;
const OUTPUT_LINE_BYTES: usize = 200;

const FILLER: &str = "One moment.";
const OKAY: &str = "Okay.";
const WONT: &str = "Okay, I won't.";
const NOT_SENT: &str = "Okay, not sent.";
const NOT_CREATED: &str = "Okay, not created.";
const NOTHING_WAITING: &str = "There's nothing waiting on a yes or no.";
const CLEAR_YES: &str = "I need a clear yes for that. Say yes, or no.";
/// Said once when a plain yes answers a question Sage asked of its own accord. It ends in a
/// no, never in the word that passes the step: a microphone that opens on its last words
/// approves nothing.
const SAY_APPROVE: &str = "For this one I need the word approve. Say approve, or no.";
/// How a question Sage asks of its own accord ends, in place of "Approve this request?": it
/// names the one word that passes it. Its last words pass no step.
const OFFER_ASK: &str = "Say approve to allow it, or no to leave it.";
const NOTHING_SAID: &str = "I haven't said anything yet.";
const NO_CLI: &str =
    "I can't think right now: the Claude CLI isn't set up. Open Settings to fix it.";
const TIMED_OUT: &str = "That took too long. Try again.";
const FAILED: &str = "Something went wrong reaching Claude.";
const WENT_WRONG: &str = "Something went wrong. Try again.";
const DIDNT_CATCH: &str = "I didn't catch what to do with that. Say it another way?";
const SETTING_UP: &str = "Let me set that up.";
const SETUP_FAILED: &str = "Setup could not finish.";
const NEEDS_TITLE: &str = "What needs you";

fn yes_no() -> Vec<String> {
    vec!["Yes".into(), "No".into()]
}

/// One spoken turn in, events out. See the module documentation.
pub struct Mind {
    thinker: Arc<dyn Thinker>,
    /// What carries out a task on the computer itself; the app's, once it has set it.
    desk: Mutex<Arc<dyn desk::Desk>>,
    /// What was learned about the person in earlier conversations.
    memory: Arc<memory::Memory>,
    state: Mutex<State>,
    /// `FILLER_AFTER`; shorter in tests.
    filler_after: Duration,
    /// `IDLE_FORGET`; shorter in tests.
    idle_forget: Duration,
    /// `PENDING_LIMIT`; shorter in tests.
    pending_limit: Duration,
    /// Held while a deed is checked, carried out and its outcome said: a newer turn waits for
    /// it before it begins, so a deed that started is never cut off, and its words never land
    /// after a newer turn's. A turn answering a step that waits holds it from its start.
    deeds: tokio::sync::Mutex<()>,
}

/// What a turn holds while it may carry out a deed (`Mind::deeds`).
type Gate<'a> = tokio::sync::MutexGuard<'a, ()>;

#[derive(Default)]
struct State {
    /// The model the last request went to: the next one is got ready on it (`warm`).
    model: Option<String>,
    turns: Vec<Turn>,
    pending: Option<Pending>,
    /// The words of the last reply, for "say that again", and how it ended.
    last_said: String,
    last_then: Then,
    /// Questions read aloud in the last turn.
    read_aloud: Vec<String>,
    last_heard: Option<Instant>,
    /// The turn running now; a newer one makes an older one's events go nowhere.
    turn: u64,
    /// How many times `lapse` or `reset` dropped what was in flight: a turn that arrived
    /// before one and waited for a deed meanwhile does not begin.
    drops: u64,
    cancel: Option<CancellationToken>,
    /// How many steps that waited were taken by a yes, and whether one's deed is being done:
    /// a second yes for the same step is that same answer, and does nothing.
    decided: u64,
    deciding: bool,
    /// The kind of the step last taken by a yes: the words that are "that same answer".
    decided_kind: Option<ConfirmKind>,
    /// How many inputs the stage took (`input_arrived`): a turn in flight when a newer one
    /// came is not shown there any more, so it installs no step.
    inputs: u64,
    /// The sol the last turn told about, when Sage answered it itself (`Mind::tell`): the
    /// "it" of the next turn's "what did it say". Any other turn ends it.
    spoke_of: Option<String>,
    /// A conversation is under way: a turn began and nothing was forgotten since. The turn
    /// that finds it off is the first of a conversation (`Mind::begin`).
    talking: bool,
    /// The documents the person attached in this conversation (`Mind::attach`): told to the
    /// model with every request until the conversation is forgotten.
    documents: Vec<documents::Attached>,
    /// Documents were attached since the last request: the next one shows that it reads them.
    attached: bool,
}

impl State {
    /// Forgets turns, replies and what waits; returns whether a step that waited was dropped.
    /// The conversation is over: the next turn begins another.
    fn forget(&mut self) -> bool {
        self.turns.clear();
        self.documents.clear();
        self.attached = false;
        self.spoke_of = None;
        self.talking = false;
        self.last_said.clear();
        self.last_then = Then::Rest;
        self.read_aloud.clear();
        self.pending.take().is_some()
    }
}

/// A step that waits on the person, with the account and workspace it was made in.
#[derive(Debug, Clone)]
struct Pending {
    kind: Waiting,
    account: String,
    workspace: String,
    /// When it was asked; it is dropped after `PENDING_LIMIT`.
    asked_at: Instant,
    /// When it was first asked. Renewals ("say that again", the one unclear-yes retry) move
    /// `asked_at`, never this: the step is dropped `MAX_WAITS` limits after it, whatever was
    /// renewed.
    first_asked: Instant,
    /// An unclear yes ("okay", "sure") was heard once and the person was asked for a clear one.
    retried: bool,
    /// How many times "say that again" renewed `asked_at` (at most `MAX_RENEWS`).
    repeats: u8,
    /// The words said in the turn that asked it, before its question: "say that again" says
    /// these and the question, never an older reply.
    words: String,
    /// Sage asked it of its own accord (`Mind::await_offer`), with nobody having woken it. A
    /// plain yes may then have been said to someone else, so only the step's own word
    /// ("approve") or a click passes it.
    unprompted: bool,
}

/// How the person answered a step Dots asked a yes on.
#[derive(Debug, PartialEq)]
enum Answer {
    Yes,
    No,
    /// "Okay", "sure", "right": asked once more for a clear yes.
    Unclear,
    /// A second unclear yes: dropped.
    GiveUp,
    /// Anything else: dropped, and the words are a new turn.
    Other,
}

#[derive(Debug, Clone)]
enum Waiting {
    /// A deed Dots asked about; it runs only on yes.
    Confirm { deed: Deed, question: String },
    /// A question with options (or an open one, from the model).
    Ask {
        question: String,
        options: Vec<String>,
        then: AskFor,
        /// For `AskFor::Dot`: the ids of the dots offered, in order.
        dot_ids: Vec<String>,
    },
    /// A setup agent's question, one of a round.
    SetupQuestion {
        id: String,
        description: String,
        rounds: Vec<SetupRound>,
        questions: Vec<String>,
        answers: Vec<String>,
    },
    /// A proposed dot: "Create this dot?".
    Create {
        proposal: SetupProposal,
        question: String,
    },
}

impl Waiting {
    /// The question being asked and its options.
    fn asked(&self) -> (String, Vec<String>) {
        match self {
            Waiting::Confirm { question, .. } | Waiting::Create { question, .. } => {
                (question.clone(), yes_no())
            }
            Waiting::Ask {
                question, options, ..
            } => (question.clone(), options.clone()),
            Waiting::SetupQuestion {
                questions, answers, ..
            } => (
                questions.get(answers.len()).cloned().unwrap_or_default(),
                Vec::new(),
            ),
        }
    }

    /// What a yes to this step would do, when a deed waits on it: a confirmation, a proposed
    /// dot, or an answer read back. The kind picks the words that pass it (`firm_yes`).
    fn confirm_kind(&self) -> Option<ConfirmKind> {
        match self {
            Waiting::Confirm { deed, .. } => Some(match deed {
                Deed::Approve { .. } => ConfirmKind::Approve,
                Deed::Deny { .. } => ConfirmKind::Deny,
                Deed::Run { .. } => ConfirmKind::Run,
                Deed::Send { .. } => ConfirmKind::Send,
                Deed::Answer { .. } => ConfirmKind::Answer,
                Deed::Command { .. } => ConfirmKind::Command,
            }),
            Waiting::Create { .. } => Some(ConfirmKind::Create),
            Waiting::Ask {
                then: AskFor::AnswerCheck { .. },
                ..
            } => Some(ConfirmKind::Answer),
            Waiting::Ask { .. } | Waiting::SetupQuestion { .. } => None,
        }
    }

    fn setup_id(&self) -> Option<&str> {
        match self {
            Waiting::SetupQuestion { id, .. } => Some(id),
            _ => None,
        }
    }
}

/// What came in: words, or a click on an option.
enum Input<'a> {
    Heard(&'a str),
    Pick(usize),
}

/// One turn's output: events go out only while the turn is the current one.
struct Out<'a> {
    mind: &'a Mind,
    tx: &'a mpsc::UnboundedSender<MindEvent>,
    turn: u64,
    /// Everything said this turn, questions included: the turn's record.
    said: Mutex<String>,
    /// The words said this turn, for "say that again".
    words: Mutex<String>,
    spoke: AtomicBool,
    /// Questions read aloud this turn, and in the turn before (only that one: a turn that
    /// leaves no record, such as "stop", ends what the turn before read).
    read_aloud: Mutex<Vec<String>>,
    read_before: Vec<String>,
    /// A deed was carried out: its outcome is said even if the turn was ended meanwhile.
    done: AtomicBool,
    /// `SayEnd` was sent (or the turn was ended without one): nothing more goes out.
    ended: AtomicBool,
    /// The idle forget dropped a step that waited as this turn began.
    forgot: bool,
    /// `State::inputs` when this turn's call was first polled.
    inputs: u64,
    /// A `Step` was sent and not yet said to be over.
    stepping: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Every turn ends with one `SayEnd`, also when it returns early or its thinker panics.
impl Drop for Out<'_> {
    fn drop(&mut self) {
        self.end(Then::Rest);
    }
}

impl<'a> Out<'a> {
    fn live(&self) -> bool {
        lock(&self.mind.state).turn == self.turn
    }

    /// Whether a deed may still be carried out: the turn is the current one and not cancelled.
    fn may_act(&self, cancel: &CancellationToken) -> bool {
        self.live() && !cancel.is_cancelled()
    }

    /// From now on, the turn's events go out whatever ends it: a deed was carried out. The
    /// deed gate keeps any newer turn from beginning until they are out.
    /// `Did` goes out at once, whether or not the turn is still the current one.
    fn deed_done(&self, said: &str) {
        self.step_over();
        self.done.store(true, Ordering::SeqCst);
        if !self.ended.load(Ordering::SeqCst) {
            let _ = self.tx.send(MindEvent::Did {
                said: said.trim().to_string(),
            });
        }
    }

    /// The deed gave a sol a run for the person: the app is told, whatever became of the turn,
    /// so it can say when the run ends.
    fn handed(&self, done: &Outcome) {
        if let Some(run_id) = &done.run {
            let _ = self.tx.send(MindEvent::Handed {
                run_id: run_id.clone(),
            });
        }
    }

    /// Sends while the turn is the current one (or its deed is done). The check and the send
    /// are made under the state lock, so a newer turn's first event cannot come before this.
    fn send(&self, event: MindEvent) {
        if self.ended.load(Ordering::SeqCst) {
            return;
        }
        let s = lock(&self.mind.state);
        if s.turn == self.turn || self.done.load(Ordering::SeqCst) {
            let _ = self.tx.send(event);
        }
    }

    /// Streamed words, as they come, without markdown marks (`*`, backticks, `#`): they are
    /// never said.
    fn stream(&self, delta: &str) {
        let delta: String = delta
            .chars()
            .filter(|c| !matches!(c, '*' | '`' | '#'))
            .collect();
        if delta.is_empty() {
            return;
        }
        let delta = delta.as_str();
        lock(&self.said).push_str(delta);
        lock(&self.words).push_str(delta);
        // The first words: what was done to get to them is over.
        if !self.spoke.swap(true, Ordering::SeqCst) {
            self.step_over();
        }
        self.send(MindEvent::Say {
            delta: delta.to_string(),
        });
    }

    /// Whether the last sentence said this turn already says `sentence`: it holds every word
    /// of it that carries meaning, letter case and punctuation aside. "Opening your inbox."
    /// says "Opening the Inbox."; "Sure thing." does not.
    fn just_said(&self, sentence: &str) -> bool {
        /// The words that carry meaning: no articles or possessives, no single letters (the
        /// "s" of "Research's").
        fn words(s: &str) -> Vec<String> {
            s.split(|c: char| !c.is_alphanumeric())
                .map(str::to_lowercase)
                .filter(|w| {
                    w.chars().count() > 1
                        && !matches!(w.as_str(), "the" | "an" | "your" | "my" | "its")
                })
                .collect()
        }
        let said = lock(&self.words);
        let last = said
            .trim_end()
            .trim_end_matches(['.', '!', '?'])
            .rsplit(['.', '!', '?'])
            .next()
            .unwrap_or_default();
        let (last, wanted) = (words(last), words(sentence));
        !wanted.is_empty() && wanted.iter().all(|w| last.contains(w))
    }

    /// A sentence of Dots, after what was said before it.
    fn say(&self, sentence: &str) {
        let sentence = sentence.trim();
        if sentence.is_empty() {
            return;
        }
        let gap = {
            let words = lock(&self.words);
            !words.is_empty() && !words.ends_with(char::is_whitespace)
        };
        self.stream(&if gap {
            format!(" {sentence}")
        } else {
            sentence.to_string()
        });
    }

    /// What the mind is doing now, for the stage to show: a few words with no full stop.
    fn step(&self, text: &str) {
        let text = text.trim().trim_end_matches('.');
        if !text.is_empty() {
            self.stepping.store(true, Ordering::SeqCst);
            self.send(MindEvent::Step { text: text.into() });
        }
    }

    /// The step under way, if any, is over: the stage stops showing it as going on.
    fn step_over(&self) {
        if self.stepping.swap(false, Ordering::SeqCst) {
            self.send(MindEvent::Step {
                text: String::new(),
            });
        }
    }

    fn ask(&self, question: &str, options: Vec<String>) {
        {
            let mut said = lock(&self.said);
            if !said.is_empty() && !said.ends_with(char::is_whitespace) {
                said.push(' ');
            }
            said.push_str(question);
        }
        self.send(MindEvent::Ask {
            question: question.to_string(),
            options,
        });
    }

    /// Ends the turn: `SayEnd` once, and nothing after it.
    fn end(&self, then: Then) {
        self.step_over();
        self.send(MindEvent::SayEnd { then });
        self.ended.store(true, Ordering::SeqCst);
    }

    fn spoke(&self) -> bool {
        self.spoke.load(Ordering::SeqCst)
    }
}

impl Mind {
    pub fn new(thinker: Arc<dyn Thinker>) -> Mind {
        Mind {
            thinker,
            desk: Mutex::new(desk::no_desk()),
            memory: Arc::new(memory::Memory::passing()),
            state: Mutex::new(State::default()),
            filler_after: FILLER_AFTER,
            idle_forget: IDLE_FORGET,
            pending_limit: PENDING_LIMIT,
            deeds: tokio::sync::Mutex::new(()),
        }
    }

    /// This mind, keeping what it learns about the person in `path`.
    pub fn remembering(mut self, path: std::path::PathBuf) -> Mind {
        self.memory = Arc::new(memory::Memory::kept_in(path));
        self
    }

    /// What was learned about the person: Settings shows it and changes it.
    pub fn memory(&self) -> &memory::Memory {
        &self.memory
    }

    /// What carries out notes, sites and apps on the computer from now on.
    pub fn set_desk(&self, desk: Arc<dyn desk::Desk>) {
        *lock(&self.desk) = desk;
    }

    /// The person attached `new` to the message they are about to send: the documents are told
    /// to the model from the next request on, for as long as the conversation lasts. Only the
    /// newest `documents::MAX_DOCUMENTS` are kept.
    pub fn attach(&self, new: Vec<documents::Attached>) {
        if new.is_empty() {
            return;
        }
        let mut s = lock(&self.state);
        documents::attach(&mut s.documents, new);
        s.attached = true;
    }

    /// How many documents the conversation holds.
    pub fn attached(&self) -> usize {
        lock(&self.state).documents.len()
    }

    /// One spoken turn. Events go to `out` in the order `MindEvent` describes; returns when the
    /// turn is over. A newer `hear` or `pick` ends this one: its remaining events are not sent.
    /// Nothing fails here: a failure is said as a sentence.
    pub async fn hear(
        &self,
        rt: &Runtime,
        heard: &str,
        view: &View,
        out: &mpsc::UnboundedSender<MindEvent>,
    ) {
        self.turn(rt, Input::Heard(heard), view, out).await
    }

    /// Click or key on an option (0-based). Same effect as saying it, except on a step Dots
    /// asked a yes on: there only a click on Yes (index 0) is a yes, and on No (index 1) a no.
    pub async fn pick(
        &self,
        rt: &Runtime,
        index: usize,
        view: &View,
        out: &mpsc::UnboundedSender<MindEvent>,
    ) {
        self.turn(rt, Input::Pick(index), view, out).await
    }

    /// The asking time ran out or the stage closed: the step that waits is dropped ("no"), and
    /// a turn in flight is ended, so a reply that lands later asks and installs nothing. A deed
    /// already being carried out still finishes and says its outcome.
    pub fn lapse(&self, out: &mpsc::UnboundedSender<MindEvent>) {
        let dropped = {
            let mut s = lock(&self.state);
            s.turn += 1;
            s.drops += 1;
            if let Some(c) = s.cancel.take() {
                c.cancel();
            }
            s.pending.take().is_some()
        };
        if dropped {
            let _ = out.send(MindEvent::Cleared);
        }
    }

    /// Stops a request in flight and any deed it has not begun; keeps turns and what waits.
    /// A setup round being asked is ended: its answers so far are lost, and the turn is
    /// recorded.
    ///
    /// If it lands during a yes, after the step was taken but before its deed starts, the step
    /// is gone (its `Cleared` was sent) and the deed is not done: the turn ends with nothing
    /// said. A deed already started finishes and says its outcome.
    pub fn cancel(&self) {
        if let Some(c) = &lock(&self.state).cancel {
            c.cancel();
        }
    }

    /// Forgets everything, and ends a turn in flight. Returns whether a step that waited on the
    /// person was dropped: the caller then clears its options and card, as on `Cleared`.
    pub fn reset(&self) -> bool {
        let mut s = lock(&self.state);
        let dropped = s.forget();
        s.turn += 1;
        s.drops += 1;
        if let Some(c) = s.cancel.take() {
            c.cancel();
        }
        dropped
    }

    /// The person has stopped speaking for a moment, so a request is likely to follow: the
    /// thinker gets ready for it, on the model the last request used (the first of a start
    /// goes to the default one). A sentence that is answered without the model wastes this,
    /// which costs nothing with the model.
    pub fn warm(&self) {
        let model = lock(&self.state)
            .model
            .clone()
            .unwrap_or_else(|| think::DEFAULT_MODEL.to_string());
        self.thinker.warm(INSTRUCTIONS, &model);
    }

    /// The stage took a newer input (a click, or a sentence heard) than the turns in flight.
    /// Their events are no longer shown there, so none of them installs a step: a click on the
    /// question that did show can never be applied to one nobody saw. Called with no await
    /// before it, while the stage holds the order of its inputs.
    pub fn input_arrived(&self) {
        lock(&self.state).inputs += 1;
    }

    /// Whether a step waits on the person: one asked within the pending limit. An expired one
    /// is dropped by the next turn.
    pub fn pending(&self) -> bool {
        lock(&self.state)
            .pending
            .as_ref()
            .is_some_and(|p| !self.timed_out(p))
    }

    /// The question to ask about an approval that just arrived, with nobody having spoken:
    /// what "approve it" would ask, made from the record with no model asked, ending in the
    /// one word that passes it. Nothing waits yet: `await_offer` makes the step wait, once
    /// the app is about to say the question (the spoken notice of an approval, when the
    /// person chose to be asked).
    ///
    /// `None` unless all of this holds: the approval is in this view's picture (so it is
    /// pending, not private, and of this account and workspace); what it asks can be said in
    /// full (a long or cut target, or none, is read on screen, and a yes is never asked on
    /// what was not heard); and nothing else waits on the person.
    pub async fn offer(&self, rt: &Runtime, approval_id: &str, view: &View) -> Option<Offer> {
        let picture = Picture::take(rt, view).await.ok()?;
        let line = picture.approvals.iter().find(|a| a.id == approval_id)?;
        let wish = Wish::Approve {
            a: line.handle.clone(),
        };
        let Step::Confirm {
            deed,
            question,
            on_screen: false,
        } = plan(&wish, &picture, view)
        else {
            return None;
        };
        if lock(&self.state).pending.is_some() {
            return None;
        }
        let wants = question.strip_suffix(act::APPROVE_THIS)?.trim_end();
        Some(Offer {
            question: format!("{wants} {OFFER_ASK}"),
            options: vec!["Approve".into(), "No".into()],
            card: Card::Confirm { deed },
        })
    }

    /// Makes the step of `offer` wait on the person; `false`, and nothing waits, when
    /// something else waits already. Called with no await before it, at the moment the app
    /// starts to say the question, so that no turn can find the step before then.
    ///
    /// The step is one Sage asked of its own accord: only its own word ("approve") or a
    /// click passes it, and the deed is checked as any other, against a fresh picture
    /// (`confirmed`). A conversation that ended by time is forgotten first, as the next turn
    /// would forget it, so that the answering turn does not forget the step with it.
    pub fn await_offer(&self, offer: &Offer, view: &View) -> bool {
        let Card::Confirm { deed } = &offer.card else {
            return false;
        };
        let mut s = lock(&self.state);
        if s.pending.is_some() {
            return false;
        }
        let now = Instant::now();
        if s.last_heard
            .is_some_and(|at| now.duration_since(at) > self.idle_forget)
        {
            s.forget();
        }
        s.last_heard = Some(now);
        s.pending = Some(Pending {
            kind: Waiting::Confirm {
                deed: deed.clone(),
                question: offer.question.clone(),
            },
            account: view.account.clone(),
            workspace: view.workspace.clone(),
            asked_at: now,
            first_asked: now,
            retried: false,
            repeats: 0,
            words: String::new(),
            unprompted: true,
        });
        true
    }

    /// Not answered within the pending limit, or asked first `MAX_WAITS` limits ago.
    fn timed_out(&self, p: &Pending) -> bool {
        p.asked_at.elapsed() > self.pending_limit
            || p.first_asked.elapsed() > self.pending_limit * MAX_WAITS
    }

    /// Starts a turn: forgets after the idle period, ends the turn before, and returns this
    /// turn's number, what cancels its requests (a child of the runtime's shutdown), whether
    /// forgetting dropped a step that waited, and what the turn before read aloud. `None` when
    /// `lapse` or `reset` dropped what was in flight since the turn arrived (`drops` is the
    /// count it saw then): checked under the same lock that begins it, so a dropped turn never
    /// begins.
    ///
    /// A conversation is the turns the mind holds together: it is over when they are
    /// forgotten (after the idle period, or by `reset`, which the app calls when the stage
    /// closes) and when the app ends. The first turn of the next one tells the memory so:
    /// what happened since the last turn of the conversation before is what "catch me up"
    /// tells, however many turns this conversation has had by then.
    fn begin(
        &self,
        rt: &Runtime,
        drops: u64,
    ) -> Option<(u64, CancellationToken, bool, Vec<String>)> {
        let (begun, fresh) = {
            let mut s = lock(&self.state);
            if s.drops != drops {
                return None;
            }
            let now = Instant::now();
            // The idle period ends the conversation whether or not a step waited.
            let idle = s
                .last_heard
                .is_some_and(|at| now.duration_since(at) > self.idle_forget);
            // Documents attached to the message that begins this turn are its own: they
            // stay when the conversation before it is forgotten.
            let attached = (idle && s.attached).then(|| std::mem::take(&mut s.documents));
            let forgot = idle && s.forget();
            if let Some(documents) = attached {
                s.documents = documents;
                s.attached = true;
            }
            s.last_heard = Some(now);
            let fresh = !std::mem::replace(&mut s.talking, true);
            s.turn += 1;
            if let Some(c) = s.cancel.take() {
                c.cancel();
            }
            let cancel = rt.shutdown_token().child_token();
            s.cancel = Some(cancel.clone());
            let read_before = std::mem::take(&mut s.read_aloud);
            ((s.turn, cancel, forgot, read_before), fresh)
        };
        // Written to the memory's file outside the state's lock.
        self.memory.spoke(chrono::Utc::now(), fresh);
        Some(begun)
    }

    /// Ends the turn in flight, if any, without beginning one: its remaining events go
    /// nowhere and it can no longer install a step. What waits is kept.
    fn end_in_flight(&self) {
        let mut s = lock(&self.state);
        s.turn += 1;
        if let Some(c) = s.cancel.take() {
            c.cancel();
        }
    }

    /// Whether the input is no turn at all: a click on an option that is not offered (it keeps
    /// what waits), or a second yes or click for a step a yes already took while its deed is
    /// being done or since this input arrived (`arrived`). Either ends a turn still in flight
    /// (see `turn`).
    fn no_turn(&self, input: &Input<'_>, arrived: u64, busy: bool) -> bool {
        let s = lock(&self.state);
        let options = s
            .pending
            .as_ref()
            .map(|p| p.kind.asked().1)
            .unwrap_or_default();
        let repeated = (busy || s.decided != arrived) && s.pending.is_none();
        match input {
            Input::Pick(i) => *i >= options.len(),
            Input::Heard(h) => {
                repeated
                    && (s.decided_kind.is_some_and(|k| firm_yes(h, k))
                        || quick(h, &[]) == Some(Quick::Yes))
            }
        }
    }

    async fn turn(
        &self,
        rt: &Runtime,
        input: Input<'_>,
        view: &View,
        tx: &mpsc::UnboundedSender<MindEvent>,
    ) {
        let started = std::time::Instant::now();
        let (arrived, busy, drops, inputs) = {
            let s = lock(&self.state);
            (s.decided, s.deciding, s.drops, s.inputs)
        };
        // An input that is no turn is still the newest turn at the stage, which drops the
        // events of every older one: nothing older may go on to ask or install a step that
        // nobody is shown.
        if busy && self.no_turn(&input, arrived, busy) {
            // A deed is being done and finishes. Older turns waiting for it never begin (this
            // is the first poll: no newer turn has arrived yet).
            lock(&self.state).drops += 1;
            return;
        }
        // A deed in flight finishes and says its outcome before this turn begins.
        let gate = self.deeds.lock().await;
        if self.no_turn(&input, arrived, false) {
            // No deed is in flight while the gate is held: a turn in flight is ended, as a
            // newer turn would end it.
            self.end_in_flight();
            return;
        }
        // Dropped (the stage closed or rested) while it waited: it never begins.
        let Some((turn, cancel, forgot, read_before)) = self.begin(rt, drops) else {
            return;
        };
        let o = Out {
            mind: self,
            tx,
            turn,
            said: Mutex::new(String::new()),
            words: Mutex::new(String::new()),
            spoke: AtomicBool::new(false),
            read_aloud: Mutex::new(Vec::new()),
            read_before,
            done: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            forgot,
            inputs,
            stepping: AtomicBool::new(false),
        };
        if forgot {
            o.send(MindEvent::Cleared);
        }
        let kind = self.step(rt, input, view, &o, &cancel, gate).await;
        tracing::debug!(
            ms = started.elapsed().as_millis() as u64,
            step = kind,
            "open sage turn"
        );
    }

    /// The pending step, dropped first when it is older than the pending limit, or when the
    /// view moved to another account or workspace; and whether it was dropped so.
    fn waiting(&self, view: &View, o: &Out<'_>) -> (Option<Pending>, bool) {
        let (kind, dropped) = {
            let mut s = lock(&self.state);
            let gone = s.pending.as_ref().is_some_and(|p| {
                p.account != view.account || p.workspace != view.workspace || self.timed_out(p)
            });
            if gone {
                s.pending = None;
            }
            (s.pending.clone(), gone)
        };
        if dropped {
            o.send(MindEvent::Cleared);
        }
        (kind, dropped)
    }

    /// Takes the pending step away (this turn answers it), with `Cleared`.
    fn drop_pending(&self, o: &Out<'_>) {
        if !o.live() {
            return;
        }
        if lock(&self.state).pending.take().is_some() {
            o.send(MindEvent::Cleared);
        }
    }

    /// Installs the step this turn asked, unless a newer turn or a newer input came meanwhile.
    fn set_pending(&self, o: &Out<'_>, kind: Waiting, view: &View) {
        let mut s = lock(&self.state);
        if s.turn == o.turn && s.inputs == o.inputs {
            s.pending = Some(Pending {
                kind,
                account: view.account.clone(),
                workspace: view.workspace.clone(),
                asked_at: Instant::now(),
                first_asked: Instant::now(),
                retried: false,
                repeats: 0,
                words: lock(&o.words).trim().to_string(),
                unprompted: false,
            });
        }
    }

    /// "Say that again" asked the step that waits once more: its asking time starts again, at
    /// most `MAX_RENEWS` times per step.
    fn renew(&self, o: &Out<'_>) {
        let mut s = lock(&self.state);
        if s.turn == o.turn {
            if let Some(p) = s.pending.as_mut() {
                if p.repeats < MAX_RENEWS {
                    p.repeats += 1;
                    p.asked_at = Instant::now();
                }
            }
        }
    }

    /// Marks the step that waits as asked once more for a clear yes.
    fn retry(&self, o: &Out<'_>) {
        let mut s = lock(&self.state);
        if s.turn == o.turn {
            if let Some(p) = s.pending.as_mut() {
                p.retried = true;
                p.asked_at = Instant::now();
            }
        }
    }

    /// Takes the step that waits for a yes: it is gone, and until `Deciding` is dropped a second
    /// yes is that same answer. `None` when it is gone already (lapsed or reset meanwhile).
    fn take_for_yes(&self, o: &Out<'_>, kind: ConfirmKind) -> Option<Deciding<'_>> {
        let taken = {
            let mut s = lock(&self.state);
            if s.turn != o.turn || s.pending.take().is_none() {
                return None;
            }
            s.decided += 1;
            s.deciding = true;
            s.decided_kind = Some(kind);
            Deciding(self)
        };
        o.send(MindEvent::Cleared);
        Some(taken)
    }

    /// The person said yes to a step that waited on it (already taken away), with the deed
    /// gate held: its deed is done once a fresh picture shows its record still there, and only
    /// while the turn is still live and not cancelled. Once done, its outcome is said.
    #[allow(clippy::too_many_arguments)]
    async fn yes(
        &self,
        rt: &Runtime,
        kind: Waiting,
        heard: &str,
        view: &View,
        o: &Out<'_>,
        cancel: &CancellationToken,
        _deciding: Deciding<'_>,
    ) -> &'static str {
        let may_act = || o.may_act(cancel);
        match kind {
            Waiting::Confirm { deed, .. }
            | Waiting::Ask {
                then: AskFor::AnswerCheck { deed },
                ..
            } => {
                let done = if let Deed::Command { command, .. } = &deed {
                    if !may_act() {
                        o.end(Then::Rest);
                        return "ended before the deed";
                    }
                    // Turned off since it was asked: not run.
                    if !rt.settings().await.open_dot_commands {
                        Outcome::refused(desk::COMMANDS_OFF)
                    } else {
                        o.step(&deed.doing());
                        self.run_command(o, command, cancel).await
                    }
                } else {
                    let going = || o.step(&deed.doing());
                    let Some(done) = confirmed(rt, &deed, view, &may_act, &going).await else {
                        o.end(Then::Rest);
                        return "ended before the deed";
                    };
                    done
                };
                o.deed_done(&done.said);
                o.handed(&done);
                let then = if done.done {
                    Then::FollowUp
                } else {
                    Then::Rest
                };
                self.finish(o, heard, &done.said, then);
                "confirmed"
            }
            Waiting::Create { proposal, .. } => {
                if !may_act() {
                    o.end(Then::Rest);
                    return "ended before the deed";
                }
                let named = spoken_name(&proposal.name);
                o.step(&if named.is_empty() {
                    "Creating the sol".to_string()
                } else {
                    format!("Creating {named}")
                });
                let (said, opened, then) = create(rt, proposal, view).await;
                o.deed_done(&said);
                o.say(&said);
                if let Some(target) = opened {
                    o.send(MindEvent::Open { target });
                }
                o.end(then);
                self.record(o, heard, then);
                "created"
            }
            // `confirm_kind` is `Some` only for the kinds above
            Waiting::Ask { .. } | Waiting::SetupQuestion { .. } => {
                o.end(Then::Rest);
                "nothing to do"
            }
        }
    }

    /// Runs a command the person said yes to, on the desk. What it printed is shown on a
    /// card (its first lines); what is said is that it is done, or why it is not.
    async fn run_command(&self, o: &Out<'_>, command: &str, cancel: &CancellationToken) -> Outcome {
        let desk = lock(&self.desk).clone();
        let task = desk::DeskTask::Command {
            command: command.to_string(),
        };
        // "Stop", a new sentence or closing the stage ends the turn: the command is told to
        // stop, and is waited for (it ends within a moment).
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let told = stop.clone();
        let running = tokio::task::spawn_blocking(move || desk.carry_out(&task, &told));
        tokio::pin!(running);
        let ran = tokio::select! {
            ran = &mut running => ran,
            _ = cancel.cancelled() => {
                stop.store(true, std::sync::atomic::Ordering::SeqCst);
                running.await
            }
        }
        .unwrap_or_else(|_| Err(desk::FAILED.to_string()));
        match ran {
            Ok(printed) => {
                let lines: Vec<String> = printed
                    .lines()
                    .map(|line| picture::clean(line, OUTPUT_LINE_BYTES))
                    .filter(|line| !line.is_empty())
                    .take(OUTPUT_LINES)
                    .collect();
                if !lines.is_empty() {
                    o.send(MindEvent::Card {
                        card: Card::List {
                            title: "What it printed".into(),
                            lines,
                        },
                    });
                }
                Outcome::done(desk::COMMAND_DONE.into())
            }
            Err(why) => Outcome::refused(why),
        }
    }

    /// Records the turn: what was heard and said, the reply for "say that again".
    fn record(&self, o: &Out<'_>, heard: &str, then: Then) {
        let mut s = lock(&self.state);
        if s.turn != o.turn {
            return;
        }
        let said = lock(&o.said).trim().to_string();
        let words = lock(&o.words).trim().to_string();
        s.turns.push(Turn {
            heard: heard.to_string(),
            said: picture::cut(&said, SAID_BYTES).to_string(),
        });
        let extra = s.turns.len().saturating_sub(KEPT_TURNS);
        s.turns.drain(..extra);
        if !words.is_empty() {
            s.last_said = words;
            s.last_then = then;
        }
        s.read_aloud = std::mem::take(&mut *lock(&o.read_aloud));
    }

    /// Says `sentence`, ends the turn with `then` and records it.
    fn finish(&self, o: &Out<'_>, heard: &str, sentence: &str, then: Then) {
        o.say(sentence);
        o.end(then);
        self.record(o, heard, then);
    }

    /// The turn's work; returns the kind of step, for the log.
    /// The deed gate is held from the turn's start; it is let go unless this turn says yes to
    /// a step that waited.
    async fn step(
        &self,
        rt: &Runtime,
        input: Input<'_>,
        view: &View,
        o: &Out<'_>,
        cancel: &CancellationToken,
        gate: Gate<'_>,
    ) -> &'static str {
        let (waiting, expired) = self.waiting(view, o);
        // The sol the turn before told about: "it", for this turn only.
        let spoke_of = lock(&self.state).spoke_of.take();
        let options = waiting
            .as_ref()
            .map(|w| w.kind.asked().1)
            .unwrap_or_default();
        let clicked = matches!(input, Input::Pick(_));
        let (heard, quick) = match input {
            Input::Heard(h) => (h.trim().to_string(), quick(h, &options)),
            Input::Pick(i) => match options.get(i) {
                Some(option) => (option.clone(), Some(Quick::Pick(i))),
                // A click on a step that ran out (or was asked in another account or
                // workspace, or forgotten after the idle period): it is gone, and the person
                // is told so.
                None if expired || o.forgot => {
                    o.say(NOTHING_WAITING);
                    o.end(Then::Rest);
                    return "nothing waiting";
                }
                None => {
                    o.end(Then::Rest);
                    return "no such option";
                }
            },
        };

        match quick {
            Some(Quick::Stop) | Some(Quick::Cancel) | Some(Quick::Bye) => {
                let setup = waiting
                    .as_ref()
                    .and_then(|w| w.kind.setup_id().map(str::to_string));
                if let Some(id) = setup {
                    rt.setup_cancel(&id);
                }
                {
                    let mut s = lock(&self.state);
                    if s.turn == o.turn {
                        s.pending = None;
                    }
                }
                o.send(MindEvent::Cleared);
                if quick == Some(Quick::Cancel) {
                    self.finish(o, &heard, OKAY, Then::Rest);
                    return "cancel";
                }
                // "Thank you", "goodbye", "close": what waited is dropped and the card goes, the
                // session rests and the stage closes. Nothing is said: the recogniser can make
                // "thank you" of speech in the room, and an answer to nobody would be worse
                // than a stage that closes quietly.
                o.end(Then::Rest);
                if quick == Some(Quick::Bye) {
                    return "bye";
                }
                return "stop";
            }
            Some(Quick::Repeat) => {
                // What was read aloud is read again: it still counts for the next turn.
                {
                    let mut s = lock(&self.state);
                    if s.turn == o.turn {
                        s.read_aloud = o.read_before.clone();
                    }
                }
                match &waiting {
                    // The words of the turn that asked (never an older reply), then the
                    // question.
                    Some(w) => {
                        self.renew(o);
                        o.say(&w.words);
                        let (question, options) = w.kind.asked();
                        o.ask(&question, options);
                        o.end(Then::Ask);
                    }
                    None => {
                        let (said, then) = {
                            let s = lock(&self.state);
                            (s.last_said.clone(), s.last_then)
                        };
                        o.say(if said.is_empty() { NOTHING_SAID } else { &said });
                        o.end(then);
                    }
                }
                return "repeat";
            }
            _ => {}
        }
        // Nothing was heard: what waited is dropped, and nothing is asked.
        if !clicked && words_of(&heard).is_empty() {
            self.drop_pending(o);
            o.end(Then::Rest);
            return "nothing heard";
        }

        // A step Dots asked a yes on passes only on a click on Yes or a firm spoken yes for its
        // kind ("deny" passes "Deny ...?" and is a no to "Approve ...?"; "approve" said to
        // "Deny ...?" is neither). A spoken position word ("one", "first", "last") is neither
        // yes nor no there.
        let confirming = waiting
            .as_ref()
            .and_then(|w| w.kind.confirm_kind().map(|k| (w, k)));
        if let Some((w, kind)) = confirming {
            let answer = match (clicked, quick.clone()) {
                (true, Some(Quick::Pick(0))) => Answer::Yes,
                (true, Some(Quick::Pick(_))) => Answer::No,
                // Asked with nobody having woken Sage, a plain yes may have been said to
                // someone else: only the step's own word passes, and a plain yes is asked
                // once for that word.
                (false, _) if w.unprompted && quick::own_yes(&heard, kind) => Answer::Yes,
                (false, _) if w.unprompted && firm_yes(&heard, kind) => {
                    if w.retried {
                        Answer::GiveUp
                    } else {
                        Answer::Unclear
                    }
                }
                (false, _) if firm_yes(&heard, kind) => Answer::Yes,
                (false, Some(Quick::No)) => Answer::No,
                (false, _) if firm_for_another(&heard, kind) => Answer::Other,
                (false, q) if q == Some(Quick::Yes) || unclear_yes(&heard, kind) => {
                    if w.retried {
                        Answer::GiveUp
                    } else {
                        Answer::Unclear
                    }
                }
                _ => Answer::Other,
            };
            match answer {
                Answer::Yes => {
                    let Some(deciding) = self.take_for_yes(o, kind) else {
                        o.end(Then::Rest);
                        return "gone before the yes";
                    };
                    let said = self
                        .yes(rt, w.kind.clone(), &heard, view, o, cancel, deciding)
                        .await;
                    drop(gate);
                    return said;
                }
                Answer::No | Answer::GiveUp => {
                    self.drop_pending(o);
                    let said = match (&answer, &w.kind) {
                        (Answer::GiveUp, _) => WONT,
                        (_, Waiting::Create { .. }) => NOT_CREATED,
                        (_, Waiting::Ask { .. }) => NOT_SENT,
                        _ => WONT,
                    };
                    self.finish(o, &heard, said, Then::Rest);
                    return "declined";
                }
                // Asked once more; a second unclear yes drops the step.
                Answer::Unclear => {
                    self.retry(o);
                    let again = if w.unprompted { SAY_APPROVE } else { CLEAR_YES };
                    self.finish(o, &heard, again, Then::Ask);
                    return "unclear yes";
                }
                // Anything else drops the step; the words go on as a new turn.
                Answer::Other => self.drop_pending(o),
            }
        }
        // No deed of a step that waited: a deed of this turn takes the gate again.
        drop(gate);

        // What goes to the model, and the person's own words, when it does: a click brings
        // none (the option may be the model's).
        let mut to_model = heard.clone();
        let own = Own {
            words: if clicked {
                String::new()
            } else {
                heard.clone()
            },
            dot_id: None,
        };
        // The picture a status question took, when the model answers it after all.
        let mut taken = None;
        match waiting.map(|w| w.kind) {
            // answered above
            Some(Waiting::Confirm { .. }) | Some(Waiting::Create { .. }) => {}
            Some(Waiting::Ask {
                options,
                then,
                dot_ids,
                ..
            }) => {
                let index = match quick {
                    Some(Quick::Pick(i)) => Some(i),
                    Some(Quick::Yes) => options.iter().position(|x| is_yes(x)),
                    Some(Quick::No) => options.iter().position(|x| is_no(x)),
                    _ => None,
                };
                self.drop_pending(o);
                if let Some(i) = index {
                    match then {
                        AskFor::Dot { wish, .. } => {
                            return self
                                .chosen_dot(rt, &wish, &dot_ids[i], &heard, view, o, cancel)
                                .await;
                        }
                        // answered above
                        AskFor::AnswerCheck { .. } => {}
                        // The model asked: its next turn reads the answer.
                        AskFor::Model => to_model = format!("The person chose: {}", options[i]),
                    }
                }
            }
            Some(Waiting::SetupQuestion {
                id,
                description,
                rounds,
                questions,
                mut answers,
            }) => {
                answers.push(heard.clone());
                if answers.len() < questions.len() {
                    let next = questions[answers.len()].clone();
                    self.set_pending(
                        o,
                        Waiting::SetupQuestion {
                            id,
                            description,
                            rounds,
                            questions,
                            answers,
                        },
                        view,
                    );
                    o.ask(&next, Vec::new());
                    o.end(Then::Ask);
                    self.record(o, &heard, Then::Ask);
                    return "setup question";
                }
                self.drop_pending(o);
                let mut rounds = rounds;
                rounds.push(SetupRound { questions, answers });
                o.send(MindEvent::Thinking);
                let req = SetupRequest {
                    description,
                    rounds,
                    current: None,
                    change: None,
                    skip: false,
                };
                return self.setup(rt, id, req, &heard, view, o, cancel).await;
            }
            None => {
                // "Approve it" or "deny that" with nothing asked is a request, not an answer.
                if matches!(quick, Some(Quick::Yes) | Some(Quick::No)) && !asks_for_a_deed(&heard) {
                    self.finish(o, &heard, NOTHING_WAITING, Then::Rest);
                    return "nothing waiting";
                }
                // A clear question about the sols, said with nothing waiting: Sage answers
                // it from the picture. When the picture does not settle which sol is meant,
                // the model reads the sentence, on the picture already taken.
                if let Some(ask) = status_ask(&heard).filter(|_| !clicked) {
                    match self.tell(rt, &ask, &heard, view, o, spoke_of).await {
                        Ok(kind) => return kind,
                        Err(picture) => taken = Some(picture),
                    }
                }
            }
        }
        self.think(rt, &to_model, &own, view, o, cancel, taken)
            .await
    }

    /// Answers a question about the sols from the picture, with no model: no cap is asked
    /// and no usage counted. The stage is shown the step a model turn shows for reading the
    /// workspace. `Err` when the picture does not say which one sol is meant (no close name,
    /// or several; "it" with no sol to point at), with the picture taken, for the model's
    /// turn. `spoke_of` is the sol the turn before told about.
    ///
    /// "It" stands for that sol, else for the sol on screen at the start of a conversation.
    /// Later in a conversation "it" may be anything said before, which only the model can
    /// follow.
    async fn tell(
        &self,
        rt: &Runtime,
        ask: &StatusAsk,
        heard: &str,
        view: &View,
        o: &Out<'_>,
        spoke_of: Option<String>,
    ) -> std::result::Result<&'static str, Box<Picture>> {
        o.step(STEP_LOOKING);
        let Ok(picture) = Picture::take(rt, view).await else {
            tracing::warn!("open sage could not take the picture");
            self.finish(o, heard, WENT_WRONG, Then::Rest);
            return Ok("picture failed");
        };
        let (said, about) = match ask {
            StatusAsk::Overall => (status::overall(&picture), None),
            StatusAsk::Pending => {
                o.step(STEP_NEEDS);
                return Ok(self.needs(&picture, heard, &status::waiting_runs(&picture), o));
            }
            StatusAsk::CatchUp => return Ok(self.catch_up(rt, &picture, heard, o).await),
            StatusAsk::Sol(name) | StatusAsk::Result(name) => {
                let dot = match name {
                    Some(name) => status::named(&picture, name),
                    None => {
                        let fresh = lock(&self.state).turns.is_empty();
                        spoke_of
                            .as_deref()
                            .and_then(|id| picture.dots.iter().find(|d| d.id == id))
                            .or_else(|| {
                                picture
                                    .viewing_dot
                                    .as_deref()
                                    .filter(|_| fresh)
                                    .and_then(|handle| picture.dot(handle))
                            })
                    }
                };
                let Some(dot) = dot else {
                    return Err(Box::new(picture));
                };
                let said = match ask {
                    StatusAsk::Result(_) => status::result(&picture, dot),
                    _ => status::sol(&picture, dot),
                };
                (said, Some(dot.id.clone()))
            }
        };
        self.finish(o, heard, &said, Then::FollowUp);
        let mut s = lock(&self.state);
        if s.turn == o.turn {
            s.spoke_of = about;
        }
        Ok("told")
    }

    /// The answer to "catch me up": what finished and failed since the person last spoke to
    /// Sage, what waits for them and what runs now, said and listed on a card, with no model.
    ///
    /// "Since they last spoke" is the last turn of the conversation before this one (see
    /// `begin`), kept by the memory so that it outlives the app. When that is not known, or
    /// was more than `CATCH_UP_REACH` ago, the answer covers that long and says so.
    ///
    /// Once the answer is said, the time moves to now: asked again, only what came after is
    /// told, in this conversation and in the next. It does not move for an answer that was
    /// never said (a newer turn began, or the runs could not be read).
    async fn catch_up(
        &self,
        rt: &Runtime,
        picture: &Picture,
        heard: &str,
        o: &Out<'_>,
    ) -> &'static str {
        let now = chrono::Utc::now();
        let spoke = self
            .memory
            .since()
            .filter(|at| now.signed_duration_since(*at) <= CATCH_UP_REACH);
        let from = spoke.unwrap_or(now - CATCH_UP_REACH);
        let Ok(ended) = picture::ended_since(rt, picture, from, now).await else {
            tracing::warn!("open sage could not read the runs that ended");
            self.finish(o, heard, WENT_WRONG, Then::Rest);
            return "catch up failed";
        };
        let minutes_ago = spoke.map(|at| (now - at).num_minutes().max(0) as u64);
        let told = status::catch_up(picture, &ended, minutes_ago);
        o.say(&told.said);
        if !told.lines.is_empty() {
            o.send(MindEvent::Card {
                card: Card::List {
                    title: told.title.into(),
                    lines: told.lines,
                },
            });
        }
        o.end(Then::FollowUp);
        self.record(o, heard, Then::FollowUp);
        if lock(&self.state).turn == o.turn {
            self.memory.caught_up(now);
        }
        "caught up"
    }

    /// A model turn: the caps, the picture (`taken`, when this turn took it already), the
    /// request, then the wish.
    #[allow(clippy::too_many_arguments)]
    async fn think(
        &self,
        rt: &Runtime,
        heard: &str,
        own: &Own,
        view: &View,
        o: &Out<'_>,
        cancel: &CancellationToken,
        taken: Option<Box<Picture>>,
    ) -> &'static str {
        let settings = rt.settings().await;
        if let Some(said) = capped(rt, &settings).await {
            self.finish(o, heard, &said, Then::Rest);
            return "cap";
        }
        o.send(MindEvent::Thinking);
        let picture = match taken {
            Some(picture) => *picture,
            None => {
                o.step(STEP_LOOKING);
                match Picture::take(rt, view).await {
                    Ok(p) => p,
                    Err(_) => {
                        tracing::warn!("open sage could not take the picture");
                        self.finish(o, heard, WENT_WRONG, Then::Rest);
                        return "picture failed";
                    }
                }
            }
        };
        let (turns, attached, fresh) = {
            let mut s = lock(&self.state);
            let fresh = std::mem::take(&mut s.attached);
            (s.turns.clone(), s.documents.clone(), fresh)
        };
        if fresh {
            o.step(STEP_READING);
        }
        o.step(STEP_THINKING);
        // What was learned about the person comes first, so the answer is theirs.
        let asking = format!(
            "{}{}",
            self.memory.text(),
            prompt_with(&picture, &turns, &attached, heard)
        );
        self.memory.heard(heard);
        let model = settings.open_dot_model.clone();
        lock(&self.state).model = Some(model.clone());
        let mut gate = SpeechGate::new();
        // Past 200 bytes the words wait until the reply is read: before a question Dots asks a
        // yes on, no more than that is said.
        let mut held = HeldWords::new();
        let asked = {
            let mut on_text = |delta: &str| {
                let words = gate.push(delta);
                o.stream(&held.pass(&words));
            };
            let request = self
                .thinker
                .think(INSTRUCTIONS, &asking, &model, cancel, &mut on_text);
            tokio::pin!(request);
            let filler = tokio::time::sleep(self.filler_after);
            tokio::pin!(filler);
            let mut waited = false;
            loop {
                tokio::select! {
                    asked = &mut request => break asked,
                    _ = &mut filler, if !waited => {
                        waited = true;
                        if !o.spoke() {
                            o.send(MindEvent::Filler { text: FILLER.into() });
                        }
                    }
                }
            }
        };
        let answer = match asked {
            Ok(answer) => answer,
            Err(failure) => {
                o.stream(&held.release());
                // The CLI's own text is never said, sent or logged.
                let said = match failure {
                    OnceFailure::NoCli => NO_CLI,
                    OnceFailure::TimedOut => TIMED_OUT,
                    OnceFailure::Failed(_) => FAILED,
                    OnceFailure::Cancelled => "",
                };
                self.finish(o, heard, said, Then::Rest);
                return "failed";
            }
        };
        if let Some(usage) = &answer.usage {
            if rt.store().add_open_dot_usage(&model, usage).await.is_err() {
                tracing::warn!("open sage usage could not be recorded");
            }
        }
        // What the stream held back and turned out to be speech; never the words twice.
        let rest = held.pass(&gate.finish());
        o.stream(&rest);
        let (reply, bad) = read_reply(&answer.text);
        match &reply.wish {
            Some(wish) if wish.may_ask_a_yes() => o.stream(&held.cut()),
            _ => o.stream(&held.release()),
        }
        if let Some(what) = reply.wish.as_ref().and_then(Wish::habit) {
            self.memory.asked(what);
        }
        let Some(wish) = reply.wish else {
            // A wish that could not be read is said not to be done, after any words.
            if bad {
                self.finish(o, heard, DIDNT_CATCH, Then::Rest);
                return "unreadable";
            }
            let then = if o.spoke() {
                Then::FollowUp
            } else {
                Then::Rest
            };
            o.end(then);
            self.record(o, heard, then);
            return "words";
        };
        if wish == Wish::Needs {
            o.step(STEP_NEEDS);
            return self.needs(&picture, heard, "", o);
        }
        if let Wish::ReadQuestion { q } = &wish {
            if let Some(line) = picture.question(q) {
                lock(&o.read_aloud).push(line.id.clone());
            }
        }
        let step = match plan(&wish, &picture, view) {
            // Turned off in Settings: no command is offered, and the person is told why.
            Step::Confirm {
                deed: Deed::Command { .. },
                ..
            } if !settings.open_dot_commands => Step::Say(desk::COMMANDS_OFF.into()),
            step => step,
        };
        self.act(rt, step, &picture, heard, own, view, o, cancel)
            .await
    }

    /// What needs the person: said, listed on a card, and the Inbox opened for private ones.
    /// `also` is said after the report: the runs that have not started, when "what's pending"
    /// was asked.
    fn needs(&self, picture: &Picture, heard: &str, also: &str, o: &Out<'_>) -> &'static str {
        o.say(&act::needs_report(picture));
        o.say(also);
        let mut lines: Vec<String> = picture
            .questions
            .iter()
            .map(|q| format!("{} asks: {}", spoken_name(&q.dot_name), q.text))
            .chain(picture.approvals.iter().map(|a| {
                let mut line = format!("{} wants to use {}", spoken_name(&a.dot_name), a.tool);
                if !a.target.is_empty() {
                    line.push_str(&format!(": {}", a.target));
                }
                line
            }))
            .collect();
        let more = picture.more_questions + picture.more_approvals;
        if more > 0 {
            lines.push(format!("And {more} more."));
        }
        if picture.private_approvals > 0 {
            lines.push(format!(
                "{} private, in the Inbox",
                picture.private_approvals
            ));
        }
        o.send(MindEvent::Card {
            card: Card::List {
                title: NEEDS_TITLE.into(),
                lines,
            },
        });
        if picture.private_approvals > 0 {
            o.send(MindEvent::Open {
                target: OpenTarget::Inbox,
            });
        }
        o.end(Then::FollowUp);
        self.record(o, heard, Then::FollowUp);
        "needs"
    }

    /// Carries out or asks about the planned step.
    #[allow(clippy::too_many_arguments)]
    async fn act(
        &self,
        rt: &Runtime,
        step: Step,
        picture: &Picture,
        heard: &str,
        own: &Own,
        view: &View,
        o: &Out<'_>,
        cancel: &CancellationToken,
    ) -> &'static str {
        match step {
            Step::Say(said) => {
                self.finish(o, heard, &said, Then::FollowUp);
                "say"
            }
            Step::Do(deed) => {
                if needs_confirmation(&deed) {
                    // `plan` never does this; a deed that must be confirmed never runs here.
                    self.finish(o, heard, DIDNT_CATCH, Then::Rest);
                    return "refused";
                }
                if !points_at(&deed, own, view, picture, &o.read_before) {
                    let question = check_question(&deed);
                    self.confirm(o, deed, question, false, heard, view);
                    return "confirm";
                }
                // Never after the person moved on: a newer turn or a cancel ends this one first.
                let _gate = self.deeds.lock().await;
                if !o.may_act(cancel) {
                    o.end(Then::Rest);
                    return "ended before the deed";
                }
                o.step(&deed.doing());
                let done = outcome(rt, &deed).await;
                o.deed_done(&done.said);
                o.handed(&done);
                let then = if done.done {
                    Then::FollowUp
                } else {
                    Then::Rest
                };
                self.finish(o, heard, &done.said, then);
                "do"
            }
            Step::Confirm {
                deed,
                question,
                on_screen,
            } => {
                self.confirm(o, deed, question, on_screen, heard, view);
                "confirm"
            }
            Step::Ask {
                question,
                options,
                then,
            } => {
                let dot_ids = match &then {
                    AskFor::Dot { handles, .. } => handles
                        .iter()
                        .map(|h| picture.dot(h).map(|d| d.id.clone()).unwrap_or_default())
                        .collect(),
                    _ => Vec::new(),
                };
                o.ask(&question, options.clone());
                self.set_pending(
                    o,
                    Waiting::Ask {
                        question,
                        options,
                        then,
                        dot_ids,
                    },
                    view,
                );
                o.end(Then::Ask);
                self.record(o, heard, Then::Ask);
                "ask"
            }
            Step::Open(target, said) => {
                // Where it goes: the outcome's own words ("Opening the Inbox").
                o.step(&said);
                o.send(MindEvent::Open { target });
                // The model often says the same thing first ("Opening the inbox."): once is
                // enough.
                let line = if o.just_said(&said) { "" } else { &said };
                self.finish(o, heard, line, Then::FollowUp);
                "open"
            }
            Step::Remember(note) => {
                o.step(STEP_REMEMBER);
                // What is kept is said, so the person hears what Sage took from it.
                let line = match self.memory.remember(&note) {
                    memory::REMEMBERED => format!(
                        "I'll remember this: {}",
                        sentence_of(&picture::clean(&note, memory::NOTE_BYTES))
                    ),
                    other => other.to_string(),
                };
                self.finish(o, heard, &line, Then::FollowUp);
                "remember"
            }
            Step::Forget => {
                // Only on the person's own word: the model alone does not wipe it.
                if heard.to_lowercase().contains("forget") {
                    self.memory.forget_all();
                    self.finish(o, heard, memory::FORGOT, Then::FollowUp);
                } else {
                    self.finish(o, heard, memory::FORGET_HOW, Then::FollowUp);
                }
                "forget"
            }
            Step::Desk(task) => {
                o.step(&task.doing());
                let desk = lock(&self.desk).clone();
                let doing = task.clone();
                // Writing a file or starting a program is not for the async threads.
                let done = tokio::task::spawn_blocking(move || {
                    desk.carry_out(&doing, &std::sync::atomic::AtomicBool::new(false))
                })
                .await
                .unwrap_or_else(|_| Err(desk::FAILED.to_string()));
                let line = match done {
                    Ok(_) => task.done(),
                    Err(why) => why,
                };
                self.finish(o, heard, &line, Then::FollowUp);
                "desk"
            }
            Step::Create { description } => {
                o.say(SETTING_UP);
                let req = SetupRequest {
                    description,
                    rounds: Vec::new(),
                    current: None,
                    change: None,
                    skip: false,
                };
                let id = crate::util::new_id();
                self.setup(rt, id, req, heard, view, o, cancel).await
            }
        }
    }

    /// Shows the deed's card and asks Dots' own question; the deed waits for a yes.
    fn confirm(
        &self,
        o: &Out<'_>,
        deed: Deed,
        question: String,
        on_screen: bool,
        heard: &str,
        view: &View,
    ) {
        o.send(MindEvent::Card {
            card: Card::Confirm { deed: deed.clone() },
        });
        if on_screen {
            if let Deed::Approve { approval_id, .. } | Deed::Deny { approval_id, .. } = &deed {
                o.send(MindEvent::Open {
                    target: OpenTarget::Approval {
                        approval_id: approval_id.clone(),
                    },
                });
            }
        }
        o.ask(&question, yes_no());
        self.set_pending(o, Waiting::Confirm { deed, question }, view);
        o.end(Then::Ask);
        self.record(o, heard, Then::Ask);
    }

    /// The person chose a dot for a wish: planned again on a fresh picture, where the confirm
    /// tier still applies.
    #[allow(clippy::too_many_arguments)]
    async fn chosen_dot(
        &self,
        rt: &Runtime,
        wish: &Wish,
        dot_id: &str,
        heard: &str,
        view: &View,
        o: &Out<'_>,
        cancel: &CancellationToken,
    ) -> &'static str {
        o.step(STEP_LOOKING);
        let picture = match Picture::take(rt, view).await {
            Ok(p) => p,
            Err(_) => {
                self.finish(o, heard, WENT_WRONG, Then::Rest);
                return "picture failed";
            }
        };
        let Some(handle) = picture
            .dots
            .iter()
            .find(|d| d.id == dot_id)
            .map(|d| d.handle.clone())
        else {
            self.finish(o, heard, DOT_GONE, Then::Rest);
            return "sol gone";
        };
        let wish = match wish.clone() {
            Wish::Run { .. } => Wish::Run { d: handle },
            Wish::Send { text, here, .. } => Wish::Send {
                d: handle,
                text,
                here,
            },
            other => other,
        };
        let step = plan(&wish, &picture, view);
        // Choosing the dot from Dots' own "Which dot?" options is pointing at it.
        let own = Own {
            words: String::new(),
            dot_id: Some(dot_id.to_string()),
        };
        self.act(rt, step, &picture, heard, &own, view, o, cancel)
            .await
    }

    /// Asks the setup agent and goes on with its questions or its proposal.
    #[allow(clippy::too_many_arguments)]
    async fn setup(
        &self,
        rt: &Runtime,
        id: String,
        req: SetupRequest,
        heard: &str,
        view: &View,
        o: &Out<'_>,
        cancel: &CancellationToken,
    ) -> &'static str {
        // A setup round is a model request too: the caps hold it, and its use is counted.
        if let Some(said) = capped(rt, &rt.settings().await).await {
            self.finish(o, heard, &said, Then::Rest);
            return "cap";
        }
        o.step(STEP_SETUP);
        let (asked, usage) = {
            let request = rt.setup_ask_with_usage(&id, req.clone());
            tokio::pin!(request);
            let filler = tokio::time::sleep(self.filler_after);
            tokio::pin!(filler);
            let mut waited = false;
            loop {
                tokio::select! {
                    asked = &mut request => break asked,
                    _ = &mut filler, if !waited => {
                        waited = true;
                        if !o.spoke() {
                            o.send(MindEvent::Filler { text: FILLER.into() });
                        }
                    }
                    _ = cancel.cancelled() => {
                        rt.setup_cancel(&id);
                        o.end(Then::Rest);
                        self.record(o, heard, Then::Rest);
                        return "setup cancelled";
                    }
                }
            }
        };
        if let Some(usage) = &usage {
            if rt
                .store()
                .add_open_dot_usage(crate::setup::SETUP_MODEL, usage)
                .await
                .is_err()
            {
                tracing::warn!("open sage usage could not be recorded");
            }
        }
        // Written by the setup agent: cleaned and capped before they are said or shown.
        let asked = asked.map(|answer| match answer {
            SetupAnswer::Questions { questions } => SetupAnswer::Questions {
                questions: questions
                    .iter()
                    .map(|q| act::asked_text(q, act::ASK_BYTES))
                    .filter(|q| !q.is_empty())
                    .collect(),
            },
            other => other,
        });
        match asked {
            Ok(SetupAnswer::Questions { questions }) if !questions.is_empty() => {
                let first = questions[0].clone();
                self.set_pending(
                    o,
                    Waiting::SetupQuestion {
                        id,
                        description: req.description,
                        rounds: req.rounds,
                        questions,
                        answers: Vec::new(),
                    },
                    view,
                );
                o.ask(&first, Vec::new());
                o.end(Then::Ask);
                self.record(o, heard, Then::Ask);
                "setup question"
            }
            Ok(SetupAnswer::Questions { .. }) => {
                self.finish(o, heard, SETUP_FAILED, Then::Rest);
                "setup failed"
            }
            Ok(SetupAnswer::Proposal { proposal, .. }) => {
                o.send(MindEvent::Card {
                    card: Card::Proposal {
                        proposal: proposal.clone(),
                    },
                });
                let question = create_question(&proposal);
                o.ask(&question, yes_no());
                self.set_pending(o, Waiting::Create { proposal, question }, view);
                o.end(Then::Ask);
                self.record(o, heard, Then::Ask);
                "proposal"
            }
            Err(e) => {
                self.finish(o, heard, &error_said(e), Then::Rest);
                "setup failed"
            }
        }
    }
}

/// The sentence to say instead of asking a model, when a cap for every dot together is reached.
/// When the caps cannot be read, nothing is asked either.
async fn capped(rt: &Runtime, settings: &crate::settings::Settings) -> Option<String> {
    match cap_hit(rt.store(), settings, chrono::Utc::now()).await {
        Ok(hit) => hit,
        Err(_) => {
            tracing::warn!("open sage could not read the spending caps");
            Some(WENT_WRONG.into())
        }
    }
}

/// Carries out a deed the person said yes to, once a fresh picture shows its record is still
/// there: the approval still waits and is not private, the dot is still in this workspace, the
/// question still waits. `None`, and nothing done, when `may_act` says the turn ended first.
async fn confirmed(
    rt: &Runtime,
    deed: &Deed,
    view: &View,
    may_act: &(dyn Fn() -> bool + Sync),
    going: &(dyn Fn() + Sync),
) -> Option<Outcome> {
    let Ok(picture) = Picture::take(rt, view).await else {
        return Some(Outcome::refused(WENT_WRONG));
    };
    if !may_act() {
        return None;
    }
    let still = match deed {
        Deed::Approve { approval_id, .. } | Deed::Deny { approval_id, .. } => {
            picture.approvals.iter().any(|a| &a.id == approval_id)
        }
        Deed::Run { dot_id, .. } | Deed::Send { dot_id, .. } => {
            picture.dots.iter().any(|d| &d.id == dot_id)
        }
        Deed::Answer { message_id, .. } => picture.questions.iter().any(|q| &q.id == message_id),
        // Run by the mind itself (`run_command`); there is no record to look for.
        Deed::Command { .. } => true,
    };
    if !still {
        return Some(Outcome::refused(match deed {
            Deed::Run { .. } | Deed::Send { .. } => DOT_GONE,
            _ => HANDLED,
        }));
    }
    // The record is there and the turn still stands: the deed is tried now.
    going();
    Some(outcome(rt, deed).await)
}

/// `text` ending as a sentence does.
fn sentence_of(text: &str) -> String {
    let text = text.trim();
    if text.ends_with(['.', '!', '?']) {
        text.to_string()
    } else {
        format!("{text}.")
    }
}

/// While alive, a step taken by a yes is being decided (`State::deciding`).
struct Deciding<'a>(&'a Mind);

impl Drop for Deciding<'_> {
    fn drop(&mut self) {
        lock(&self.0.state).deciding = false;
    }
}

/// Creates the proposed dot in the account and workspace in view; the sentence, the screen to
/// open and how the turn ends.
async fn create(
    rt: &Runtime,
    proposal: SetupProposal,
    view: &View,
) -> (String, Option<OpenTarget>, Then) {
    let org = (view.account != crate::accounts::PERSONAL && !view.account.is_empty())
        .then(|| view.account.clone());
    let workspace = (!view.workspace.is_empty()).then(|| view.workspace.clone());
    match rt.setup_apply(proposal, org, workspace).await {
        Ok(applied) => {
            let mut said = format!("Created {}.", spoken_name(&applied.dot.spec.name));
            if let Some(e) = &applied.run_error {
                let why = plain_error(e);
                if !why.is_empty() {
                    said.push_str(&format!(
                        " Its first run could not start: {}",
                        sentence(&why)
                    ));
                }
            }
            (
                said,
                Some(OpenTarget::Dot {
                    dot_id: applied.dot.id,
                }),
                Then::FollowUp,
            )
        }
        Err(e) => (error_said(e), None, Then::Rest),
    }
}

/// What the person pointed at this turn: their own words (none for a click, whose option may
/// be the model's), or a dot they chose from Dots' own "Which dot?" options.
#[derive(Debug, Default)]
struct Own {
    words: String,
    dot_id: Option<String>,
}

/// Whether the person pointed at the deed's target this turn: they chose the dot, or their
/// own words name it, or the dot is on screen, or, for an answer, the question was read aloud
/// in the turn before. Otherwise Dots asks before sending.
fn points_at(
    deed: &Deed,
    own: &Own,
    view: &View,
    picture: &Picture,
    read_aloud: &[String],
) -> bool {
    let on_screen = |dot_id: &str| view.dot_id.as_deref() == Some(dot_id);
    let pointed =
        |dot_id: &str| own.dot_id.as_deref() == Some(dot_id) || names(&own.words, dot_id, picture);
    match deed {
        Deed::Send { dot_id, .. } => pointed(dot_id) || on_screen(dot_id),
        Deed::Answer { message_id, .. } => picture
            .questions
            .iter()
            .find(|q| &q.id == message_id)
            .is_some_and(|q| {
                pointed(&q.dot_id) || on_screen(&q.dot_id) || read_aloud.contains(message_id)
            }),
        _ => false,
    }
}

/// Whether `words` name the dot `dot_id` of the picture: they hold a word of 3 or more letters
/// of its name that is not a common word (`quick::common_word`) and is in no other listed
/// dot's name.
fn names(words: &str, dot_id: &str, picture: &Picture) -> bool {
    let heard = words_of(words);
    let Some(dot) = picture.dots.iter().find(|d| d.id == dot_id) else {
        return false;
    };
    let others: Vec<Vec<String>> = picture
        .dots
        .iter()
        .filter(|d| d.id != dot_id)
        .map(|d| words_of(&d.name))
        .collect();
    words_of(&dot.name).iter().any(|w| {
        w.chars().count() >= 3
            && !common_word(w)
            && !others.iter().any(|o| o.contains(w))
            && heard.contains(w)
    })
}

/// Dots' own question before a send or answer the person did not point at.
fn check_question(deed: &Deed) -> String {
    match deed {
        Deed::Send { dot_name, text, .. } => format!(
            "Message for {}: {} {}",
            spoken_name(dot_name),
            sentence(text),
            act::SEND_MESSAGE
        ),
        Deed::Answer { dot_name, text, .. } => format!(
            "Answer for {}: {} {}",
            spoken_name(dot_name),
            sentence(text),
            act::SEND_ANSWER
        ),
        _ => String::new(),
    }
}

/// "<name>. <When it runs>. The rest is on screen. Create this dot?" Only the name (cleaned,
/// at most 80 bytes) and the schedule are said: the first message, instructions, folder and
/// access are on the proposal card, never partly spoken.
fn create_question(p: &SetupProposal) -> String {
    let name = act::asked_text(&p.name, NAME_BYTES);
    let name = name
        .trim_end_matches(['.', '!', '?', ':', ';', ','])
        .trim_end();
    let name = if name.is_empty() { "The new sol" } else { name };
    let runs = runs(p.schedule.as_ref());
    let mut chars = runs.chars();
    let runs = match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => runs,
    };
    format!(
        "{name}. {runs}. The rest is on screen. {}",
        act::CREATE_THIS
    )
}

/// When a schedule runs, in a few words.
fn runs(schedule: Option<&Schedule>) -> String {
    let Some(s) = schedule else {
        return "runs when you ask".into();
    };
    match &s.rule {
        Rule::Once { at } => format!("runs once, on {}", at.format("%Y-%m-%d at %H:%M")),
        Rule::Every { minutes, .. } if minutes % 60 == 0 && *minutes >= 60 => match minutes / 60 {
            1 => "runs every hour".into(),
            h => format!("runs every {h} hours"),
        },
        Rule::Every { minutes: 1, .. } => "runs every minute".into(),
        Rule::Every { minutes, .. } => format!("runs every {minutes} minutes"),
        Rule::Daily { time } => format!("runs every day at {}", time.format("%H:%M")),
        Rule::Weekly { days, time } => format!(
            "runs on {} at {}",
            days.iter()
                .map(|d| d.to_string())
                .collect::<Vec<_>>()
                .join(", "),
            time.format("%H:%M")
        ),
        Rule::Cron { .. } => "runs on a custom schedule".into(),
    }
}

/// The text of a refusal or failure, as one plain sentence.
fn error_said(e: Error) -> String {
    let text = match e {
        Error::Invalid(m)
        | Error::Other(m)
        | Error::Conflict(m)
        | Error::NotAllowed(m)
        | Error::NotFound(m) => m,
        _ => String::new(),
    };
    // The CLI's own words after this are not said.
    const CLI_FAILED: &str = "Claude could not set up the sol";
    let text = if text.starts_with(CLI_FAILED) {
        CLI_FAILED.to_string()
    } else {
        text
    };
    let plain = plain_error(&text);
    let mut chars = plain.chars();
    match chars.next() {
        None => SETUP_FAILED.into(),
        Some(first) => sentence(&format!("{}{}", first.to_uppercase(), chars.as_str())),
    }
}

/// `s` ending in a sentence mark.
fn sentence(s: &str) -> String {
    let s = s.trim_end();
    if s.ends_with(['.', '?', '!']) {
        s.to_string()
    } else {
        format!("{s}.")
    }
}

/// A dot name for speech: on one line, control and hidden characters out, at most 80 bytes
/// (cut on a character boundary), without quotes around it; empty when nothing is left. The
/// app's spoken notices say names through this too.
pub fn spoken_name(name: &str) -> String {
    act::name(name)
}

/// The most characters of a run's result that are said aloud.
const RESULT_CHARS: usize = 160;

/// One sentence of a run's result for speech: its first line with words in it (a heading is
/// passed over), without markdown marks or a list mark, up to the end of its first sentence,
/// cut to 160 characters, with no end mark. The secrets the vault knows are scrubbed as an
/// approval's target is (`picture::scrubbed`), and a line one showed in is not said at all.
/// `None` when nothing is left. A sol wrote it: it is only ever said, never read as an
/// instruction. The app's spoken notices say a result through this.
pub fn spoken_result(summary: &str) -> Option<String> {
    let line = summary
        .split(['\n', '\r', '\u{2028}', '\u{2029}', '\u{85}'])
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .map(|line| act::unmarked(unlisted(line)))
        .find(|line| line.chars().any(char::is_alphanumeric))?;
    let text = picture::scrubbed(&line);
    if text.contains("[secret") {
        return None;
    }
    let end = text
        .char_indices()
        .find(|&(at, c)| match c {
            '。' | '｡' | '！' | '？' => true,
            // A full stop inside a word ("v2.1", "notes.md") ends nothing.
            '.' | '!' | '?' | '…' => text[at + c.len_utf8()..]
                .chars()
                .next()
                .is_none_or(char::is_whitespace),
            _ => false,
        })
        .map_or(text.len(), |(at, _)| at);
    let sentence: String = text[..end].chars().take(RESULT_CHARS).collect();
    let sentence = sentence
        .trim()
        .trim_end_matches(['.', '!', '?', '…', ':', ';', ','])
        .trim_end();
    sentence
        .chars()
        .any(char::is_alphanumeric)
        .then(|| sentence.to_string())
}

/// `line` without the mark a list or a quote starts with: "- ", "> ", "3. ".
fn unlisted(line: &str) -> &str {
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered = rest.len() < line.len() && rest.starts_with(['.', ')']);
    if numbered {
        return rest[1..].trim_start();
    }
    line.trim_start_matches(['-', '>', '+', '•']).trim_start()
}

fn is_yes(option: &str) -> bool {
    option.trim().eq_ignore_ascii_case("yes")
}

fn is_no(option: &str) -> bool {
    option.trim().eq_ignore_ascii_case("no")
}

#[cfg(test)]
mod tests;
