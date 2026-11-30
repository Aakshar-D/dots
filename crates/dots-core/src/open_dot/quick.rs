//! Quick matcher: spoken stop, cancel, repeat, yes, no and picks answered without a model.
//!
//! The whole utterance must match. When in doubt the answer is `None`, and the
//! model gets to read it instead.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quick {
    Stop,
    Cancel,
    Repeat,
    /// The person is done: "thank you", "goodbye", "close". The stage closes.
    Bye,
    Yes,
    No,
    /// 0-based index into the options currently offered.
    Pick(usize),
}

const STOP: &[&str] = &[
    "stop",
    "stop it",
    "stop talking",
    "be quiet",
    "quiet",
    "shut up",
    "enough",
];
const CANCEL: &[&str] = &[
    "cancel",
    "cancel that",
    "never mind",
    "nevermind",
    "forget it",
    "forget that",
    "scrap that",
];
/// Said alone, these end the conversation.
const BYE: &[&str] = &[
    "thank you",
    "thanks",
    "thank you very much",
    "thank you so much",
    "thanks a lot",
    "bye",
    "bye bye",
    "goodbye",
    "good bye",
    "see you",
    "see you later",
    "talk later",
    "talk to you later",
    "ill call you",
    "ill call you later",
    "ill call you back",
    "thats all",
    "that is all",
    "thats all for now",
    "thats it",
    "that is it",
    "im done",
    "i am done",
    "were done",
    "done",
    "close",
    "close it",
    "close this",
    "you can close",
    "you can go",
    "go away",
    "dismiss",
];
/// After "thank you" or "thanks", words that start one of these still end the conversation
/// ("thank you, I'll call you later", "thanks, that's all for now"). Anything else after the
/// thanks is a request ("thanks, now open settings") and goes to the model.
const AFTER_THANKS: &[&str] = &[
    "ill",
    "i will",
    "thats",
    "that is",
    "that will",
    "bye",
    "goodbye",
    "good bye",
    "im done",
    "i am done",
    "for now",
    "see you",
    "talk",
    "close",
    "you can",
    "very much",
    "so much",
    "a lot",
];
const REPEAT: &[&str] = &[
    "say that again",
    "repeat",
    "repeat that",
    "again",
    "what",
    "what did you say",
    "pardon",
    "come again",
    "sorry",
];
const YES: &[&str] = &[
    "yes",
    "yeah",
    "yep",
    "yup",
    "sure",
    "do it",
    "go ahead",
    "go for it",
    "approve",
    "approve it",
    "confirm",
    "correct",
    "thats right",
    "right",
    "please do",
    "yes please",
    "yes do it",
    "absolutely",
    "okay",
    "ok",
];
/// What a confirmation asks: the kind of step a firm yes passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmKind {
    /// "<Dot> wants to use <tool> ... Approve this request?"
    Approve,
    /// "<Dot> wants to use <tool> ... Deny this request?"
    Deny,
    /// "Run <Dot> now?"
    Run,
    /// "<Name>. <When>. ... Create this dot?"
    Create,
    /// "Message for <Dot>: .... Send this message?"
    Send,
    /// An answer to a dot's question, read back: "... Send this answer?"
    Answer,
    /// "... It is on screen. Run this command?"
    Command,
}

impl ConfirmKind {
    pub(crate) const ALL: [ConfirmKind; 7] = [
        ConfirmKind::Approve,
        ConfirmKind::Deny,
        ConfirmKind::Run,
        ConfirmKind::Create,
        ConfirmKind::Send,
        ConfirmKind::Answer,
        ConfirmKind::Command,
    ];

    /// The words that pass this kind of step, beyond `FIRM_YES`.
    fn own_words(self) -> &'static [&'static str] {
        match self {
            ConfirmKind::Approve => &["approve", "approve it"],
            ConfirmKind::Deny => &["deny", "deny it", "deny that"],
            ConfirmKind::Run => &["run it"],
            ConfirmKind::Create => &["create it", "make it"],
            ConfirmKind::Send => &["send it", "send"],
            ConfirmKind::Answer => &["send it", "send that"],
            // Only a plain yes passes a command: no verb of its own.
            ConfirmKind::Command => &[],
        }
    }
}

/// The yes that passes any confirmation. "Okay", "sure", "right" and "correct" are not in it:
/// they are what speech-to-text makes of noise, and what a person says while still thinking.
/// Each kind of step adds its own verb (`ConfirmKind::own_words`): "approve" passes only an
/// approval, "deny" only a deny.
const FIRM_YES: &[&str] = &[
    "yes",
    "yeah",
    "yep",
    "yup",
    "yes please",
    "yes do it",
    "yes yes",
    "yes go ahead",
    "do it",
    "go ahead",
    "go for it",
    "please do",
    "confirm",
    "absolutely",
];
const NO: &[&str] = &[
    "no",
    "nope",
    "nah",
    "dont",
    "do not",
    "no thanks",
    "no thank you",
    "deny",
    "deny it",
    "deny that",
    "not now",
    "leave it",
];

const CARDINALS: [&str; 9] = [
    "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
];
const ORDINALS: [&str; 9] = [
    "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
];
/// Words that alone never pick an option by name.
const FILLER_WORDS: &[&str] = &["the", "a", "an", "of", "to", "and", "it", "that", "this"];

/// Lowercase, apostrophes removed, other punctuation as a space, whitespace collapsed.
pub(crate) fn words_of(text: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '\'' || c == '\u{2019}' {
            continue;
        }
        if c.is_alphanumeric() {
            cleaned.extend(c.to_lowercase());
        } else {
            cleaned.push(' ');
        }
    }
    cleaned.split_whitespace().map(str::to_owned).collect()
}

/// Drop trailing, then leading, filler; never the only word.
fn trimmed(mut w: Vec<String>) -> Vec<String> {
    loop {
        let n = w.len();
        if n >= 3 && w[n - 2] == "thank" && w[n - 1] == "you" {
            w.truncate(n - 2);
        } else if n >= 2 && matches!(w[n - 1].as_str(), "please" | "sage" | "thanks") {
            w.pop();
        } else {
            break;
        }
    }
    loop {
        let n = w.len();
        if n >= 3 && w[0] == "hey" && w[1] == "sage" {
            w.drain(..2);
        } else if n >= 2 && matches!(w[0].as_str(), "sage" | "okay" | "ok" | "um" | "uh") {
            w.remove(0);
        } else {
            break;
        }
    }
    w
}

/// The 1-based number an utterance names, or `Some(usize::MAX)` for "last".
fn position(joined: &str) -> Option<usize> {
    if matches!(joined, "last" | "the last" | "the last one") {
        return Some(usize::MAX);
    }
    for i in 0..9 {
        let (card, ord, digit) = (CARDINALS[i], ORDINALS[i], (i + 1).to_string());
        let forms = [
            card.to_owned(),
            ord.to_owned(),
            digit.clone(),
            format!("the {ord}"),
            format!("the {ord} one"),
            format!("{ord} one"),
            format!("number {card}"),
            format!("number {digit}"),
            format!("option {card}"),
            format!("option {digit}"),
        ];
        if forms.iter().any(|f| f == joined) {
            return Some(i + 1);
        }
    }
    None
}

/// Whether the utterance only takes leave: a phrase of `BYE`, or thanks and then leave
/// (`thanks_and_leaves`), with the wake word, "okay" and the like before it and "Sage" or
/// "please" after it left out. "Yes, thank you" and "no thank you" are not that.
fn takes_leave(mut w: Vec<String>) -> bool {
    while w.len() >= 2 && matches!(w[w.len() - 1].as_str(), "please" | "sage") {
        w.pop();
    }
    loop {
        let n = w.len();
        if n >= 3 && w[0] == "hey" && w[1] == "sage" {
            w.drain(..2);
        } else if n >= 2 && matches!(w[0].as_str(), "sage" | "okay" | "ok" | "um" | "uh") {
            w.remove(0);
        } else {
            break;
        }
    }
    let joined = w.join(" ");
    BYE.contains(&joined.as_str()) || thanks_and_leaves(&joined)
}

/// Whether `joined` thanks and then takes leave: "thank you" or "thanks", then words that
/// start one of `AFTER_THANKS`, at most ten words in all.
fn thanks_and_leaves(joined: &str) -> bool {
    let Some(rest) = joined
        .strip_prefix("thank you ")
        .or_else(|| joined.strip_prefix("thanks "))
    else {
        return false;
    };
    joined.split(' ').count() <= 10
        && AFTER_THANKS
            .iter()
            .any(|start| rest == *start || rest.starts_with(&format!("{start} ")))
}

/// Whether a heard word can pick an option by part of its name: 3 or more letters, and not a
/// filler word or a word of the stop, cancel, repeat, yes or no phrases.
fn names_something(word: &str) -> bool {
    word.chars().count() >= 3
        && !FILLER_WORDS.contains(&word)
        && ![STOP, CANCEL, REPEAT, YES, NO]
            .iter()
            .flat_map(|table| table.iter())
            .any(|phrase| phrase.split(' ').any(|p| p == word))
}

fn is_run(option: &[String], heard: &[String]) -> bool {
    !heard.is_empty()
        && heard.len() <= option.len()
        && option.windows(heard.len()).any(|win| win == heard)
}

/// The whole utterance, trimmed as `quick` trims it, joined by single spaces.
fn joined(heard: &str) -> String {
    trimmed(words_of(heard)).join(" ")
}

/// Whether the whole utterance is a firm yes to a step of `kind` (`FIRM_YES` or the kind's own
/// verb, with the same filler trimmed as `quick`). Only this, or a click on Yes, passes a
/// confirmation; a spoken position word never does.
/// Whether the whole utterance is this kind's own word ("approve" for an approval). It is the
/// only spoken answer that passes a step Sage asked about of its own accord
/// (`Mind::await_offer`): nobody woke Sage for it, so a plain "yes" or "yeah" may have been
/// said to someone else in the room.
pub fn own_yes(heard: &str, kind: ConfirmKind) -> bool {
    let j = joined(heard);
    !j.is_empty() && kind.own_words().contains(&j.as_str())
}

pub fn firm_yes(heard: &str, kind: ConfirmKind) -> bool {
    let j = joined(heard);
    !j.is_empty()
        && ((FIRM_YES.contains(&j.as_str()) && !soft_for(kind, &j))
            || kind.own_words().contains(&j.as_str()))
}

/// Words of `FIRM_YES` that are no firm yes to "Deny ...?": "go ahead" may mean "let it go
/// ahead".
const NOT_FIRM_FOR_DENY: &[&str] = &["go ahead", "go for it", "yes go ahead"];

fn soft_for(kind: ConfirmKind, joined: &str) -> bool {
    kind == ConfirmKind::Deny && NOT_FIRM_FOR_DENY.contains(&joined)
}

/// Whether the whole utterance is a yes that is firm elsewhere but not for `kind` ("go ahead"
/// said to "Deny ...?"): the person is asked once more for a clear yes, as after "okay".
pub fn unclear_yes(heard: &str, kind: ConfirmKind) -> bool {
    soft_for(kind, &joined(heard))
}

/// Whether the whole utterance is another kind's own verb and no answer to `kind`: "approve"
/// said to "Deny ...?", "send it" said to "Run ...?". Such words are neither yes nor no there:
/// the step is dropped and they go on as a new turn. ("deny" said to an approval is a `No`
/// before this is asked.)
pub fn firm_for_another(heard: &str, kind: ConfirmKind) -> bool {
    let j = joined(heard);
    !j.is_empty()
        && !firm_yes(heard, kind)
        && ConfirmKind::ALL
            .iter()
            .any(|k| k.own_words().contains(&j.as_str()))
}

/// Whether the whole utterance is some kind of step's own verb ("approve it", "deny that",
/// "run it", "create it", "send it"). With nothing waiting on a yes or no it is no answer but
/// a request for that deed ("Approve it" with an approval in the Inbox), and goes to the model.
pub fn asks_for_a_deed(heard: &str) -> bool {
    let j = joined(heard);
    ConfirmKind::ALL
        .iter()
        .any(|k| k.own_words().contains(&j.as_str()))
}

/// Words too common to name a dot: articles, pronouns, common verbs and the words of asking a
/// dot something. With `FILLER_WORDS`, the quick tables and the position words, they never
/// point at a dot by its name.
const COMMON_WORDS: &[&str] = &[
    "a", "an", "the", "this", "that", "these", "those", "some", "any", "all", "every", "each",
    "no", "not", "and", "or", "but", "if", "then", "so", "of", "to", "in", "on", "at", "for",
    "from", "with", "by", "about", "into", "up", "out", "over", "off", "as", "i", "me", "my",
    "mine", "you", "your", "yours", "he", "him", "his", "she", "her", "hers", "it", "its", "we",
    "us", "our", "ours", "they", "them", "their", "theirs", "one", "ones", "be", "is", "am", "are",
    "was", "were", "been", "being", "do", "does", "did", "done", "have", "has", "had", "get",
    "got", "go", "goes", "make", "makes", "made", "let", "lets", "can", "could", "will", "would",
    "shall", "should", "may", "might", "must", "want", "need", "say", "says", "said", "tell",
    "tells", "told", "ask", "asks", "asked", "send", "sends", "sent", "give", "take", "put", "use",
    "run", "now", "just", "also", "too", "very", "really", "here", "there", "what", "which", "who",
    "how", "when", "where", "why", "sol", "sols", "soul", "souls", "sole", "sage", "dot", "dots",
    "please", "message", "answer", "reply", "thanks", "hey", "hi", "hello", "um", "uh",
];

/// Whether `word` (as `words_of` gives it) is too common to name a dot.
pub(crate) fn common_word(word: &str) -> bool {
    COMMON_WORDS.contains(&word)
        || FILLER_WORDS.contains(&word)
        || CARDINALS.contains(&word)
        || ORDINALS.contains(&word)
        || [STOP, CANCEL, REPEAT, YES, FIRM_YES, NO]
            .iter()
            .flat_map(|table| table.iter())
            .chain(ConfirmKind::ALL.iter().flat_map(|k| k.own_words().iter()))
            .any(|phrase| phrase.split(' ').any(|p| p == word))
}

/// A question about the sols that Sage answers itself, from the picture and with no model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusAsk {
    /// "What's going on?": which sols are at work, and how much waits for the person.
    Overall,
    /// "What's pending?": what waits for the person, and the runs that have not started.
    Pending,
    /// "Is the research sol done?": how one sol is getting on. The words that name it;
    /// `None` for "it".
    Sol(Option<String>),
    /// "What did research say?": the one line of a sol's last result. The words that name
    /// it; `None` for "it" and for "what was the result".
    Result(Option<String>),
    /// "Catch me up": what finished, failed, waits and runs since the person last spoke to
    /// Sage.
    CatchUp,
}

/// The whole sentence, as `status_words` gives it, that asks what is going on.
const OVERALL: &[&str] = &[
    "whats going on",
    "whats happening",
    "whats running",
    "whats the status",
    "status",
    "status update",
    "status report",
    "give me a status update",
    "give me an update",
    "anything running",
    "is anything running",
    "what are my sols doing",
    "what are the sols doing",
    "what are my sols up to",
    "what are the sols up to",
    "how are my sols doing",
    "how are the sols doing",
    "whats going on with my sols",
    "whats happening with my sols",
];
/// The whole sentence that asks what waits. "What needs me" is not here: the model takes it,
/// as before.
const PENDING: &[&str] = &[
    "whats pending",
    "whats waiting",
    "whats queued",
    "anything pending",
    "anything waiting",
    "anything queued",
    "is anything pending",
    "is anything waiting",
    "whats waiting for me",
    "whats waiting on me",
    "anything waiting for me",
    "anything waiting on me",
    "is anything waiting for me",
    "is anything waiting on me",
];
/// The whole sentence that asks what happened since the person last spoke to Sage. With a
/// thing named after it ("catch me up on the invoice app", "what's new in Rust") it is not
/// here: the model reads that.
const CATCH_UP: &[&str] = &[
    "catch me up",
    "can you catch me up",
    "could you catch me up",
    "catch me up on everything",
    "what did i miss",
    "what have i missed",
    "what i missed",
    "did i miss anything",
    "have i missed anything",
    "what did i miss while i was away",
    "what did i miss while i was gone",
    "what have i missed while i was away",
    "what have i missed while i was gone",
    "what happened while i was away",
    "what happened while i was gone",
    "whats new",
    "anything new",
    "is there anything new",
    "brief me",
    "give me a briefing",
    "fill me in",
];
/// Questions about one sol, with its name (or "it") in the middle: the word before the name,
/// and what may come after it, the longest first.
const SOL_AROUND: &[(&str, &[&str])] = &[
    (
        "is",
        &[
            "still running",
            "still going",
            "still working",
            "done",
            "finished",
            "running",
        ],
    ),
    ("has", &["finished"]),
    ("whats", &["working on", "up to", "doing"]),
];
/// The same, for a name only: "how's it going" is a greeting, not a question about a sol.
const SOL_NAMED_AROUND: &[(&str, &[&str])] = &[(
    "hows",
    &[
        "getting on",
        "getting along",
        "coming along",
        "doing",
        "going",
    ],
)];
/// Questions about one sol that end in its name.
const SOL_AFTER: &[&str] = &[
    "whats going on with",
    "whats happening with",
    "whats the status of",
    "status of",
    "hows it going with",
];
/// Questions about a sol's result, with its name (or "it") in the middle.
const RESULT_AROUND: (&str, &[&str]) = ("what did", &["come back with", "say", "find", "report"]);
/// Questions about a sol's result that end in its name.
const RESULT_AFTER: &[&str] = &[
    "what was the result of",
    "what was the result from",
    "whats the result of",
    "whats the result from",
];
/// Questions about the result of the sol in view.
const RESULT_ALONE: &[&str] = &["what was the result", "whats the result"];
/// Words that stand for the sol in view.
const POINTING: &[&str] = &[
    "it", "this sol", "that sol", "the sol", "this one", "that one",
];
/// Words before a status question that add nothing to it, and words after it.
const STATUS_LEAD: &[&str] = &[
    "can you tell me",
    "could you tell me",
    "tell me",
    "so",
    "and",
];
const STATUS_TAIL: &[&str] = &["right now", "at the moment", "now", "yet"];
/// A sol's name has none of these in it: they join a second request to the question.
const JOINING: &[&str] = &["and", "or", "but", "then", "because", "if", "also"];
/// Most words of a sol's name in a status question.
const MAX_NAME_WORDS: usize = 4;

/// The words of a status question, joined: trimmed as `quick` trims them, without the words
/// of `STATUS_LEAD` before and `STATUS_TAIL` after, "what is" and "how is" as speech
/// recognition often writes them ("whats", "hows"), and "soul" or "sole" as "sol".
fn status_words(heard: &str) -> String {
    let words: Vec<String> = trimmed(words_of(heard))
        .into_iter()
        .map(|w| match w.as_str() {
            "soul" | "sole" => "sol".to_string(),
            "souls" | "soles" => "sols".to_string(),
            _ => w,
        })
        .collect();
    let mut j = words.join(" ");
    while let Some(rest) = STATUS_LEAD
        .iter()
        .find_map(|lead| j.strip_prefix(&format!("{lead} ")))
    {
        j = rest.to_string();
    }
    while let Some(rest) = STATUS_TAIL
        .iter()
        .find_map(|tail| j.strip_suffix(&format!(" {tail}")))
    {
        j = rest.to_string();
    }
    for (spoken, written) in [("what is ", "whats "), ("how is ", "hows ")] {
        if let Some(rest) = j.strip_prefix(spoken) {
            j = format!("{written}{rest}");
        }
    }
    j
}

/// The name between `before` and one of `afters` in `joined`, when it has that shape.
fn around<'a>(joined: &'a str, before: &str, afters: &[&str]) -> Option<&'a str> {
    let rest = joined.strip_prefix(before)?.strip_prefix(' ')?;
    afters
        .iter()
        .find_map(|after| rest.strip_suffix(after)?.strip_suffix(' '))
}

/// The sol the words `name` stand for in a status question: `Some(None)` for "it" and the
/// like (only where `pointing` is allowed), `Some(Some(words))` for a name, without "the" or
/// "my" before it and "sol" after it. `None` when the words cannot be a sol's name alone:
/// more than `MAX_NAME_WORDS`, only common words, or a word that joins a second request.
fn sol_named(name: &str, pointing: bool) -> Option<Option<String>> {
    if POINTING.contains(&name) {
        return pointing.then_some(None);
    }
    let mut words: Vec<&str> = name.split(' ').filter(|w| !w.is_empty()).collect();
    while words.len() > 1 && matches!(words[0], "the" | "my" | "our") {
        words.remove(0);
    }
    if words.len() > 1 && words[words.len() - 1] == "sol" {
        words.pop();
    }
    let fits = (1..=MAX_NAME_WORDS).contains(&words.len())
        && !words.iter().any(|w| JOINING.contains(w))
        && words.iter().any(|w| !common_word(w));
    fits.then(|| Some(words.join(" ")))
}

/// Whether the whole utterance is one of a few clear questions about the sols, which Sage
/// answers from the picture with no model: what is going on, what is pending, how one sol is
/// getting on, what a sol's result was, and what happened since the person last spoke. Letter case, punctuation and the usual filler are
/// left aside, as in `quick`. Anything more in the sentence ("what's going on with the
/// invoice app and can you fix it") is no match: the model reads it.
pub fn status_ask(heard: &str) -> Option<StatusAsk> {
    let joined = status_words(heard);
    let j = joined.as_str();
    if OVERALL.contains(&j) {
        return Some(StatusAsk::Overall);
    }
    if PENDING.contains(&j) {
        return Some(StatusAsk::Pending);
    }
    if CATCH_UP.contains(&j) {
        return Some(StatusAsk::CatchUp);
    }
    if RESULT_ALONE.contains(&j) {
        return Some(StatusAsk::Result(None));
    }
    let after = |starts: &[&str]| {
        starts
            .iter()
            .find_map(|start| j.strip_prefix(start)?.strip_prefix(' '))
    };
    if let Some(name) = after(SOL_AFTER) {
        return sol_named(name, false).map(StatusAsk::Sol);
    }
    if let Some(name) = after(RESULT_AFTER) {
        return sol_named(name, true).map(StatusAsk::Result);
    }
    for (before, afters) in SOL_AROUND {
        if let Some(name) = around(j, before, afters) {
            return sol_named(name, true).map(StatusAsk::Sol);
        }
    }
    for (before, afters) in SOL_NAMED_AROUND {
        if let Some(name) = around(j, before, afters) {
            return sol_named(name, false).map(StatusAsk::Sol);
        }
    }
    let (before, afters) = RESULT_AROUND;
    around(j, before, afters).and_then(|name| sol_named(name, true).map(StatusAsk::Result))
}

/// `options`: the options currently offered (empty when none).
pub fn quick(heard: &str, options: &[String]) -> Option<Quick> {
    let w = trimmed(words_of(heard));
    // Before the thanks at the end are trimmed away as filler: here they are the message.
    // An option that is these very words ("Done", "Close") is a pick, not a goodbye.
    let an_option = options.iter().any(|o| words_of(o) == w);
    if takes_leave(words_of(heard)) && !an_option {
        return Some(Quick::Bye);
    }
    if w.is_empty() {
        return None;
    }
    let joined = w.join(" ");
    for (table, answer) in [
        (STOP, Quick::Stop),
        (CANCEL, Quick::Cancel),
        (REPEAT, Quick::Repeat),
        (BYE, Quick::Bye),
        (YES, Quick::Yes),
        (NO, Quick::No),
    ] {
        if table.contains(&joined.as_str()) && !(answer == Quick::Bye && an_option) {
            return Some(answer);
        }
    }
    if options.is_empty() {
        return None;
    }
    // An option whose whole text is what was said wins, even over a position word; two the
    // same is no pick.
    let mut exact = options
        .iter()
        .enumerate()
        .filter(|(_, o)| words_of(o) == w)
        .map(|(i, _)| i);
    match (exact.next(), exact.next()) {
        (Some(i), None) => return Some(Quick::Pick(i)),
        (Some(_), Some(_)) => return None,
        _ => {}
    }
    if let Some(n) = position(&joined) {
        return if n == usize::MAX {
            Some(Quick::Pick(options.len() - 1))
        } else if n <= options.len() {
            Some(Quick::Pick(n - 1))
        } else {
            None
        };
    }
    if !w.iter().any(|x| names_something(x)) {
        return None;
    }
    // Else every option the words are a whole-word run of; one match or nothing.
    let mut found = options
        .iter()
        .enumerate()
        .filter(|(_, o)| is_run(&words_of(o), &w))
        .map(|(i, _)| i);
    match (found.next(), found.next()) {
        (Some(i), None) => Some(Quick::Pick(i)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn thanks_and_goodbyes_end_the_conversation() {
        for said in [
            "Thank you.",
            "Thanks, Sage.",
            "Okay, thank you.",
            "Goodbye.",
            "Close it.",
            "That's all.",
            "Thank you, I'll call you later.",
            "Thank you, I'll call you up.",
            "Thanks, that's all for now.",
            "Thank you so much, bye.",
        ] {
            assert_eq!(quick(said, &[]), Some(Quick::Bye), "{said}");
        }
        // A request after the thanks is not a goodbye, and "no thank you" is still a no.
        assert_eq!(quick("Thanks, now open settings.", &[]), None);
        assert_eq!(quick("Thank you, what needs me?", &[]), None);
        assert_eq!(quick("No, thank you.", &[]), Some(Quick::No));
        assert_eq!(quick("Close the research sol.", &[]), None);
        // An option with those very words is picked, and a word of a goodbye phrase still
        // picks an option by part of its name.
        let options = opts(&["Done", "Call notes"]);
        assert_eq!(quick("Done.", &options), Some(Quick::Pick(0)));
        assert_eq!(quick("Call.", &options), Some(Quick::Pick(1)));
        assert_eq!(quick("Thank you.", &options), Some(Quick::Bye));
    }

    #[test]
    fn status_questions_are_matched_whole() {
        for said in [
            "What's going on?",
            "whats going on",
            "What is going on?",
            "Hey Sage, what's going on right now?",
            "What's happening?",
            "Status.",
            "status update please",
            "What's the status?",
            "So, what's the status?",
            "Anything running?",
            "Is anything running right now?",
            "What are my sols doing?",
            "What are my souls doing?",
            "what are the soles up to",
            "Tell me what's happening.",
        ] {
            assert_eq!(status_ask(said), Some(StatusAsk::Overall), "{said}");
            // None of them is a stop, a yes or the like.
            assert_eq!(quick(said, &[]), None, "{said}");
        }
        for said in [
            "What's pending?",
            "what is pending",
            "Anything pending?",
            "Anything waiting?",
            "Is anything waiting for me?",
            "What's waiting on me right now?",
            "anything queued",
        ] {
            assert_eq!(status_ask(said), Some(StatusAsk::Pending), "{said}");
        }
        for (said, name) in [
            ("Is research done?", "research"),
            ("Is the research sol done yet?", "research"),
            ("is the deploy watcher still running", "deploy watcher"),
            ("Has research finished?", "research"),
            ("What is research doing?", "research"),
            ("What's the research soul doing right now?", "research"),
            ("What's research up to?", "research"),
            ("What is my backup sol working on?", "backup"),
            ("How is research getting on?", "research"),
            ("How's the backup sol doing?", "backup"),
            ("What's going on with research?", "research"),
            ("What's the status of the backup sol?", "backup"),
            ("status of research", "research"),
            ("How's it going with research?", "research"),
        ] {
            assert_eq!(
                status_ask(said),
                Some(StatusAsk::Sol(Some(name.into()))),
                "{said}"
            );
        }
        for said in [
            "Is it done?",
            "is it finished yet",
            "What is it doing?",
            "Is this sol still running?",
        ] {
            assert_eq!(status_ask(said), Some(StatusAsk::Sol(None)), "{said}");
        }
        for (said, name) in [
            ("What did research say?", "research"),
            ("what did the research sol find", "research"),
            ("What did research come back with?", "research"),
            ("What was the result of research?", "research"),
            (
                "What's the result from the deploy watcher?",
                "deploy watcher",
            ),
        ] {
            assert_eq!(
                status_ask(said),
                Some(StatusAsk::Result(Some(name.into()))),
                "{said}"
            );
        }
        for said in [
            "What was the result?",
            "What's the result?",
            "What did it say?",
            "What was the result of it?",
        ] {
            assert_eq!(status_ask(said), Some(StatusAsk::Result(None)), "{said}");
        }
    }

    #[test]
    fn catch_me_up_is_matched_whole() {
        for said in [
            "Catch me up.",
            "catch me up",
            "Hey Sage, catch me up please.",
            "Okay, catch me up!",
            "Can you catch me up?",
            "Catch me up on everything.",
            "What did I miss?",
            "So, what did I miss?",
            "What have I missed?",
            "Tell me what I missed.",
            "Did I miss anything?",
            "What did I miss while I was away?",
            "What have I missed while I was gone?",
            "What happened while I was away?",
            "What happened while I was gone?",
            "What's new?",
            "whats new",
            "What is new?",
            "WHAT'S NEW, SAGE?",
            "Anything new?",
            "Is there anything new right now?",
            "Brief me.",
            "Give me a briefing, please.",
            "Fill me in.",
            "Sage, fill me in. Thanks.",
        ] {
            assert_eq!(status_ask(said), Some(StatusAsk::CatchUp), "{said}");
            // None of them is a stop, a yes or the like.
            assert_eq!(quick(said, &[]), None, "{said}");
        }
        // More in the sentence, or a thing it is about: the model reads it.
        for said in [
            "Catch me up on the invoice app and fix it.",
            "Catch me up on the invoice app.",
            "Catch me up on research.",
            "Catch up.",
            "Catch me.",
            "What's new in Rust?",
            "What's new with research?",
            "Anything new from the backup sol?",
            "What did I miss in the meeting?",
            "What did you miss?",
            "What happened?",
            "What happened to research?",
            "What happened while I was away and can you fix it?",
            "Brief me on the deploy.",
            "Give me a briefing on sales and email it.",
            "Fill me in on the plan.",
            "Fill in the form.",
            "New.",
            "Brief.",
        ] {
            assert_eq!(status_ask(said), None, "{said}");
        }
    }

    #[test]
    fn sentences_with_more_in_them_are_no_status_question() {
        for said in [
            // a second request, or more than the question
            "What's going on with the invoice app and can you fix it?",
            "What's going on with research and backup?",
            "What's going on in the world?",
            "Is research done with the report?",
            "Is it done and can you send it?",
            "What did research say about the vendors?",
            "Tell research to check the status.",
            "Status report on research.",
            "Is one two three four five done?",
            // greetings and small talk
            "How are things?",
            "How's it going?",
            "How is it going?",
            "What's up?",
            "How are you doing?",
            // what the model answers, as before
            "What needs me?",
            "Anything for me?",
            "What about the backup?",
            "What does it ask?",
            // no sol is named
            "What did you say?",
            "What did he say?",
            "Is that done?",
            "Is it?",
            "Status of.",
            "What's it?",
            "Is it going to rain?",
            "",
        ] {
            assert_eq!(status_ask(said), None, "{said}");
        }
    }

    #[test]
    fn quick_matches() {
        let table: [(&[&str], Quick); 6] = [
            (STOP, Quick::Stop),
            (CANCEL, Quick::Cancel),
            (REPEAT, Quick::Repeat),
            (BYE, Quick::Bye),
            (YES, Quick::Yes),
            (NO, Quick::No),
        ];
        let mut phrases: Vec<(String, Quick)> = Vec::new();
        for (list, answer) in table {
            for p in list {
                phrases.push((p.to_string(), answer.clone()));
            }
        }
        // the spelled forms with an apostrophe, and stray punctuation and case
        phrases.push(("that's right".into(), Quick::Yes));
        phrases.push(("don't".into(), Quick::No));
        phrases.push(("Don't!".into(), Quick::No));
        phrases.push(("  Yes,   PLEASE. ".into(), Quick::Yes));
        for (p, want) in &phrases {
            assert_eq!(quick(p, &[]), Some(want.clone()), "bare: {p}");
            assert_eq!(
                quick(&format!("Hey Sage, {p}"), &[]),
                Some(want.clone()),
                "hey sage: {p}"
            );
            assert_eq!(
                quick(&format!("{p}, sage"), &[]),
                Some(want.clone()),
                "sage: {p}"
            );
            // "Okay, thanks" is a goodbye: "okay" before the thanks is filler there.
            let thanked = if matches!(p.as_str(), "okay" | "ok") {
                Quick::Bye
            } else {
                want.clone()
            };
            assert_eq!(
                quick(&format!("{p} thanks"), &[]),
                Some(thanked.clone()),
                "thanks: {p}"
            );
            assert_eq!(
                quick(&format!("Okay, {p}"), &[]),
                Some(want.clone()),
                "okay: {p}"
            );
            assert_eq!(
                quick(&format!("{p}, please."), &[]),
                Some(want.clone()),
                "please: {p}"
            );
            assert_eq!(
                quick(&format!("{p} thank you"), &[]),
                Some(thanked.clone()),
                "thank you: {p}"
            );
        }
        assert_eq!(phrases.len(), 7 + 7 + 9 + 32 + 20 + 12 + 4);
    }

    const EVERY_KIND: &[&str] = &[
        "yes",
        "yeah",
        "yep",
        "yup",
        "yes please",
        "yes do it",
        "yes yes",
        "yes go ahead",
        "do it",
        "go ahead",
        "go for it",
        "please do",
        "confirm",
        "absolutely",
    ];

    /// Per kind: the words that pass it beyond `EVERY_KIND`.
    fn own(kind: ConfirmKind) -> &'static [&'static str] {
        match kind {
            ConfirmKind::Approve => &["approve", "approve it"],
            ConfirmKind::Deny => &["deny", "deny it", "deny that"],
            ConfirmKind::Run => &["run it"],
            ConfirmKind::Create => &["create it", "make it"],
            ConfirmKind::Send => &["send it", "send"],
            ConfirmKind::Answer => &["send it", "send that"],
            // Only a plain yes passes a command: no verb of its own.
            ConfirmKind::Command => &[],
        }
    }

    #[test]
    fn firm_yes_by_kind() {
        let others: Vec<&str> = ConfirmKind::ALL
            .iter()
            .flat_map(|k| own(*k))
            .copied()
            .collect();
        // "go ahead" to "Deny ...?" may mean "let it go ahead": no firm yes there, a weak one.
        let not_for_deny = ["go ahead", "go for it", "yes go ahead"];
        for p in not_for_deny {
            assert!(!firm_yes(p, ConfirmKind::Deny), "{p}");
            assert!(!firm_for_another(p, ConfirmKind::Deny), "{p}");
            assert!(unclear_yes(p, ConfirmKind::Deny), "{p}");
            assert!(unclear_yes(
                &format!("Okay, {p}, please."),
                ConfirmKind::Deny
            ));
            assert!(!unclear_yes(p, ConfirmKind::Approve), "{p}");
        }
        assert!(!unclear_yes("yes", ConfirmKind::Deny));
        assert!(!unclear_yes("deny it", ConfirmKind::Deny));
        for kind in ConfirmKind::ALL {
            for p in EVERY_KIND.iter().chain(own(kind)) {
                if kind == ConfirmKind::Deny && not_for_deny.contains(p) {
                    continue;
                }
                assert!(firm_yes(p, kind), "{kind:?}: {p}");
                assert!(
                    firm_yes(&format!("Hey Sage, {p}, please."), kind),
                    "{kind:?}: {p}"
                );
                assert!(
                    firm_yes(&format!("okay, {p} thanks"), kind),
                    "{kind:?}: {p}"
                );
                assert!(!firm_for_another(p, kind), "{kind:?}: {p}");
            }
            // another kind's verb is no yes here, and is told apart from other words
            for p in others.iter().filter(|p| !own(kind).contains(p)) {
                assert!(!firm_yes(p, kind), "{kind:?}: {p}");
                assert!(firm_for_another(p, kind), "{kind:?}: {p}");
            }
            assert!(!firm_for_another("what about the backup", kind));
            assert!(!firm_for_another("no", kind));
        }
        // the per-kind table, spelled out
        assert!(firm_yes("approve it", ConfirmKind::Approve));
        assert!(!firm_yes("approve", ConfirmKind::Deny));
        assert!(firm_yes("deny that", ConfirmKind::Deny));
        assert!(!firm_yes("deny", ConfirmKind::Approve));
        assert_eq!(quick("deny", &[]), Some(Quick::No));
        assert!(firm_yes("run it", ConfirmKind::Run));
        assert!(!firm_yes("run it", ConfirmKind::Send));
        assert!(firm_yes("make it", ConfirmKind::Create));
        assert!(firm_yes("send", ConfirmKind::Send));
        assert!(!firm_yes("send", ConfirmKind::Answer));
        assert!(firm_yes("send that", ConfirmKind::Answer));
        assert!(firm_yes("send it", ConfirmKind::Answer));
    }

    #[test]
    fn firm_yes_is_strict() {
        assert!(firm_yes("Yes!", ConfirmKind::Run));
        assert!(firm_yes("  YES, please ", ConfirmKind::Run));
        for weak in [
            "okay",
            "ok",
            "OK.",
            "sure",
            "right",
            "correct",
            "that's right",
            "thats right",
            "one",
            "first",
            "the first one",
            "yes but wait",
            "",
            "no",
            "deny it please no",
        ] {
            for kind in ConfirmKind::ALL {
                assert!(!firm_yes(weak, kind), "{kind:?}: {weak}");
            }
            // the weak ones are still a yes where no confirmation waits
        }
        assert_eq!(quick("okay", &[]), Some(Quick::Yes));
        assert_eq!(quick("sure", &[]), Some(Quick::Yes));
    }

    #[test]
    fn okay_counts_only_alone() {
        assert_eq!(quick("okay", &[]), Some(Quick::Yes));
        assert_eq!(quick("OK.", &[]), Some(Quick::Yes));
        assert_eq!(quick("ok please", &[]), Some(Quick::Yes));
        assert_eq!(quick("okay sage", &[]), Some(Quick::Yes));
        assert_eq!(quick("please", &[]), None);
        assert_eq!(quick("okay but wait", &[]), None);
        assert_eq!(quick("um", &[]), None);
        assert_eq!(quick("hey sage", &[]), None);
        assert_eq!(quick("", &[]), None);
    }

    #[test]
    fn whole_utterance_only() {
        assert_eq!(quick("yes but use the other server", &[]), None);
        assert_eq!(quick("stop the backup sol", &[]), None);
        assert_eq!(quick("no idea what you mean", &[]), None);
        let o = opts(&["A", "B"]);
        assert_eq!(quick("the first thing I want is a report", &o), None);
        assert_eq!(quick("stop the backup sol", &o), None);
    }

    #[test]
    fn pick_by_number_position_and_name() {
        let o = opts(&["Staging server", "Production", "Test box"]);
        for form in [
            "one",
            "first",
            "the first one",
            "number one",
            "1",
            "option one",
            "Hey Sage, the first one please",
        ] {
            assert_eq!(quick(form, &o), Some(Quick::Pick(0)), "{form}");
        }
        assert_eq!(quick("second", &o), Some(Quick::Pick(1)));
        assert_eq!(quick("number 3", &o), Some(Quick::Pick(2)));
        assert_eq!(quick("option three", &o), Some(Quick::Pick(2)));
        assert_eq!(quick("the last one", &o), Some(Quick::Pick(2)));
        assert_eq!(quick("last", &o), Some(Quick::Pick(2)));
        assert_eq!(quick("staging", &o), Some(Quick::Pick(0)));
        assert_eq!(quick("Staging server.", &o), Some(Quick::Pick(0)));
        assert_eq!(quick("production", &o), Some(Quick::Pick(1)));
        assert_eq!(quick("test box please", &o), Some(Quick::Pick(2)));
        // no options offered: nothing to pick
        assert_eq!(quick("the first one", &[]), None);
        assert_eq!(quick("last", &[]), None);
        // yes and no stay yes and no
        let yn = opts(&["Yes", "No"]);
        assert_eq!(quick("yes", &yn), Some(Quick::Yes));
        assert_eq!(quick("no", &yn), Some(Quick::No));
        assert_eq!(quick("first", &yn), Some(Quick::Pick(0)));
        // a bare filler word never picks by name
        assert_eq!(quick("the", &opts(&["The server"])), None);
    }

    #[test]
    fn pick_out_of_range_is_none() {
        let o = opts(&["A thing", "B thing"]);
        assert_eq!(quick("third", &o), None);
        assert_eq!(quick("number nine", &o), None);
        assert_eq!(quick("5", &o), None);
        assert_eq!(quick("two", &o), Some(Quick::Pick(1)));
    }

    #[test]
    fn ambiguous_name_is_none() {
        let o = opts(&["Staging server", "Staging database"]);
        assert_eq!(quick("staging", &o), None);
        assert_eq!(quick("staging database", &o), Some(Quick::Pick(1)));
        assert_eq!(quick("database", &o), Some(Quick::Pick(1)));
        // an option that is exactly what was said wins over runs of others
        let o = opts(&["Staging", "Staging server"]);
        assert_eq!(quick("staging", &o), Some(Quick::Pick(0)));
        assert_eq!(quick("staging server", &o), Some(Quick::Pick(1)));
        // two options with the same text are no pick
        let o = opts(&["Staging", "staging!", "Staging server"]);
        assert_eq!(quick("staging", &o), None);
        assert_eq!(quick("nothing like it", &o), None);
    }

    #[test]
    fn exact_name_wins_over_position_words() {
        let o = opts(&["Second", "First"]);
        assert_eq!(quick("first", &o), Some(Quick::Pick(1)));
        assert_eq!(quick("second", &o), Some(Quick::Pick(0)));
        // a position word that names no option still counts as a position
        assert_eq!(quick("the first one", &o), Some(Quick::Pick(0)));
        let o = opts(&["Last resort", "One"]);
        assert_eq!(quick("one", &o), Some(Quick::Pick(1)));
        // "last" is the last position: "Last resort" is only a run of it
        assert_eq!(quick("last", &o), Some(Quick::Pick(1)));
        let o = opts(&["Last", "Other"]);
        assert_eq!(quick("last", &o), Some(Quick::Pick(0)));
    }

    #[test]
    fn short_or_phrase_words_pick_nothing() {
        let o = opts(&["Do not deploy", "Ship it"]);
        assert_eq!(quick("do", &o), None);
        assert_eq!(quick("not", &o), None);
        assert_eq!(quick("it", &o), None);
        assert_eq!(quick("deploy", &o), Some(Quick::Pick(0)));
        assert_eq!(quick("not deploy", &o), Some(Quick::Pick(0)));
        assert_eq!(quick("ship", &o), Some(Quick::Pick(1)));
        // the whole name still picks, however short its words
        assert_eq!(quick("do not deploy", &o), Some(Quick::Pick(0)));
        // yes, no, stop, cancel and repeat come before any name
        let o = opts(&["No deploy", "Deploy"]);
        assert_eq!(quick("no", &o), Some(Quick::No));
        let o = opts(&["Stop", "Go"]);
        assert_eq!(quick("stop", &o), Some(Quick::Stop));
        let o = opts(&["Go ahead now", "Wait"]);
        assert_eq!(quick("go ahead", &o), Some(Quick::Yes));
        assert_eq!(quick("go", &o), None);
    }
}
