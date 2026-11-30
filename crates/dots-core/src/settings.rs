//! App settings, stored in the `settings` table as one JSON value per key (spec §3).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::auto_model::AutoModels;
use crate::model::{check_endpoint_url, TriggerKind, MAX_QUIET_LIMIT_SECS, MIN_QUIET_LIMIT_SECS};
use crate::models::DEFAULT_CLAUDE_MODEL;
use crate::store::Store;
use crate::{Error, Result};

/// The `claude` CLI version the stream-json parser and the permission flow were last checked
/// against. A different installed version shows a warning until it is marked as tested.
pub const TESTED_CLAUDE_VERSION: &str = "2.1.295";
pub const MAX_CONCURRENT_RUNS: usize = 16;
/// The longest global instructions, in bytes (context library spec section 2).
pub const MAX_GLOBAL_INSTRUCTIONS: usize = 32 * 1024;
/// The most days `auto_archive_days` takes (ten years).
pub const MAX_AUTO_ARCHIVE_DAYS: u32 = 3650;
/// The words when a hold share is out of bounds (usage and limits spec section 4).
pub const SHARE_RULE: &str = "A share is 10 to 100%, in steps of 5.";
/// The shortcut that opens Open Dot until the person picks another.
pub const DEFAULT_VOICE_HOTKEY: &str = "CmdOrCtrl+Shift+Space";
/// The highest voice id: there are ten voices.
pub const MAX_VOICE_ID: u8 = 9;
pub const MIN_VOICE_SPEED: f32 = 0.8;
pub const MAX_VOICE_SPEED: f32 = 1.4;
/// The longest microphone or speaker id, in bytes.
pub const MAX_DEVICE_ID: usize = 256;

// Which runs Open Sage tells of aloud when they end (`voice_done_notices`). `Off`: none.
// `Mine`: the runs the person started (a message in the chat, **Run now**, a run that goes on
// after an approval). `All`: every run, scheduled ones included. A run the person handed over
// by voice is told of whatever this says.
str_enum!(DoneNotices {
    Off => "off",
    Mine => "mine",
    All => "all",
});

/// What the person started, until they pick another.
impl Default for DoneNotices {
    fn default() -> Self {
        DoneNotices::Mine
    }
}

impl DoneNotices {
    /// Whether a run that `trigger` started is told of when it ends.
    pub fn tells(self, trigger: TriggerKind) -> bool {
        match self {
            DoneNotices::Off => false,
            DoneNotices::Mine => matches!(
                trigger,
                TriggerKind::Chat | TriggerKind::Manual | TriggerKind::Resume
            ),
            DoneNotices::All => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub port: u16,
    pub max_concurrent_runs: usize,
    /// `None` searches PATH.
    pub claude_path: Option<String>,
    pub tested_claude_version: String,
    pub local_endpoints: Vec<String>,
    pub autostart: bool,
    /// Keep this PC from sleeping on its own while a workflow needs Sage (always-on workflows
    /// spec section 3). Off by default: it costs power.
    pub keep_awake: bool,
    pub schedules_paused: bool,
    /// The text every dot's first prompt starts with, unless the dot switches it off.
    pub global_instructions: String,
    /// A dot's note shows a notification (check-ins spec section 10). A question always does.
    pub notify_on_notes: bool,
    /// The Microsoft Edge that dots browse with (browser spec section 6). `None` uses the one
    /// installed under Program Files.
    pub edge_path: Option<String>,
    /// Background Claude runs wait while the account's Claude usage is at or above a share
    /// (usage and limits spec section 4).
    pub hold_enabled: bool,
    /// The 5-hour window's share, in percent (10 to 100, in steps of 5).
    pub hold_share_five_hour: u8,
    /// The weekly window's share, in percent (10 to 100, in steps of 5).
    pub hold_share_weekly: u8,
    /// Dots installs a downloaded update by itself when idle (updates UI spec section 4.2).
    pub auto_install_updates: bool,
    /// The vault entry holding the GitHub token Dots publishes with (updates UI spec section
    /// 5.1); `None` when this Dots does not publish.
    pub publish_token: Option<String>,
    /// How long a run may go without output before the watchdog stops it, unless the dot sets
    /// its own (stuck-run watchdog spec section 4.3). 60 to 86400.
    pub quiet_limit_secs: u64,
    /// A topic idle for this many days is archived (topic tools spec section 3.3); 0 never.
    pub auto_archive_days: u32,
    /// The model a new Claude dot starts with (model switcher spec section 2.2). Existing dots
    /// keep their own.
    pub default_model: String,
    /// "Answer from my phone" (phone view spec section 2): a listener on this PC's private
    /// network addresses serves the Inbox to paired phones. Off by default; applies at once.
    pub phone_enabled: bool,
    /// The phone view's port, not the local server's.
    pub phone_port: u16,
    /// Every Claude run's final answer gets a quick automatic check before it reaches the
    /// person (result check spec section 5); a dot can turn it off for itself.
    pub check_results: bool,
    /// The Claude model the result check uses: the cheapest by default.
    pub checker_model: String,
    /// After a run that did some work, Sage saves what it learned as memories with one small
    /// model call (memory spec section 8). On by default; off, no run is captured.
    pub memory_capture: bool,
    /// The Claude model Open Dot, the voice assistant, thinks with: a fast one by default.
    pub open_dot_model: String,
    /// Open Dot listens and speaks (Open Dot design spec section 10). Off by default; with it
    /// off nothing voice-related runs.
    pub voice_enabled: bool,
    /// Which of the ten voices speaks, 0 to 9.
    pub voice_id: u8,
    /// How fast the voice speaks, 0.8 to 1.4 (1.0 is the voice's own pace).
    pub voice_speed: f32,
    /// The global shortcut that opens Open Dot, in Tauri's accelerator form; empty is none.
    pub voice_hotkey: String,
    /// "Hey Dot" opens Open Dot without the hotkey.
    pub voice_wake_phrase: bool,
    /// Talking over Open Dot stops it speaking.
    pub voice_interrupt_by_talking: bool,
    /// A soft tone plays when Open Dot starts listening from rest (hotkey, click, tray or
    /// "Hey Dot"); not on a follow-up or after an interruption.
    pub voice_tone: bool,
    /// Open Sage may run a command on this computer for what its other acts cannot do. It
    /// always shows the command and waits for a spoken yes; off, it never offers one.
    pub open_dot_commands: bool,
    /// The microphone's device id; `None` is the system's default.
    pub voice_mic: Option<String>,
    /// The speaker's device id; `None` is the system's default.
    pub voice_speaker: Option<String>,
    /// Open Dot says notices (a question waiting, a run that ended) aloud while it is idle.
    pub voice_notices: bool,
    /// The notice of an approval is its question, said aloud, and the answer is listened
    /// for: "Research wants to use Bash on git status. Say approve to allow it, or no to leave it.". Only with
    /// `voice_notices` on, and only for an approval that could be decided by voice anyway
    /// (not private, and short enough to be said in full). Off, a notice only says that an
    /// approval waits.
    pub voice_ask_approvals: bool,
    /// Which runs Open Sage tells of aloud when they end. A run the person handed over by
    /// voice is told of whatever this says: they asked aloud.
    pub voice_done_notices: DoneNotices,
    /// The most every dot together may spend in a local day, in estimated API USD (spend caps
    /// design); `None` is no cap.
    pub spend_daily_usd: Option<f64>,
    /// The most tokens (in + out) every dot together may use in a local day; `None` is no cap.
    pub spend_daily_tokens: Option<u64>,
    /// The most every dot together may spend in a local calendar month, in estimated API USD.
    pub spend_monthly_usd: Option<f64>,
    /// The model of each size Auto picks from (auto model spec section 3).
    pub auto_models: AutoModels,
    /// When a Claude session is compacted or started fresh, unless its dot has rules of its
    /// own (context rules spec section 4).
    pub context_rules: crate::context_rules::ContextRules,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            port: 47321,
            max_concurrent_runs: 2,
            claude_path: None,
            tested_claude_version: TESTED_CLAUDE_VERSION.to_string(),
            local_endpoints: Vec::new(),
            autostart: true,
            keep_awake: false,
            schedules_paused: false,
            global_instructions: String::new(),
            notify_on_notes: true,
            edge_path: None,
            hold_enabled: true,
            hold_share_five_hour: 60,
            hold_share_weekly: 70,
            auto_install_updates: false,
            publish_token: None,
            quiet_limit_secs: 600,
            auto_archive_days: 30,
            default_model: DEFAULT_CLAUDE_MODEL.to_string(),
            phone_enabled: false,
            phone_port: crate::phone::DEFAULT_PORT,
            check_results: true,
            checker_model: crate::result_check::DEFAULT_CHECKER_MODEL.to_string(),
            memory_capture: true,
            open_dot_model: crate::open_dot::think::DEFAULT_MODEL.to_string(),
            voice_enabled: false,
            voice_id: 0,
            voice_speed: 1.0,
            voice_hotkey: DEFAULT_VOICE_HOTKEY.to_string(),
            voice_wake_phrase: false,
            voice_interrupt_by_talking: false,
            voice_tone: true,
            open_dot_commands: true,
            voice_mic: None,
            voice_speaker: None,
            voice_notices: false,
            voice_ask_approvals: false,
            voice_done_notices: DoneNotices::default(),
            spend_daily_usd: None,
            spend_daily_tokens: None,
            spend_monthly_usd: None,
            auto_models: AutoModels::default(),
            context_rules: crate::context_rules::ContextRules::default(),
        }
    }
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        let invalid = |m: &str| Err(Error::Invalid(m.to_string()));
        if self.port == 0 {
            return invalid("port must be between 1 and 65535");
        }
        if !(1..=MAX_CONCURRENT_RUNS).contains(&self.max_concurrent_runs) {
            return invalid("max_concurrent_runs must be between 1 and 16");
        }
        if let Some(path) = &self.claude_path {
            if path.trim().is_empty() {
                return invalid("claude_path must not be empty (leave it unset to search PATH)");
            }
            check_plain_text("claude_path", path)?;
        }
        // Dots runs this program too, so it is confirmed and shown as `claude_path` is.
        if let Some(path) = &self.edge_path {
            if path.trim().is_empty() {
                return invalid(
                    "edge_path must not be empty (leave it unset to use the installed Microsoft Edge)",
                );
            }
            check_plain_text("edge_path", path)?;
        }
        if self.tested_claude_version.trim().is_empty() {
            return invalid("tested_claude_version must not be empty");
        }
        for url in &self.local_endpoints {
            check_endpoint_url(url)?;
        }
        if self.global_instructions.len() > MAX_GLOBAL_INSTRUCTIONS {
            return invalid("global_instructions must be at most 32 KB");
        }
        let share_ok = |s: u8| (10..=100).contains(&s) && s.is_multiple_of(5);
        if !share_ok(self.hold_share_five_hour) || !share_ok(self.hold_share_weekly) {
            return invalid(SHARE_RULE);
        }
        if !(MIN_QUIET_LIMIT_SECS..=MAX_QUIET_LIMIT_SECS).contains(&self.quiet_limit_secs) {
            return invalid("quiet_limit_secs must be between 60 and 86400");
        }
        if self.auto_archive_days > MAX_AUTO_ARCHIVE_DAYS {
            return invalid("auto_archive_days must be between 0 and 3650");
        }
        if self.default_model.trim().is_empty() {
            return invalid("default_model must not be empty");
        }
        if self.phone_port == 0 {
            return invalid("phone_port must be between 1 and 65535");
        }
        if self.phone_port == self.port {
            return invalid("phone_port must differ from the local server's port");
        }
        if self.checker_model.trim().is_empty() {
            return invalid("checker_model must not be empty");
        }
        if self.open_dot_model.trim().is_empty() {
            return invalid("open_dot_model must not be empty");
        }
        self.validate_voice()?;
        crate::spend::GlobalCaps::from(self).validate()?;
        self.auto_models.validate()?;
        self.context_rules.validate()?;
        Ok(())
    }

    fn validate_voice(&self) -> Result<()> {
        let invalid = |m: &str| Err(Error::Invalid(m.to_string()));
        if self.voice_id > MAX_VOICE_ID {
            return invalid("Pick one of the ten voices.");
        }
        if !(self.voice_speed.is_finite()
            && (MIN_VOICE_SPEED..=MAX_VOICE_SPEED).contains(&self.voice_speed))
        {
            return invalid("Speaking speed must be between 0.8 and 1.4.");
        }
        if !hotkey_shape_ok(&self.voice_hotkey) {
            return invalid(
                "voice_hotkey must be empty or a shortcut such as CmdOrCtrl+Shift+Space",
            );
        }
        for (field, id) in [
            ("voice_mic", &self.voice_mic),
            ("voice_speaker", &self.voice_speaker),
        ] {
            if id.as_ref().is_some_and(|id| id.len() > MAX_DEVICE_ID) {
                return Err(Error::Invalid(format!("{field} must be at most 256 bytes")));
            }
        }
        Ok(())
    }

    /// Whether moving from `self` (what the running app started with) to `next` needs a
    /// restart: the port, concurrency and `claude` path are fixed when the runtime starts.
    pub fn restart_required(&self, next: &Settings) -> bool {
        self.port != next.port
            || self.max_concurrent_runs != next.max_concurrent_runs
            || self.claude_path != next.claude_path
    }
}

/// The shape of a shortcut, not whether the system takes it (the app parses it for real): one
/// to four tokens joined by `+`, none empty or holding a space, the last one a key rather than a
/// modifier. Empty is no shortcut.
fn hotkey_shape_ok(hotkey: &str) -> bool {
    if hotkey.is_empty() {
        return true;
    }
    let tokens: Vec<&str> = hotkey.split('+').collect();
    let Some(last) = tokens.last() else {
        return false;
    };
    tokens.len() <= 4
        && tokens
            .iter()
            .all(|t| !t.is_empty() && !t.chars().any(char::is_whitespace))
        && !MODIFIERS.iter().any(|m| m.eq_ignore_ascii_case(last))
}

/// The modifier names Tauri's accelerators take.
const MODIFIERS: &[&str] = &[
    "Ctrl",
    "Control",
    "Alt",
    "Option",
    "Shift",
    "Super",
    "Cmd",
    "Command",
    "CmdOrCtrl",
    "CmdOrControl",
    "CommandOrCtrl",
    "CommandOrControl",
];

/// Refuses a value with a character that would show it as something other than it is. The
/// user confirms `claude_path` by reading it in a native dialog (spec §12), and that only works
/// if every character is seen, in the order it is stored. Three rules, named in the error with
/// the character and its position (counted from 1):
///
/// - no control characters, and no line or paragraph separator: a tab or a line break splits
///   the value or pushes a part of it out of sight;
/// - no format characters: they have no width, and some turn the text around them (U+202E
///   shows `exe.edualc` as `claude.exe`);
/// - no other character that draws nothing (see `is_ignorable_or_blank`): a path with one reads
///   like the path without it.
///
/// Letters of any script, spaces and the look-alikes of a space pass: a name that reads like
/// another one is not hidden, and no list of characters can rule that out.
pub(crate) fn check_plain_text(field: &str, value: &str) -> Result<()> {
    for (i, c) in value.chars().enumerate() {
        let rule = if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            "control characters such as a tab or a line break"
        } else if is_format_char(c) || is_ignorable_or_blank(c) {
            "invisible or text-direction characters"
        } else {
            continue;
        };
        return Err(Error::Invalid(format!(
            "{field} must not contain {rule} (found U+{:04X} at character {})",
            c as u32,
            i + 1
        )));
    }
    Ok(())
}

/// Unicode general category Cf (format), which holds the zero-width characters, the byte order
/// mark, the soft hyphen, the tag characters and every bidirectional control. `std` knows only
/// the control category, so the ranges are listed here (Unicode 15.0; the code points not
/// assigned yet inside U+2060..U+206F and U+E0000..U+E007F are included).
fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{600}'..='\u{605}'
            | '\u{61c}'
            | '\u{6dd}'
            | '\u{70f}'
            | '\u{890}'..='\u{891}'
            | '\u{8e2}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

/// The characters that draw nothing and are not in category Cf: the rest of Unicode's
/// `Default_Ignorable_Code_Point` set (the combining grapheme joiner, the variation selectors,
/// the Hangul and Mongolian fillers and free variation selectors, the Khmer inherent vowels, the
/// unassigned code points among the specials and tags) and the blank braille pattern U+2800,
/// which `trim` keeps. A path with one reads in the dialog like the path without it, so it
/// could name another program than the one the user sees.
fn is_ignorable_or_blank(c: char) -> bool {
    matches!(
        c,
        '\u{34f}'
            | '\u{115f}'..='\u{1160}'
            | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180d}'
            | '\u{180f}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fff8}'
            | '\u{e0080}'..='\u{e0fff}'
    )
}

/// Reads the settings of the database in `data_dir` (created if missing) and closes that
/// store again, so the app can build its start configuration before the runtime opens it.
pub async fn load(data_dir: &Path) -> Result<Settings> {
    let store = Store::open(&data_dir.join(crate::store::DB_FILE)).await?;
    let settings = store.get_settings().await;
    store.close().await;
    settings
}
