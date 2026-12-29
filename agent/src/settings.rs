//! The user's settings: one file, `settings.json`, in the config directory, and one shared
//! object that gives the current values to the other parts of the agent.
//!
//! The file is user-only (`0600` from the first byte) and is replaced in one step by
//! `host::write_private`: the new content goes to a user-only temporary file in the same
//! directory, then the temporary file is renamed over the old one. A crash in between leaves
//! the old file as it was.
//!
//! Errors carry fixed texts only. A rejected `settings-set` request holds the API key, so
//! no error ever repeats any part of the request.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

pub use chat_core::model::Model;
use chat_core::model::{check_base_url, check_key, key_header_name};
use connectors::ScreenText;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::allowed::{Allowed, AllowedUpdate, Reads, Seen};
use crate::ipc::absolute_env_path;
use crate::model::{ClaudeModelName, Flow};

/// Settings file name inside the `construct` config directory.
pub const FILE_NAME: &str = "settings.json";
/// Format version written into the file.
pub const VERSION: u32 = 1;

/// The tools whose sessions are read, by the name their sessions carry in the store.
pub const TOOLS: [&str; 4] = ["claude-code", "codex", "chatgpt", connectors::CLAUDE_APP];

/// The switch of every source, by its field name in [`Collection`] (every field but `enabled`),
/// in the order the first-start question lists them. A test keeps it equal to those fields, so a
/// switch added to [`Collection`] has to be added here, and the question asks about it.
pub const SWITCHES: [&str; 5] = ["claude_code", "codex", "chatgpt", "claude_app", "screen"];

/// What the readers collect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredCollection")]
// One flag per switch: these are the field names of the settings file and of the answer.
#[allow(clippy::struct_excessive_bools)]
pub struct Collection {
    pub enabled: bool,
    pub claude_code: bool,
    pub codex: bool,
    /// The chats of the ChatGPT app.
    pub chatgpt: bool,
    /// The chats and Cowork sessions of the Claude app.
    pub claude_app: bool,
    /// The screen samples (see `screen`): off until the person switches them on.
    pub screen: bool,
    /// When a pause of all collection ends by itself, in UTC. Kept only while `enabled` is off,
    /// and only when the pause was asked with a time; every other change of `enabled` clears it.
    #[serde(
        with = "time::serde::rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub resume_at: Option<OffsetDateTime>,
}

impl Default for Collection {
    fn default() -> Self {
        Self {
            enabled: true,
            claude_code: true,
            codex: true,
            chatgpt: true,
            claude_app: true,
            screen: false,
            resume_at: None,
        }
    }
}

/// The switches as a settings file holds them; one the file lacks takes its default, and a value
/// that is not a boolean makes the file unreadable. A file written before the ChatGPT app had a
/// switch of its own collected its chats with Codex, so there the Codex switch answers for it: a
/// person who turned Codex off does not start collecting ChatGPT chats.
#[derive(Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
struct StoredCollection {
    enabled: bool,
    claude_code: bool,
    codex: bool,
    #[serde(deserialize_with = "present_bool")]
    chatgpt: Option<bool>,
    claude_app: bool,
    screen: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    resume_at: Option<OffsetDateTime>,
}

impl Default for StoredCollection {
    fn default() -> Self {
        let c = Collection::default();
        Self {
            enabled: c.enabled,
            claude_code: c.claude_code,
            codex: c.codex,
            chatgpt: None,
            claude_app: c.claude_app,
            screen: c.screen,
            resume_at: c.resume_at,
        }
    }
}

/// A boolean that the file has; `null` is no boolean.
fn present_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    bool::deserialize(d).map(Some)
}

impl From<StoredCollection> for Collection {
    fn from(stored: StoredCollection) -> Self {
        Self {
            enabled: stored.enabled,
            claude_code: stored.claude_code,
            codex: stored.codex,
            chatgpt: stored.chatgpt.unwrap_or(stored.codex),
            claude_app: stored.claude_app,
            screen: stored.screen,
            resume_at: stored.resume_at,
        }
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // the signature `skip_serializing_if` wants
fn is_false(value: &bool) -> bool {
    !*value
}

/// What the chat runs on. Kept here, not in `chat_core`'s `Model`, which the phone shares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Harness {
    /// The person's own model (address, name, key).
    #[default]
    Model,
    /// The Claude Code that is signed in on this computer.
    ClaudeCode,
}

impl Harness {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::ClaudeCode => "claude-code",
        }
    }
}

/// The harness as the file holds it: a value this version does not know (another name, or no
/// string at all) reads as the model, so the file stays readable.
fn lenient_harness<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Harness, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// The Claude Code model the person chose for a flow; a flow left out runs on its default.
type FlowModels = BTreeMap<Flow, ClaudeModelName>;

/// The models as the file holds them: an entry this version does not know (another flow, another
/// model, or no string at all) is left out, so the file stays readable.
fn lenient_models<'de, D: serde::Deserializer<'de>>(d: D) -> Result<FlowModels, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    let Some(entries) = value.as_object() else {
        return Ok(FlowModels::new());
    };
    Ok(entries
        .iter()
        .filter_map(|(flow, model)| {
            let flow = serde_json::from_value(serde_json::Value::from(flow.as_str())).ok()?;
            Some((flow, serde_json::from_value(model.clone()).ok()?))
        })
        .collect())
}

/// What the agent's own calls on Claude Code may cost in an hour, in dollars: a finite number, 0 or
/// more. 0 is no cap.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
struct SpendCap(f64);

// The number is finite, so it equals itself.
impl Eq for SpendCap {}

impl TryFrom<f64> for SpendCap {
    type Error = &'static str;

    fn try_from(dollars: f64) -> Result<Self, Self::Error> {
        if dollars.is_finite() && dollars >= 0.0 {
            Ok(Self(dollars))
        } else {
            Err("the spend cap is not a number of dollars, 0 or more")
        }
    }
}

impl From<SpendCap> for f64 {
    fn from(cap: SpendCap) -> Self {
        cap.0
    }
}

impl SpendCap {
    #[allow(clippy::trivially_copy_pass_by_ref)] // the signature `skip_serializing_if` wants
    fn is_off(&self) -> bool {
        self.0 == 0.0
    }
}

/// The cap as the file holds it: a value that is no number of dollars, 0 or more, reads as no cap,
/// so the file stays readable.
fn lenient_spend_cap<'de, D: serde::Deserializer<'de>>(d: D) -> Result<SpendCap, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// The chat's settings, the Claude Code model of each flow of the agent, and the cap on what the
/// agent's background work may spend on Claude Code.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Chat {
    #[serde(deserialize_with = "lenient_harness")]
    harness: Harness,
    #[serde(
        deserialize_with = "lenient_models",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    models: FlowModels,
    #[serde(
        deserialize_with = "lenient_spend_cap",
        skip_serializing_if = "SpendCap::is_off"
    )]
    spend_cap_usd_per_hour: SpendCap,
}

impl Chat {
    /// The Claude Code model of `flow`: the person's choice, or the flow's default.
    fn model_of(&self, flow: Flow) -> ClaudeModelName {
        self.models
            .get(&flow)
            .copied()
            .unwrap_or_else(|| flow.default_model())
    }
}

/// The mean time between two screenshots, in seconds, when the file has none.
pub const DEFAULT_SCREENSHOT_MEAN_SECONDS: u64 = 60;
/// The shortest and the longest mean time between two screenshots, in seconds, that is used:
/// a value of the file outside them is held to the nearer one.
pub const SCREENSHOT_MEAN_SECONDS: std::ops::RangeInclusive<u64> = 10..=3600;

/// The screenshots' settings. They are not in the answer and not changed over the socket: the
/// file is the config.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Screenshots {
    /// The mean time between two screenshots, in seconds.
    #[serde(deserialize_with = "lenient_mean")]
    mean_seconds: u64,
}

impl Default for Screenshots {
    fn default() -> Self {
        Self {
            mean_seconds: DEFAULT_SCREENSHOT_MEAN_SECONDS,
        }
    }
}

/// The mean as the file holds it: a value that is no whole number of seconds reads as the default,
/// so the file stays readable.
fn lenient_mean<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value.as_u64().unwrap_or(DEFAULT_SCREENSHOT_MEAN_SECONDS))
}

/// The mean time between two reads of a window that stays in front, in seconds, when the file has
/// none.
pub const DEFAULT_SCREEN_TEXT_MEAN_SECONDS: u64 = 30;
/// The shortest and the longest mean time between two reads of a window, in seconds, that is used.
pub const SCREEN_TEXT_MEAN_SECONDS: std::ops::RangeInclusive<u64> = 5..=3600;
/// How long a window has to stay in front before it is read, in seconds, when the file has none.
pub const DEFAULT_SCREEN_TEXT_HOLD_SECONDS: u64 = 5;
/// The shortest and the longest hold that is used.
pub const SCREEN_TEXT_HOLD_SECONDS: std::ops::RangeInclusive<u64> = 1..=300;

/// The settings of the reads of the window text. Like the screenshots', they are not in the answer
/// and not changed over the socket: the file is the config.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct ScreenTextTimes {
    /// The mean time between two reads of a window that stays in front, in seconds.
    #[serde(deserialize_with = "lenient_screen_text_mean")]
    mean_seconds: u64,
    /// How long a window has to stay in front before it is read, in seconds.
    #[serde(deserialize_with = "lenient_screen_text_hold")]
    hold_seconds: u64,
}

impl Default for ScreenTextTimes {
    fn default() -> Self {
        Self {
            mean_seconds: DEFAULT_SCREEN_TEXT_MEAN_SECONDS,
            hold_seconds: DEFAULT_SCREEN_TEXT_HOLD_SECONDS,
        }
    }
}

/// A whole number of seconds as the file holds it; anything else reads as `default`, so the file
/// stays readable.
fn lenient_seconds<'de, D: serde::Deserializer<'de>>(d: D, default: u64) -> Result<u64, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(value.as_u64().unwrap_or(default))
}

fn lenient_screen_text_mean<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    lenient_seconds(d, DEFAULT_SCREEN_TEXT_MEAN_SECONDS)
}

fn lenient_screen_text_hold<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    lenient_seconds(d, DEFAULT_SCREEN_TEXT_HOLD_SECONDS)
}

/// The content of the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    version: u32,
    model: Model,
    chat: Chat,
    collection: Collection,
    screenshots: Screenshots,
    screen_text: ScreenTextTimes,
    /// The applications, websites and chats the person allows to be read. Its own field, not in
    /// [`Collection`], which is `Copy` and whose fields the switches and the first-start question
    /// list.
    reads: Allowed,
    /// Set when the file was unreadable and the agent started with collection off; cleared when
    /// the user sets `collection.enabled`. The app shows an information badge while it is set.
    #[serde(skip_serializing_if = "is_false")]
    recovered: bool,
    /// Set once the person has answered the first-start question, whatever the answer. Until
    /// then nothing is collected, whatever the switches say; a file without it has not been
    /// answered.
    answered: bool,
    /// When the person answered the first-start question (UTC RFC 3339), noted wherever the answer
    /// is saved. A prompt typed before it is history, never live (see `manage`). A file recovered
    /// from an unreadable one holds the moment of the recovery. None in a file answered before
    /// the time was kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    answered_at: Option<String>,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            version: VERSION,
            model: Model::default(),
            chat: Chat::default(),
            collection: Collection::default(),
            screenshots: Screenshots::default(),
            screen_text: ScreenTextTimes::default(),
            reads: Allowed::default(),
            recovered: false,
            answered: false,
            answered_at: None,
        }
    }
}

impl Data {
    /// What the agent starts with when the file could not be read: nothing is collected until
    /// the user switches collection on again, because the unreadable file may have held an off switch.
    /// It counts as answered, collection off: what is written until the switch goes on again is
    /// dropped, as it is whenever collection is off, not kept for later as before an answer. The
    /// moment of the answer was in the lost file, so the recovery stands for it: no prompt typed
    /// before it is ever live.
    fn unreadable() -> Self {
        Self {
            collection: Collection {
                enabled: false,
                ..Collection::default()
            },
            recovered: true,
            answered: true,
            answered_at: OffsetDateTime::now_utc().format(&Rfc3339).ok(),
            ..Self::default()
        }
    }
}

/// Why a settings request was refused. The texts are fixed on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The request is not the JSON object this command takes.
    InvalidRequest,
    /// The model address is not an `https` address, nor `http` on `localhost` or `127.0.0.1`,
    /// or it has a user name or password in it.
    InvalidBaseUrl,
    /// The key has a control character, or a key and `remove_key` came together.
    InvalidKey,
    /// The name of the key's header is not a legal header name.
    InvalidKeyHeader,
    /// The resume time is not in the future, is more than 7 days ahead, is not an RFC 3339 time,
    /// does not come with `enabled` set to `false`, or comes before the first-start question is
    /// answered.
    InvalidResumeTime,
    /// The file could not be written.
    Storage,
}

impl Error {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Error::InvalidRequest => "invalid settings request",
            Error::InvalidBaseUrl => {
                "base_url must be an https address, or http on localhost or 127.0.0.1, without a user name or password"
            }
            Error::InvalidKey => "invalid api_key",
            Error::InvalidKeyHeader => "invalid key_header",
            Error::InvalidResumeTime => "the resume time is not valid",
            Error::Storage => "the settings file could not be written",
        }
    }
}

impl From<chat_core::model::Error> for Error {
    fn from(error: chat_core::model::Error) -> Self {
        match error {
            chat_core::model::Error::InvalidBaseUrl => Error::InvalidBaseUrl,
            chat_core::model::Error::InvalidKey => Error::InvalidKey,
            chat_core::model::Error::InvalidKeyHeader => Error::InvalidKeyHeader,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::error::Error for Error {}

/// The fields a `settings-set` request may change. Anything not listed is refused.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Update {
    model: Option<ModelUpdate>,
    chat: Option<ChatUpdate>,
    collection: Option<CollectionUpdate>,
    /// The applications, websites and chats allowed to be read.
    reads: Option<AllowedUpdate>,
    /// `true` records the person's answer to the first-start question, in the same step as the
    /// switches it came with. An answer cannot be taken back, so `false` is refused.
    answered: Option<bool>,
    /// Set only by [`Update::resume`], never read from a request: the timed pause this update ends.
    #[serde(skip)]
    resume: Option<Resume>,
}

/// The end of a timed pause, as the resume thread asks for it: the resume time it found due, and
/// the time it found it at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Resume {
    expected: OffsetDateTime,
    now: OffsetDateTime,
}

impl Resume {
    /// Whether the pause it ends is still the one in `collection`: collection is off, the resume
    /// time is the one expected, and it has come. A pause changed meanwhile (switched, cleared,
    /// given a new time, or switched off by an erasure) is not ended.
    fn holds(self, collection: &Collection) -> bool {
        !collection.enabled
            && collection.resume_at == Some(self.expected)
            && self.expected <= self.now
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct ChatUpdate {
    harness: Option<Harness>,
    /// The flows whose model changes; the others keep theirs.
    models: Option<FlowModels>,
    /// Dollars per hour; 0 takes the cap off.
    spend_cap_usd_per_hour: Option<SpendCap>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct ModelUpdate {
    base_url: Option<String>,
    model: Option<String>,
    api_key: Option<String>,
    key_header: Option<String>,
    remove_key: bool,
}

impl fmt::Debug for ModelUpdate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelUpdate")
            .field("base_url", &self.base_url)
            .field("model", &self.model)
            .field("api_key_set", &self.api_key.is_some())
            .field("key_header", &self.key_header)
            .field("remove_key", &self.remove_key)
            .finish()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct CollectionUpdate {
    enabled: Option<bool>,
    claude_code: Option<bool>,
    codex: Option<bool>,
    chatgpt: Option<bool>,
    claude_app: Option<bool>,
    screen: Option<bool>,
    resume_at: Option<String>,
}

impl Update {
    /// The update that ends the timed pause with the resume time `expected`, found due at `now`:
    /// it switches collection on, and only while that pause is still the one saved. Otherwise it
    /// changes nothing and is no error.
    #[must_use]
    pub fn resume(expected: OffsetDateTime, now: OffsetDateTime) -> Self {
        Self {
            collection: Some(CollectionUpdate {
                enabled: Some(true),
                ..CollectionUpdate::default()
            }),
            resume: Some(Resume { expected, now }),
            ..Self::default()
        }
    }

    /// Whether the request carries a resume time: a pause that ends by itself.
    #[must_use]
    pub fn times_a_pause(&self) -> bool {
        self.collection
            .as_ref()
            .is_some_and(|c| c.resume_at.is_some())
    }

    /// Whether the request switches all collection on.
    #[must_use]
    pub fn turns_collection_on(&self) -> bool {
        self.collection
            .as_ref()
            .is_some_and(|c| c.enabled == Some(true))
    }

    /// Whether the request answers the first-start question: it says so, or it switches all
    /// collection on.
    #[must_use]
    pub fn answers(&self) -> bool {
        self.answered == Some(true)
            || self
                .collection
                .as_ref()
                .is_some_and(|c| c.enabled == Some(true))
    }

    /// Read a request body.
    ///
    /// # Errors
    /// [`Error::InvalidRequest`] when `body` is not a JSON object of known fields.
    pub fn parse(body: &str) -> Result<Self, Error> {
        serde_json::from_str(body).map_err(|_| Error::InvalidRequest)
    }
}

/// The config directory: `$XDG_CONFIG_HOME/construct` (default `~/.config/construct`) on
/// Linux, `~/Library/Application Support/construct` on macOS. Pure, so tests pass the
/// environment in.
#[must_use]
pub fn config_dir_from(
    xdg_config_home: Option<PathBuf>,
    home: Option<PathBuf>,
    macos: bool,
) -> Option<PathBuf> {
    let base = if macos {
        home?.join("Library").join("Application Support")
    } else {
        match xdg_config_home {
            Some(dir) => dir,
            None => home?.join(".config"),
        }
    };
    Some(base.join("construct"))
}

/// The config directory of this user, from the environment.
///
/// # Errors
/// Fails when `HOME` is not set to an absolute path and `XDG_CONFIG_HOME` does not help.
pub fn config_dir() -> io::Result<PathBuf> {
    if let Some(mount) = crate::vault::worker_mount() {
        return Ok(mount.join("config/construct"));
    }
    config_dir_from(
        absolute_env_path("XDG_CONFIG_HOME"),
        absolute_env_path("HOME"),
        cfg!(target_os = "macos"),
    )
    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))
}

/// How far ahead a pause may end by itself.
const MAX_PAUSE: time::Duration = time::Duration::days(7);

/// The resume time `text` that `c` asks for, checked: an RFC 3339 time after now and at most
/// [`MAX_PAUSE`] ahead, with `enabled` set to `false`, once the first-start question is
/// `answered`. Before the answer, the switch-on at the end of the pause would answer it for the
/// person.
fn resume_time(c: &CollectionUpdate, text: &str, answered: bool) -> Result<OffsetDateTime, Error> {
    let at = OffsetDateTime::parse(text, &Rfc3339)
        .map_err(|_| Error::InvalidResumeTime)?
        .to_offset(time::UtcOffset::UTC);
    let now = OffsetDateTime::now_utc();
    if c.enabled != Some(false) || !answered || at <= now || at > now + MAX_PAUSE {
        return Err(Error::InvalidResumeTime);
    }
    Ok(at)
}

/// Apply `update` to `data`; `data` is untouched on an error.
fn merged(data: &Data, update: Update, seen: &Seen) -> Result<Data, Error> {
    if update.answered == Some(false) {
        return Err(Error::InvalidRequest);
    }
    // Decided here, under the lock of the data: a pause, a new time or an erasure saved first wins.
    if let Some(resume) = update.resume
        && !resume.holds(&data.collection)
    {
        return Ok(data.clone());
    }
    let mut next = data.clone();
    // Switching all collection on is an answer too: the person asked for it.
    next.answered |= update.answers();
    if next.answered && !data.answered {
        next.answered_at = OffsetDateTime::now_utc().format(&Rfc3339).ok();
    }
    if let Some(m) = update.model {
        if let Some(url) = m.base_url {
            check_base_url(&url)?;
            next.model.base_url = url;
        }
        if let Some(name) = m.model {
            next.model.model = name;
        }
        if let Some(name) = m.key_header {
            let name = name.trim().to_owned();
            key_header_name(&name)?;
            next.model.key_header = name;
        }
        let new_key = m.api_key.filter(|k| !k.is_empty());
        if m.remove_key {
            if new_key.is_some() {
                return Err(Error::InvalidKey);
            }
            next.model.api_key = None;
        } else if let Some(key) = new_key {
            check_key(&key)?;
            next.model.api_key = Some(key);
        }
    }
    if let Some(chat) = update.chat {
        if let Some(harness) = chat.harness {
            next.chat.harness = harness;
        }
        if let Some(cap) = chat.spend_cap_usd_per_hour {
            next.chat.spend_cap_usd_per_hour = cap;
        }
        // The file keeps only the choices that differ from the defaults, so a flow set back to its
        // default follows a later change of that default.
        for (flow, model) in chat.models.unwrap_or_default() {
            if model == flow.default_model() {
                next.chat.models.remove(&flow);
            } else {
                next.chat.models.insert(flow, model);
            }
        }
    }
    if let Some(reads) = &update.reads {
        next.reads = data.reads.changed_seen(reads, seen)?;
    }
    if let Some(c) = update.collection {
        // Setting the switch, either way, is the user's answer to the notice.
        if c.enabled.is_some() {
            next.recovered = false;
        }
        let target = &mut next.collection;
        target.enabled = c.enabled.unwrap_or(target.enabled);
        target.claude_code = c.claude_code.unwrap_or(target.claude_code);
        target.codex = c.codex.unwrap_or(target.codex);
        target.chatgpt = c.chatgpt.unwrap_or(target.chatgpt);
        target.claude_app = c.claude_app.unwrap_or(target.claude_app);
        target.screen = c.screen.unwrap_or(target.screen);
        if let Some(text) = &c.resume_at {
            target.resume_at = Some(resume_time(&c, text, next.answered)?);
        } else if c.enabled.is_some() {
            target.resume_at = None;
        }
    }
    Ok(next)
}

/// Called after a change of the allowed reads is saved, with no lock held.
pub type ReadsObserver = Arc<dyn Fn() + Send + Sync>;

/// The observer of the reads, which prints as nothing: a closure has no debug form.
#[derive(Default)]
struct ReadsHook(OnceLock<ReadsObserver>);

impl fmt::Debug for ReadsHook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ReadsHook")
    }
}

/// The settings, shared. Clones see the same values, so a change made over the socket is
/// visible to every reader at once.
#[derive(Clone, Debug)]
pub struct Settings {
    path: Arc<PathBuf>,
    data: Arc<Mutex<Data>>,
    /// Whether this computer can give the screen signals; set by the sampler, which knows.
    screen_supported: Arc<AtomicBool>,
    /// The folder of the screen samples, where the answer finds what was in front lately.
    screen_dir: Arc<Mutex<Option<PathBuf>>>,
    reads_observer: Arc<ReadsHook>,
    /// Why the last attempt to resume a timed pause failed; told in the answer while the pause
    /// lasts. Not saved: it is only true of this run.
    resume_refused: Arc<Mutex<Option<String>>>,
}

impl Settings {
    /// Load the file in the config directory `dir`. A missing file gives the defaults. A
    /// file that cannot be read as settings (broken, or from a newer version) is copied to
    /// `settings.json.corrupt`, so a later change cannot destroy it, and replaced by a new
    /// file with collection switched off: the broken file may have held an off switch, and
    /// nothing is collected until the user switches collection on again.
    ///
    /// # Errors
    /// Fails when the file exists and cannot be read or copied aside, or the new file cannot
    /// be saved; the unreadable file is then still in place.
    pub fn open(dir: &Path) -> io::Result<Self> {
        let path = dir.join(FILE_NAME);
        let (data, unreadable) = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Data>(&bytes) {
                Ok(data) if data.version <= VERSION => (data, false),
                _ => {
                    // Copy it aside first and let the save below replace it in one step: while
                    // that save has not happened the broken file stays in place, so a failed
                    // save is met by the same unreadable file at the next start, never by a
                    // missing one that would read as the defaults (collection on).
                    let mut aside = path.as_os_str().to_owned();
                    aside.push(".corrupt");
                    fs::copy(&path, aside)?;
                    eprintln!(
                        "the settings file could not be read; kept a copy aside, collection is off"
                    );
                    (Data::unreadable(), true)
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => (Data::default(), false),
            Err(e) => return Err(e),
        };
        let settings = Self {
            path: Arc::new(path),
            data: Arc::new(Mutex::new(data.clone())),
            screen_supported: Arc::new(AtomicBool::new(false)),
            screen_dir: Arc::new(Mutex::new(None)),
            reads_observer: Arc::new(ReadsHook::default()),
            resume_refused: Arc::new(Mutex::new(None)),
        };
        if unreadable {
            settings.save(&data)?;
        }
        Ok(settings)
    }

    /// Tells whether this computer can give the screen signals, as the settings answer says.
    pub fn set_screen_supported(&self, supported: bool) {
        self.screen_supported.store(supported, Ordering::SeqCst);
    }

    /// Tells where the screen samples are, so that the settings answer can list what was in front.
    pub fn set_screen_dir(&self, dir: &Path) {
        *crate::sync::lock(&self.screen_dir) = Some(dir.to_owned());
    }

    /// Tells `observer` after every change of the allowed reads is saved, once the settings are
    /// unlocked. Set once, for all clones; a second call does nothing.
    pub fn set_reads_observer(&self, observer: ReadsObserver) {
        let _ = self.reads_observer.0.set(observer);
    }

    /// Whether the window `reading` describes may be read: its application, or for Chrome and
    /// Safari its website, is not switched off, and so is its chat when chats are typed.
    #[must_use]
    pub fn permits(&self, reading: &crate::screen::Reading) -> bool {
        self.lock().reads.permits(reading)
    }

    /// Whether the window a kept text was read from may be read, as [`Self::permits`] says.
    #[must_use]
    pub fn permits_text(&self, read: &ScreenText) -> bool {
        self.lock().reads.permits_text(read)
    }

    /// Whether the place of a window, as the suggestions name it, may be read.
    #[must_use]
    pub fn permits_place(&self, place: &str) -> bool {
        self.lock().reads.permits_place(place)
    }

    /// Whether the chat's tools may use the application `bundle_id`: it is not switched off.
    #[must_use]
    pub fn permits_app(&self, bundle_id: &str) -> bool {
        self.lock().reads.permits_app(bundle_id)
    }

    fn lock(&self) -> MutexGuard<'_, Data> {
        crate::sync::lock(&self.data)
    }

    /// The settings file is atomically replaced on save. A different file or
    /// modification time invalidates an old refusal after a worker handoff.
    pub(crate) fn file_identity(&self) -> Option<(u64, std::time::SystemTime)> {
        use std::os::unix::fs::MetadataExt;
        let meta = self.path.metadata().ok()?;
        Some((meta.ino(), meta.modified().ok()?))
    }

    /// The current model, key included. For the model client only; never to the socket.
    #[must_use]
    pub fn model(&self) -> Model {
        self.lock().model.clone()
    }

    /// What the chat runs on; read for every answer, so a change applies to the next one.
    #[must_use]
    pub fn harness(&self) -> Harness {
        self.lock().chat.harness
    }

    /// The Claude Code model of `flow`: the person's choice, or the flow's default.
    #[must_use]
    pub fn claude_model(&self, flow: Flow) -> ClaudeModelName {
        self.lock().chat.model_of(flow)
    }

    /// What the background work may spend on Claude Code in an hour, in dollars; 0 is no cap. Read
    /// for every pass, so a change applies to the next one.
    #[must_use]
    pub fn spend_cap(&self) -> f64 {
        self.lock().chat.spend_cap_usd_per_hour.into()
    }

    #[must_use]
    pub fn collection(&self) -> Collection {
        self.lock().collection
    }

    /// The resume time of a timed pause that has run out at `now`: collection is off and that time
    /// has come. None while collection is on, paused without a time, or paused until later.
    #[must_use]
    pub fn resume_due(&self, now: OffsetDateTime) -> Option<OffsetDateTime> {
        let c = self.lock().collection;
        c.resume_at.filter(|at| !c.enabled && *at <= now)
    }

    /// Whether `update` may still go ahead: it ends no timed pause, or the pause it ends is still
    /// the one saved (see [`Update::resume`]). What applies it decides again under the lock; this
    /// lets a guard skip its own work for a resume that would change nothing.
    #[must_use]
    pub fn resume_holds(&self, update: &Update) -> bool {
        update
            .resume
            .is_none_or(|resume| resume.holds(&self.lock().collection))
    }

    /// Notes why the resume of a timed pause was refused, or with `None` that nothing is.
    /// The answer tells it while the resume time is set.
    pub fn note_resume_refused(&self, reason: Option<String>) {
        *crate::sync::lock(&self.resume_refused) = reason;
    }

    /// Why the resume of the timed pause was refused, as [`Self::note_resume_refused`] last said.
    #[must_use]
    pub fn resume_refused(&self) -> Option<String> {
        crate::sync::lock(&self.resume_refused).clone()
    }

    /// The mean time between two screenshots, held to [`SCREENSHOT_MEAN_SECONDS`].
    #[must_use]
    pub fn screenshot_mean(&self) -> Duration {
        let seconds = self.lock().screenshots.mean_seconds;
        Duration::from_secs(seconds.clamp(
            *SCREENSHOT_MEAN_SECONDS.start(),
            *SCREENSHOT_MEAN_SECONDS.end(),
        ))
    }

    /// The mean time between two reads of a window that stays in front, held to
    /// [`SCREEN_TEXT_MEAN_SECONDS`].
    #[must_use]
    pub fn screen_text_mean(&self) -> Duration {
        let seconds = self.lock().screen_text.mean_seconds;
        Duration::from_secs(seconds.clamp(
            *SCREEN_TEXT_MEAN_SECONDS.start(),
            *SCREEN_TEXT_MEAN_SECONDS.end(),
        ))
    }

    /// How long a window has to stay in front before it is read, held to
    /// [`SCREEN_TEXT_HOLD_SECONDS`].
    #[must_use]
    pub fn screen_text_hold(&self) -> Duration {
        let seconds = self.lock().screen_text.hold_seconds;
        Duration::from_secs(seconds.clamp(
            *SCREEN_TEXT_HOLD_SECONDS.start(),
            *SCREEN_TEXT_HOLD_SECONDS.end(),
        ))
    }

    /// Whether the person has answered the first-start question. Until then nothing is collected.
    #[must_use]
    pub fn answered(&self) -> bool {
        self.lock().answered
    }

    /// When the person answered the first-start question, as UTC RFC 3339; none before the answer
    /// and where the time was not kept.
    #[must_use]
    pub fn answered_at(&self) -> Option<String> {
        self.lock().answered_at.clone()
    }

    /// Whether collection is on: the person has answered the first-start question and all
    /// collection is switched on. Every part of the agent that asks whether it may collect asks this.
    #[must_use]
    pub fn collection_on(&self) -> bool {
        let data = self.lock();
        data.answered && data.collection.enabled
    }

    /// Whether the sessions of the source called `tool` (a connector's name, or the chat's) may be stored:
    /// the person has answered the first-start question, collection is on, and so is the tool's own
    /// switch. A tool the settings do not know is off. The chat has no switch of its own: it follows
    /// collection alone.
    #[must_use]
    pub fn collects(&self, tool: &str) -> bool {
        let c = self.collection();
        self.collection_on()
            && match tool {
                "claude-code" => c.claude_code,
                "codex" => c.codex,
                "chatgpt" => c.chatgpt,
                connectors::CLAUDE_APP => c.claude_app,
                crate::screen::SOURCE | connectors::SCREEN_TEXT => c.screen,
                crate::chat::SOURCE => true,
                _ => false,
            }
    }

    /// The tools whose sessions are not stored now: all of them while collection is off, else the
    /// ones with their own switch off.
    #[must_use]
    pub fn tools_off(&self) -> Vec<&'static str> {
        TOOLS
            .into_iter()
            .filter(|tool| !self.collects(tool))
            .collect()
    }

    /// Checks the resume time `update` carries as its save would, and saves nothing: so a timed
    /// pause that could not be kept is told why before anything else. The save checks again.
    ///
    /// # Errors
    /// [`Error::InvalidResumeTime`], as [`Settings::apply`] would answer it.
    pub fn check_resume_time(&self, update: &Update) -> Result<(), Error> {
        let Some((c, text)) = update
            .collection
            .as_ref()
            .and_then(|c| c.resume_at.as_deref().map(|text| (c, text)))
        else {
            return Ok(());
        };
        let answered = self.answered() || update.answers();
        resume_time(c, text, answered).map(|_at| ())
    }

    /// Change settings and save them. The change is visible to every reader once this
    /// returns `Ok`; on an error nothing changed, in memory or on disk.
    ///
    /// # Errors
    /// An [`Error`] naming the refused field, or [`Error::Storage`].
    pub fn apply(&self, update: Update) -> Result<(), Error> {
        self.apply_while(update, || true)?;
        Ok(())
    }

    /// Like [`Settings::apply`], only while `still` answers `true`. It is asked under the lock of
    /// the data, just before the change, so nothing saved meanwhile comes between its answer and
    /// the change. Tells whether the update went ahead: `false` when `still` said no, or for the
    /// end of a timed pause that is no longer the one saved (see [`Update::resume`]), decided
    /// under the same lock. With `false`, nothing changed.
    ///
    /// # Errors
    /// As [`Settings::apply`].
    pub fn apply_while(&self, update: Update, still: impl FnOnce() -> bool) -> Result<bool, Error> {
        // Only a change of the lists names an application, so only it scans the samples; a day
        // further back than the answer did, so that what the answer listed is still found.
        let seen = if update.reads.is_some() {
            self.seen(crate::allowed::SEEN_DAYS + 1)
        } else {
            Seen::default()
        };
        let mut data = self.lock();
        if !still() {
            return Ok(false);
        }
        let held = update
            .resume
            .is_none_or(|resume| resume.holds(&data.collection));
        let next = merged(&data, update, &seen)?;
        if next == *data {
            return Ok(held);
        }
        self.save(&next).map_err(|e| {
            // The kind (disk full, permission denied, ...) holds no key; the message could hold a path.
            eprintln!("could not save the settings: {}", e.kind());
            Error::Storage
        })?;
        let model_changed = next.model != data.model
            || next.chat.models != data.chat.models
            || next.chat.harness != data.chat.harness;
        let reads_changed = next.reads != data.reads;
        // A reason belongs to the pause it was told for: none, or a different time, drops it.
        if next.collection.resume_at.is_none()
            || next.collection.resume_at != data.collection.resume_at
        {
            self.note_resume_refused(None);
        }
        *data = next;
        drop(data);
        if model_changed {
            crate::vault::checkpoint::model_changed();
        }
        if reads_changed && let Some(observer) = self.reads_observer.0.get() {
            observer();
        }
        Ok(held)
    }

    fn save(&self, data: &Data) -> io::Result<()> {
        let content = serde_json::to_vec_pretty(data).map_err(io::Error::other)?;
        if let Some(dir) = self.path.parent() {
            crate::ipc::create_private_dir(dir)?;
        }
        crate::host::write_private(&self.path, &content)
    }

    /// What the screen samples show in front lately.
    fn seen(&self, days: u64) -> Seen {
        crate::sync::lock(&self.screen_dir)
            .as_deref()
            .map(|dir| crate::allowed::seen_within(dir, std::time::SystemTime::now(), days))
            .unwrap_or_default()
    }

    /// The `settings-get` answer: no key, only whether one is set.
    #[must_use]
    pub fn get_response(&self) -> String {
        let reads = self.lock().reads.clone();
        // Before the lock: the names of the applications come from the system, one lookup each.
        let reads = reads.answer(&self.seen(crate::allowed::SEEN_DAYS), app_name);
        let data = self.lock();
        let screen = self.screen_supported.load(Ordering::SeqCst);
        let mut reply = serde_json::json!({
            "reads": reads,
            "model": {
                "base_url": data.model.base_url,
                "model": data.model.model,
                "api_key_set": data.model.api_key.is_some(),
                "key_header": data.model.key_header,
            },
            "chat": {
                "harness": data.chat.harness.as_str(),
                "spend_cap_usd_per_hour": f64::from(data.chat.spend_cap_usd_per_hour),
                // The Claude Code model of every flow, in the order Settings shows them.
                "models": Flow::ALL.map(|flow| {
                    let default = flow.default_model();
                    serde_json::json!({
                        "flow": flow.name(),
                        "model": data.chat.model_of(flow).as_str(),
                        "default": default.as_str(),
                    })
                }),
            },
            "collection": data.collection,
            // What this computer can collect.
            "supports": { "screen": screen },
            // Whether the person has answered the first-start question.
            "answered": data.answered,
            // The switches the first-start question asks about, in order: every source this
            // computer can collect.
            "sources": SWITCHES
                .into_iter()
                .filter(|source| *source != "screen" || screen)
                .collect::<Vec<_>>(),
            // For the information badge: why collection is off.
            "notice": data.recovered.then_some("settings file was unreadable; collection is off"),
        });
        // Why a timed pause did not end on time, while one is running.
        if data.collection.resume_at.is_some()
            && let Some(reason) = self.resume_refused()
        {
            reply["resume_refused"] = reason.into();
        }
        reply.to_string()
    }
}

impl Reads for Settings {
    fn permits(&self, reading: &crate::screen::Reading) -> bool {
        Settings::permits(self, reading)
    }

    fn hidden_titles(&self, reading: &crate::screen::Reading) -> Vec<String> {
        self.lock().reads.hidden_titles(reading)
    }

    fn permits_app(&self, bundle_id: &str) -> bool {
        Settings::permits_app(self, bundle_id)
    }

    fn app_chats(&self, bundle_id: &str) -> Vec<String> {
        self.lock().reads.app_chats(bundle_id)
    }
}

/// Whether the `settings-get` answer `answer` says collection is on, as [`Settings::collection_on`]
/// does: what a tool outside the agent asks before it reads the person's data.
#[must_use]
pub fn collection_on_in(answer: &serde_json::Value) -> bool {
    answer["answered"] == true && answer["collection"]["enabled"] == true
}

#[cfg(target_os = "macos")]
fn app_name(bundle_id: &str) -> Option<String> {
    crate::mac_signals::app_display_name(bundle_id)
}

#[cfg(not(target_os = "macos"))]
fn app_name(_: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cb-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn update(json: &str) -> Update {
        Update::parse(json).unwrap()
    }

    /// Answers the first-start question, as a timed pause needs, and pauses for `hours`.
    fn paused_for(s: &Settings, hours: i64) -> OffsetDateTime {
        s.apply(update(r#"{"answered":true}"#)).unwrap();
        let at = OffsetDateTime::now_utc() + time::Duration::hours(hours);
        let line = format!(
            r#"{{"collection":{{"enabled":false,"resume_at":"{}"}}}}"#,
            at.format(&Rfc3339).unwrap()
        );
        s.apply(update(&line)).unwrap();
        at
    }

    #[test]
    fn a_timed_pause_keeps_its_time_and_reads_it_back() {
        let dir = scratch("resume-keep");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"answered":true,"collection":{"enabled":true}}"#))
            .unwrap();
        let at = paused_for(&s, 1);
        assert!(!s.collection().enabled);
        assert_eq!(
            s.collection().resume_at.map(OffsetDateTime::unix_timestamp),
            Some(at.unix_timestamp())
        );
        let reopened = Settings::open(&dir).unwrap();
        assert!(reopened.collection().resume_at.is_some());
        let reply: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
        assert!(reply["collection"]["resume_at"].is_string());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_resume_time_is_refused_unless_ahead_and_off() {
        let dir = scratch("resume-refused");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"answered":true}"#)).unwrap();
        let before = fs::read(dir.join(FILE_NAME)).ok();
        let now = OffsetDateTime::now_utc();
        let at = |d: time::Duration| (now + d).format(&Rfc3339).unwrap();
        let lines = [
            format!(
                r#"{{"collection":{{"enabled":false,"resume_at":"{}"}}}}"#,
                at(-time::Duration::minutes(1))
            ),
            format!(
                r#"{{"collection":{{"enabled":false,"resume_at":"{}"}}}}"#,
                at(time::Duration::days(7) + time::Duration::minutes(1))
            ),
            format!(
                r#"{{"collection":{{"enabled":true,"resume_at":"{}"}}}}"#,
                at(time::Duration::hours(1))
            ),
            format!(
                r#"{{"collection":{{"resume_at":"{}"}}}}"#,
                at(time::Duration::hours(1))
            ),
            r#"{"collection":{"enabled":false,"resume_at":"tomorrow"}}"#.to_owned(),
        ];
        for line in lines {
            assert_eq!(
                s.apply(update(&line)),
                Err(Error::InvalidResumeTime),
                "{line}"
            );
        }
        assert_eq!(s.collection(), Collection::default());
        assert_eq!(fs::read(dir.join(FILE_NAME)).ok(), before);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_off_switch_without_a_time_clears_it() {
        let dir = scratch("resume-plain-off");
        let s = Settings::open(&dir).unwrap();
        paused_for(&s, 1);
        s.apply(update(r#"{"collection":{"enabled":false}}"#))
            .unwrap();
        assert!(!s.collection().enabled);
        assert_eq!(s.collection().resume_at, None);
        assert_eq!(Settings::open(&dir).unwrap().collection().resume_at, None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_on_switch_clears_the_time() {
        let dir = scratch("resume-on");
        let s = Settings::open(&dir).unwrap();
        paused_for(&s, 1);
        s.apply(update(r#"{"collection":{"enabled":true}}"#))
            .unwrap();
        assert!(s.collection().enabled);
        assert_eq!(s.collection().resume_at, None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_time_replaces_the_old_one() {
        let dir = scratch("resume-replace");
        let s = Settings::open(&dir).unwrap();
        paused_for(&s, 1);
        let second = paused_for(&s, 3);
        assert_eq!(
            s.collection().resume_at.map(OffsetDateTime::unix_timestamp),
            Some(second.unix_timestamp())
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_timed_pause_is_refused_before_the_first_start_question_is_answered() {
        let dir = scratch("resume-unanswered");
        let s = Settings::open(&dir).unwrap();
        let at = (OffsetDateTime::now_utc() + time::Duration::hours(1))
            .format(&Rfc3339)
            .unwrap();
        let line = format!(r#"{{"collection":{{"enabled":false,"resume_at":"{at}"}}}}"#);
        assert_eq!(s.apply(update(&line)), Err(Error::InvalidResumeTime));
        assert!(!s.answered());
        assert_eq!(s.collection(), Collection::default());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_request_cannot_carry_the_resume_of_a_pause() {
        let line =
            r#"{"collection":{"enabled":true},"resume":{"expected":"2026-12-15T15:00:00Z"}}"#;
        assert_eq!(Update::parse(line).unwrap_err(), Error::InvalidRequest);
    }

    #[test]
    fn a_resume_is_due_only_when_off_with_a_past_time() {
        let dir = scratch("resume-due");
        let s = Settings::open(&dir).unwrap();
        let now = OffsetDateTime::now_utc();
        assert_eq!(s.resume_due(now + time::Duration::days(1)), None);
        let at = paused_for(&s, 1);
        let at = s.collection().resume_at.unwrap_or(at);
        assert_eq!(s.resume_due(at - time::Duration::seconds(1)), None);
        assert_eq!(s.resume_due(at), Some(at));
        assert_eq!(s.resume_due(at + time::Duration::seconds(1)), Some(at));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_change_whose_check_says_no_under_the_lock_changes_nothing() {
        let dir = scratch("apply-while");
        let s = Settings::open(&dir).unwrap();
        let before = fs::read(dir.join(FILE_NAME)).ok();
        let off = || update(r#"{"collection":{"codex":false}}"#);
        assert_eq!(s.apply_while(off(), || false), Ok(false));
        assert!(s.collection().codex);
        assert_eq!(fs::read(dir.join(FILE_NAME)).ok(), before);
        assert_eq!(s.apply_while(off(), || true), Ok(true));
        assert!(!s.collection().codex);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn applying_tells_whether_the_end_of_a_pause_still_held() {
        let dir = scratch("resume-held");
        let s = Settings::open(&dir).unwrap();
        let at = paused_for(&s, 1);
        let at = s.collection().resume_at.unwrap_or(at);
        // A plain pause was saved first: the resume changes nothing and says so.
        s.apply(update(r#"{"collection":{"enabled":false}}"#))
            .unwrap();
        assert_eq!(s.apply_while(Update::resume(at, at), || true), Ok(false));
        assert!(!s.collection().enabled);
        // The pause it ends is still the one saved: it switches collection on.
        let at = paused_for(&s, 1);
        let at = s.collection().resume_at.unwrap_or(at);
        assert_eq!(s.apply_while(Update::resume(at, at), || true), Ok(true));
        assert!(s.collection().enabled);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_refusal_is_told_in_the_reply_while_a_time_is_set() {
        let dir = scratch("resume-told");
        let s = Settings::open(&dir).unwrap();
        let reason = "collection stays off: the Construct host is not ready yet";
        let told = |s: &Settings| {
            let reply: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
            reply.get("resume_refused").cloned()
        };
        paused_for(&s, 1);
        assert_eq!(told(&s), None);
        s.note_resume_refused(Some(reason.to_owned()));
        assert_eq!(told(&s), Some(serde_json::json!(reason)));
        s.apply(update(r#"{"collection":{"enabled":true}}"#))
            .unwrap();
        assert_eq!(told(&s), None);
        assert_eq!(s.resume_refused(), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_new_time_drops_the_old_refusal() {
        let dir = scratch("resume-new-time");
        let s = Settings::open(&dir).unwrap();
        paused_for(&s, 1);
        s.note_resume_refused(Some("collection stays off: not ready".to_owned()));
        paused_for(&s, 2);
        assert_eq!(s.resume_refused(), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn defaults_when_there_is_no_file() {
        let dir = scratch("defaults");
        let s = Settings::open(&dir).unwrap();
        assert_eq!(s.model(), Model::default());
        assert_eq!(s.collection(), Collection::default());
        assert!(s.collection().enabled && s.collection().claude_code && s.collection().codex);
        assert!(!dir.join(FILE_NAME).exists());
        let _ = fs::remove_dir_all(dir);
    }

    fn mean_with(name: &str, file: &str) -> Duration {
        let dir = scratch(name);
        fs::write(dir.join(FILE_NAME), file).unwrap();
        let mean = Settings::open(&dir).unwrap().screenshot_mean();
        // Whatever the file held, it was read, not set aside as unreadable.
        assert!(!dir.join("settings.json.corrupt").exists(), "{file}");
        let _ = fs::remove_dir_all(dir);
        mean
    }

    #[test]
    fn the_screenshot_mean_is_a_minute_when_the_file_has_none() {
        let dir = scratch("mean-default");
        assert_eq!(
            Settings::open(&dir).unwrap().screenshot_mean(),
            Duration::from_secs(DEFAULT_SCREENSHOT_MEAN_SECONDS)
        );
        assert_eq!(DEFAULT_SCREENSHOT_MEAN_SECONDS, 60);
        for (name, file) in [
            ("mean-none", r#"{"collection":{"codex":false}}"#),
            ("mean-empty", r#"{"screenshots":{}}"#),
        ] {
            assert_eq!(mean_with(name, file), Duration::from_secs(60), "{file}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_screenshot_mean_is_what_the_file_says_held_to_the_limits() {
        let mean = |name: &str, seconds: &str| {
            mean_with(
                name,
                &format!(r#"{{"screenshots":{{"mean_seconds":{seconds}}}}}"#),
            )
        };
        assert_eq!(mean("mean-30", "30"), Duration::from_secs(30));
        assert_eq!(mean("mean-low", "10"), Duration::from_secs(10));
        assert_eq!(mean("mean-high", "3600"), Duration::from_secs(3600));
        // Outside the limits it is held to the nearer one.
        assert_eq!(mean("mean-0", "0"), Duration::from_secs(10));
        assert_eq!(mean("mean-9", "9"), Duration::from_secs(10));
        assert_eq!(mean("mean-3601", "3601"), Duration::from_secs(3600));
        assert_eq!(
            mean("mean-huge", "18446744073709551615"),
            Duration::from_secs(3600)
        );
        // No whole number of seconds reads as the default, and the file stays readable.
        for odd in ["-5", "1.5", "\"soon\"", "null", "true", "[30]", "{}"] {
            assert_eq!(mean("mean-odd", odd), Duration::from_secs(60), "{odd}");
        }
    }

    #[test]
    fn the_screen_text_times_are_what_the_file_says_held_to_the_limits() {
        let times = |name: &str, file: &str| {
            let dir = scratch(name);
            fs::write(dir.join(FILE_NAME), file).unwrap();
            let s = Settings::open(&dir).unwrap();
            assert!(!dir.join("settings.json.corrupt").exists(), "{file}");
            let _ = fs::remove_dir_all(dir);
            (
                s.screen_text_mean().as_secs(),
                s.screen_text_hold().as_secs(),
            )
        };
        assert_eq!(times("st-none", "{}"), (30, 5));
        assert_eq!(
            times(
                "st-set",
                r#"{"screen_text":{"mean_seconds":45,"hold_seconds":8}}"#
            ),
            (45, 8)
        );
        assert_eq!(
            times(
                "st-low",
                r#"{"screen_text":{"mean_seconds":0,"hold_seconds":0}}"#
            ),
            (5, 1)
        );
        assert_eq!(
            times(
                "st-high",
                r#"{"screen_text":{"mean_seconds":99999,"hold_seconds":99999}}"#
            ),
            (3600, 300)
        );
        assert_eq!(
            times(
                "st-odd",
                r#"{"screen_text":{"mean_seconds":"soon","hold_seconds":-1}}"#
            ),
            (30, 5)
        );
    }

    #[test]
    fn a_change_of_the_switches_keeps_the_screen_text_times() {
        let dir = scratch("st-kept");
        fs::write(
            dir.join(FILE_NAME),
            r#"{"screen_text":{"mean_seconds":45,"hold_seconds":8}}"#,
        )
        .unwrap();
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"collection":{"screen":true}}"#))
            .unwrap();
        let again = Settings::open(&dir).unwrap();
        assert_eq!(again.screen_text_mean(), Duration::from_secs(45));
        assert_eq!(again.screen_text_hold(), Duration::from_secs(8));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_change_of_the_switches_keeps_the_screenshot_mean() {
        let dir = scratch("mean-kept");
        fs::write(
            dir.join(FILE_NAME),
            r#"{"screenshots":{"mean_seconds":30}}"#,
        )
        .unwrap();
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"collection":{"screen":true}}"#))
            .unwrap();
        assert_eq!(s.screenshot_mean(), Duration::from_secs(30));
        assert_eq!(
            Settings::open(&dir).unwrap().screenshot_mean(),
            Duration::from_secs(30)
        );
        // The mean is the file's: the answer to `get` does not carry it.
        assert!(!s.get_response().contains("mean_seconds"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_set_and_a_get_survive_a_reopen() {
        let dir = scratch("setget");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(
            r#"{"model":{"base_url":"https://api.example.com/v1","model":"m1","api_key":"k-1"},
                "collection":{"codex":false}}"#,
        ))
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
        assert_eq!(v["model"]["base_url"], "https://api.example.com/v1");
        assert_eq!(v["model"]["model"], "m1");
        assert_eq!(v["model"]["api_key_set"], true);
        assert_eq!(v["collection"]["codex"], false);
        assert_eq!(v["collection"]["claude_code"], true);

        let again = Settings::open(&dir).unwrap();
        assert_eq!(again.model().api_key.as_deref(), Some("k-1"));
        assert_eq!(again.model().model, "m1");
        assert!(!again.collection().codex);
        let file: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(file["version"], VERSION);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_harness_defaults_to_the_model_and_the_choice_is_kept() {
        let dir = scratch("harness");
        let s = Settings::open(&dir).unwrap();
        assert_eq!(s.harness(), Harness::Model);
        let harness = |s: &Settings| {
            let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
            v["chat"]["harness"].clone()
        };
        assert_eq!(harness(&s), "model");
        let reader = s.clone();
        s.apply(update(r#"{"chat":{"harness":"claude-code"}}"#))
            .unwrap();
        assert_eq!(reader.harness(), Harness::ClaudeCode);
        assert_eq!(harness(&s), "claude-code");
        assert_eq!(Settings::open(&dir).unwrap().harness(), Harness::ClaudeCode);
        // Another change leaves it; a bad name is refused.
        s.apply(update(r#"{"model":{"model":"m"}}"#)).unwrap();
        assert_eq!(s.harness(), Harness::ClaudeCode);
        assert_eq!(
            Update::parse(r#"{"chat":{"harness":"nope"}}"#).unwrap_err(),
            Error::InvalidRequest
        );
        // A file with a name this version does not know stays readable, as the model.
        fs::write(
            dir.join(FILE_NAME),
            r#"{"version":1,"chat":{"harness":"future"}}"#,
        )
        .unwrap();
        let again = Settings::open(&dir).unwrap();
        assert_eq!(again.harness(), Harness::Model);
        assert!(again.collection().enabled);
        for odd in ["null", "7", r#"{"a":1}"#] {
            fs::write(
                dir.join(FILE_NAME),
                format!(r#"{{"version":1,"chat":{{"harness":{odd}}}}}"#),
            )
            .unwrap();
            let again = Settings::open(&dir).unwrap();
            assert_eq!(again.harness(), Harness::Model, "{odd}");
            assert!(again.collection().enabled, "{odd}");
            assert!(!dir.join("settings.json.corrupt").exists(), "{odd}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn each_flow_runs_on_its_default_until_a_model_is_chosen_for_it_and_the_choice_is_kept() {
        let dir = scratch("flow-models");
        let s = Settings::open(&dir).unwrap();
        let models = |s: &Settings| {
            let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
            v["chat"]["models"].clone()
        };
        let all = |planner: &str, labeller: &str| {
            serde_json::json!([
                { "flow": "planner", "model": planner, "default": "sonnet" },
                { "flow": "suggestions", "model": "sonnet", "default": "sonnet" },
                { "flow": "labeller", "model": labeller, "default": "haiku" },
                { "flow": "recommendations", "model": "opus", "default": "opus" },
                { "flow": "session_notes", "model": "sonnet", "default": "sonnet" },
                { "flow": "profile", "model": "opus", "default": "opus" },
                { "flow": "memory_match", "model": "opus", "default": "opus" },
            ])
        };
        assert_eq!(models(&s), all("sonnet", "haiku"));
        assert_eq!(s.claude_model(Flow::Planner), ClaudeModelName::Sonnet);
        assert_eq!(s.claude_model(Flow::Labeller), ClaudeModelName::Haiku);

        let reader = s.clone();
        s.apply(update(r#"{"chat":{"models":{"labeller":"sonnet"}}}"#))
            .unwrap();
        assert_eq!(reader.claude_model(Flow::Labeller), ClaudeModelName::Sonnet);
        assert_eq!(models(&s), all("sonnet", "sonnet"));
        // One flow at a time: the earlier choice stays, and so does the harness.
        s.apply(update(r#"{"chat":{"harness":"claude-code"}}"#))
            .unwrap();
        s.apply(update(r#"{"chat":{"models":{"planner":"opus"}}}"#))
            .unwrap();
        let again = Settings::open(&dir).unwrap();
        assert_eq!(models(&again), all("opus", "sonnet"));
        assert_eq!(again.harness(), Harness::ClaudeCode);

        // A flow set back to its default holds no choice in the file: it follows the default.
        s.apply(update(r#"{"chat":{"models":{"planner":"sonnet"}}}"#))
            .unwrap();
        let file: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join(FILE_NAME)).unwrap()).unwrap();
        assert_eq!(
            file["chat"]["models"],
            serde_json::json!({ "labeller": "sonnet" })
        );
        assert_eq!(models(&s), all("sonnet", "sonnet"));

        // Every flow Settings shows can be sent back by the name it is shown with.
        for flow in Flow::ALL {
            let change = serde_json::json!({ "chat": { "models": { flow.name(): "haiku" } } });
            Update::parse(&change.to_string()).unwrap_or_else(|_| panic!("{flow:?}"));
        }

        // A flow or a model this version does not know is refused.
        for odd in [
            r#"{"chat":{"models":{"chat":"opus"}}}"#,
            r#"{"chat":{"models":{"labeller":"gpt"}}}"#,
            r#"{"chat":{"models":{"labeller":"--help"}}}"#,
            r#"{"chat":{"models":["opus"]}}"#,
        ] {
            assert_eq!(
                Update::parse(odd).unwrap_err(),
                Error::InvalidRequest,
                "{odd}"
            );
        }

        // In the file such an entry is left out and the rest is read.
        fs::write(
            dir.join(FILE_NAME),
            r#"{"version":1,"chat":{"harness":"claude-code","models":{"labeller":"sonnet","chat":"opus","planner":"fable","suggestions":7}}}"#,
        )
        .unwrap();
        let again = Settings::open(&dir).unwrap();
        assert_eq!(models(&again), all("sonnet", "sonnet"));
        assert_eq!(again.harness(), Harness::ClaudeCode);
        for odd in ["null", "7", r#"["opus"]"#] {
            fs::write(
                dir.join(FILE_NAME),
                format!(r#"{{"version":1,"chat":{{"models":{odd}}}}}"#),
            )
            .unwrap();
            let again = Settings::open(&dir).unwrap();
            assert_eq!(models(&again), all("sonnet", "haiku"), "{odd}");
            assert!(again.collection().enabled, "{odd}");
            assert!(!dir.join("settings.json.corrupt").exists(), "{odd}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_spend_cap_is_none_until_set_and_is_kept_and_a_value_that_is_no_dollars_is_refused() {
        let dir = scratch("spend-cap");
        let s = Settings::open(&dir).unwrap();
        let in_answer = |s: &Settings| {
            let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
            v["chat"]["spend_cap_usd_per_hour"].clone()
        };
        let in_file = || {
            let file: serde_json::Value =
                serde_json::from_slice(&fs::read(dir.join(FILE_NAME)).unwrap()).unwrap();
            file["chat"]["spend_cap_usd_per_hour"].clone()
        };
        let cap_is = |s: &Settings, dollars: f64| {
            assert!((s.spend_cap() - dollars).abs() < 1e-9, "{dollars}");
        };
        cap_is(&s, 0.0);
        assert_eq!(in_answer(&s), serde_json::json!(0.0));

        let reader = s.clone();
        s.apply(update(r#"{"chat":{"spend_cap_usd_per_hour":2.5}}"#))
            .unwrap();
        cap_is(&reader, 2.5);
        assert_eq!(in_answer(&s), serde_json::json!(2.5));
        // Another change of the chat leaves it, and a restart reads it.
        s.apply(update(r#"{"chat":{"harness":"claude-code"}}"#))
            .unwrap();
        cap_is(&Settings::open(&dir).unwrap(), 2.5);
        s.apply(update(r#"{"chat":{"spend_cap_usd_per_hour":3}}"#))
            .unwrap();
        cap_is(&s, 3.0);

        // A value that is no number of dollars, 0 or more, is refused and changes nothing.
        for odd in ["-0.5", r#""5""#, "true", "[1]", "1e999"] {
            let line = format!(r#"{{"chat":{{"spend_cap_usd_per_hour":{odd}}}}}"#);
            assert_eq!(
                Update::parse(&line).unwrap_err(),
                Error::InvalidRequest,
                "{odd}"
            );
        }
        cap_is(&s, 3.0);

        // 0 takes the cap off, and the file holds none.
        s.apply(update(r#"{"chat":{"spend_cap_usd_per_hour":0}}"#))
            .unwrap();
        cap_is(&s, 0.0);
        assert!(in_file().is_null());

        // In the file such a value reads as no cap and the rest is read.
        for odd in ["-3", r#""5""#, "null", "[1]"] {
            fs::write(
                dir.join(FILE_NAME),
                format!(
                    r#"{{"version":1,"chat":{{"harness":"claude-code","spend_cap_usd_per_hour":{odd}}}}}"#
                ),
            )
            .unwrap();
            let again = Settings::open(&dir).unwrap();
            cap_is(&again, 0.0);
            assert_eq!(again.harness(), Harness::ClaudeCode, "{odd}");
            assert!(!dir.join("settings.json.corrupt").exists(), "{odd}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_tool_is_collected_only_while_collection_and_its_switch_are_on() {
        let dir = scratch("collects");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"answered":true}"#)).unwrap();
        assert!(TOOLS.iter().all(|tool| s.collects(tool)));
        assert!(s.tools_off().is_empty());
        assert!(!s.collects("unknown-tool"));
        assert!(s.collects("chat"));
        // Each switch stops its own source and no other.
        for (field, tool) in [
            ("claude_code", "claude-code"),
            ("codex", "codex"),
            ("chatgpt", "chatgpt"),
            ("claude_app", "claude-app"),
        ] {
            s.apply(update(&format!(r#"{{"collection":{{"{field}":false}}}}"#)))
                .unwrap();
            assert_eq!(s.tools_off(), [tool], "{field}");
            assert!(s.collects("chat"), "{field}");
            s.apply(update(&format!(r#"{{"collection":{{"{field}":true}}}}"#)))
                .unwrap();
        }
        s.apply(update(r#"{"collection":{"enabled":false}}"#))
            .unwrap();
        assert!(!s.collects("chat"));
        assert_eq!(
            s.tools_off(),
            ["claude-code", "codex", "chatgpt", "claude-app"]
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_get_answer_says_collection_is_on_exactly_when_the_settings_do() {
        let dir = scratch("collection-in-answer");
        let s = Settings::open(&dir).unwrap();
        let read = |s: &Settings| {
            let answer = serde_json::from_str(&s.get_response()).unwrap();
            (collection_on_in(&answer), s.collection_on())
        };
        // Not answered yet, answered and on, then switched off.
        assert_eq!(read(&s), (false, false));
        s.apply(update(r#"{"answered":true}"#)).unwrap();
        assert_eq!(read(&s), (true, true));
        s.apply(update(r#"{"collection":{"enabled":false}}"#))
            .unwrap();
        assert_eq!(read(&s), (false, false));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_from_before_the_app_switches_reads_chatgpt_as_its_codex_switch_and_claude_app_as_on()
    {
        for (codex, chatgpt) in [(false, false), (true, true)] {
            let dir = scratch(&format!("before-apps-{codex}"));
            fs::write(
                dir.join(FILE_NAME),
                format!(r#"{{"version":1,"collection":{{"enabled":true,"codex":{codex}}}}}"#),
            )
            .unwrap();
            let c = Settings::open(&dir).unwrap().collection();
            assert_eq!((c.codex, c.chatgpt, c.claude_app), (codex, chatgpt, true));
            let _ = fs::remove_dir_all(dir);
        }
        // A file that has the switches keeps them, whatever Codex says.
        let dir = scratch("with-apps");
        fs::write(
            dir.join(FILE_NAME),
            r#"{"version":1,"collection":{"codex":false,"chatgpt":true,"claude_app":false}}"#,
        )
        .unwrap();
        let c = Settings::open(&dir).unwrap().collection();
        assert_eq!((c.codex, c.chatgpt, c.claude_app), (false, true, false));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_switch_that_is_not_a_boolean_makes_the_file_unreadable_and_collection_off() {
        for field in ["enabled", "codex", "chatgpt", "claude_app"] {
            let dir = scratch(&format!("null-{field}"));
            fs::write(
                dir.join(FILE_NAME),
                format!(r#"{{"version":1,"collection":{{"{field}":null}}}}"#),
            )
            .unwrap();
            let s = Settings::open(&dir).unwrap();
            assert!(!s.collection().enabled, "{field}");
            assert!(dir.join("settings.json.corrupt").exists(), "{field}");
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn the_app_switches_are_answered_and_kept_across_a_restart() {
        let dir = scratch("app-switches");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(
            r#"{"collection":{"chatgpt":false,"claude_app":false}}"#,
        ))
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
        assert_eq!(
            (&v["collection"]["chatgpt"], &v["collection"]["claude_app"]),
            (&serde_json::json!(false), &serde_json::json!(false))
        );
        let c = Settings::open(&dir).unwrap().collection();
        assert_eq!((c.codex, c.chatgpt, c.claude_app), (true, false, false));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_with_no_screen_reads_as_off() {
        let dir = scratch("no-screen");
        fs::write(
            dir.join(FILE_NAME),
            r#"{"version":1,"collection":{"enabled":true,"claude_code":true,"codex":false}}"#,
        )
        .unwrap();
        let s = Settings::open(&dir).unwrap();
        assert!(!s.collection().screen);
        assert!(!s.collects("screen"));
        assert!(!s.collection().codex);
        let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
        assert_eq!(v["collection"]["screen"], false);
        assert_eq!(v["supports"]["screen"], false);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_screen_is_collected_only_while_all_collection_and_its_switch_are_on() {
        let dir = scratch("screen-switch");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"answered":true}"#)).unwrap();
        assert!(!s.collects("screen"));
        s.apply(update(r#"{"collection":{"screen":true}}"#))
            .unwrap();
        assert!(s.collects("screen"));
        // The window texts follow the same switch.
        assert!(s.collects(connectors::SCREEN_TEXT));
        s.apply(update(r#"{"collection":{"enabled":false}}"#))
            .unwrap();
        assert!(!s.collects("screen"));
        assert!(!s.collects(connectors::SCREEN_TEXT));
        assert!(Settings::open(&dir).unwrap().collection().screen);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_change_is_visible_to_every_clone_at_once() {
        let dir = scratch("shared");
        let s = Settings::open(&dir).unwrap();
        let reader = s.clone();
        s.apply(update(
            r#"{"model":{"model":"m2"},"collection":{"enabled":false}}"#,
        ))
        .unwrap();
        assert_eq!(reader.model().model, "m2");
        assert!(!reader.collection().enabled);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_or_empty_key_keeps_the_saved_one() {
        let dir = scratch("keepkey");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"model":{"api_key":"secret-1"}}"#))
            .unwrap();
        s.apply(update(r#"{"model":{"model":"m3"}}"#)).unwrap();
        s.apply(update(r#"{"model":{"api_key":""}}"#)).unwrap();
        assert_eq!(s.model().api_key.as_deref(), Some("secret-1"));
        assert_eq!(s.model().model, "m3");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn remove_key_leaves_no_key_in_the_file() {
        let dir = scratch("removekey");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"model":{"api_key":"secret-2"}}"#))
            .unwrap();
        assert!(
            fs::read_to_string(dir.join(FILE_NAME))
                .unwrap()
                .contains("secret-2")
        );
        s.apply(update(r#"{"model":{"remove_key":true}}"#)).unwrap();
        let text = fs::read_to_string(dir.join(FILE_NAME)).unwrap();
        assert!(!text.contains("secret-2"), "{text}");
        assert!(!text.contains("api_key\": \""), "{text}");
        assert_eq!(s.model().api_key, None);
        assert_eq!(Settings::open(&dir).unwrap().model().api_key, None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_key_together_with_remove_key_is_refused() {
        let dir = scratch("both");
        let s = Settings::open(&dir).unwrap();
        let err = s
            .apply(update(r#"{"model":{"api_key":"k","remove_key":true}}"#))
            .unwrap_err();
        assert_eq!(err, Error::InvalidKey);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_key_header_is_saved_shown_and_checked() {
        let dir = scratch("key-header");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"model":{"key_header":" x-model-accesskey "}}"#))
            .unwrap();
        assert_eq!(s.model().key_header, "x-model-accesskey");
        let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
        assert_eq!(v["model"]["key_header"], "x-model-accesskey");
        assert_eq!(
            Settings::open(&dir).unwrap().model().key_header,
            "x-model-accesskey"
        );
        for bad in ["bad name", "x:y", "content-type", "caf\u{e9}"] {
            let body = serde_json::json!({ "model": { "key_header": bad } }).to_string();
            assert_eq!(
                s.apply(update(&body)),
                Err(Error::InvalidKeyHeader),
                "{bad}"
            );
        }
        assert_eq!(s.model().key_header, "x-model-accesskey");
        s.apply(update(r#"{"model":{"key_header":""}}"#)).unwrap();
        assert_eq!(s.model().key_header, "");
        let _ = fs::remove_dir_all(dir);
    }

    fn tmp_file(dir: &Path) -> PathBuf {
        dir.join(FILE_NAME).with_extension("tmp")
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_user_only_from_the_first_byte() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("mode");
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        // A leftover temporary file with a wide mode must not be reused for the key.
        fs::write(tmp_file(&dir), b"old").unwrap();
        fs::set_permissions(tmp_file(&dir), fs::Permissions::from_mode(0o644)).unwrap();

        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"model":{"api_key":"k"}}"#)).unwrap();
        assert_eq!(mode(&dir.join(FILE_NAME)), 0o600);
        assert!(!tmp_file(&dir).exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_crash_between_the_temporary_file_and_the_rename_keeps_the_old_file() {
        let dir = scratch("crash");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"model":{"model":"old"}}"#)).unwrap();
        let before = fs::read(dir.join(FILE_NAME)).unwrap();

        // The agent dies after step one: the temporary file is written, the rename never runs.
        fs::write(tmp_file(&dir), b"half written").unwrap();
        assert_eq!(fs::read(dir.join(FILE_NAME)).unwrap(), before);

        // The next start reads the old file, and the next save replaces the leftover.
        let again = Settings::open(&dir).unwrap();
        assert_eq!(again.model().model, "old");
        again.apply(update(r#"{"model":{"model":"new"}}"#)).unwrap();
        assert_eq!(Settings::open(&dir).unwrap().model().model, "new");
        assert!(!tmp_file(&dir).exists());
        let _ = fs::remove_dir_all(dir);
    }

    /// Make every save in `dir` fail: a directory sits where the temporary file goes.
    fn block_saves(dir: &Path) {
        fs::create_dir_all(tmp_file(dir)).unwrap();
        fs::write(tmp_file(dir).join("x"), b"").unwrap();
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let dir = scratch("failsave");
        let s = Settings::open(&dir).unwrap();
        block_saves(&dir);
        let err = s.apply(update(r#"{"model":{"model":"m"}}"#)).unwrap_err();
        assert_eq!(err, Error::Storage);
        assert_eq!(s.model().model, "");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_off_save_leaves_the_unreadable_file_so_the_next_start_is_still_off() {
        let dir = scratch("failoff");
        fs::write(dir.join(FILE_NAME), b"{ not json").unwrap();
        block_saves(&dir);
        // The save of the off file fails: there are no settings, and the broken file is
        // still where it was, not gone.
        assert!(Settings::open(&dir).is_err());
        assert_eq!(fs::read(dir.join(FILE_NAME)).unwrap(), b"{ not json");
        assert!(Settings::open(&dir).is_err());

        // Once saving works again the next start comes up with collection off.
        fs::remove_dir_all(tmp_file(&dir)).unwrap();
        let s = Settings::open(&dir).unwrap();
        assert!(!s.collection().enabled);
        assert!(!Settings::open(&dir).unwrap().collection().enabled);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn addresses_are_checked_by_parsed_host() {
        let dir = scratch("urls");
        let s = Settings::open(&dir).unwrap();
        let set = |url: &str| {
            s.apply(
                Update::parse(&serde_json::json!({"model": {"base_url": url}}).to_string())
                    .unwrap(),
            )
        };
        for ok in [
            "https://api.example.com/v1",
            "http://localhost:11434/v1",
            "http://127.0.0.1:8080",
            "https://localhost",
            "",
        ] {
            assert_eq!(set(ok), Ok(()), "{ok}");
        }
        for bad in [
            "http://example.com",
            "http://localhost.example.com",
            "http://localhost.example.com/v1",
            "http://127.0.0.1.example.com",
            "http://localhostevil.com",
            "http://[::1]:8080",
            "http://0.0.0.0",
            "https://user:pass@example.com",
            "https://user@example.com",
            "http://user:pass@localhost",
            "http://localhost@example.com",
            "ftp://example.com",
            "file:///etc/passwd",
            "example.com",
            "https://",
        ] {
            assert_eq!(set(bad), Err(Error::InvalidBaseUrl), "{bad}");
        }
        // A refused address leaves the saved one in place.
        assert_eq!(s.model().base_url, "");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_bad_request_is_refused_with_a_fixed_error() {
        for body in [
            r#"{"model":{"api_key":"sk-top-secret","nope":1}}"#,
            r#"{"model":{"api_key":42}}"#,
            r#"{"model":{"api_key":"sk-top-secret""#,
            r#"["sk-top-secret"]"#,
        ] {
            assert_eq!(Update::parse(body).unwrap_err(), Error::InvalidRequest);
        }
        let dir = scratch("badkey");
        let s = Settings::open(&dir).unwrap();
        let err = s
            .apply(update(r#"{"model":{"api_key":"sk-top\nsecret"}}"#))
            .unwrap_err();
        assert_eq!(err, Error::InvalidKey);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn debug_output_hides_the_key() {
        let dir = scratch("debug");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"model":{"api_key":"sk-top-secret"}}"#))
            .unwrap();
        assert!(!format!("{s:?}").contains("sk-top-secret"));
        assert!(!format!("{:?}", s.model()).contains("sk-top-secret"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn an_unreadable_file_is_kept_aside_and_replaced_by_an_off_file() {
        let dir = scratch("broken");
        fs::write(dir.join(FILE_NAME), b"{ not json").unwrap();
        let s = Settings::open(&dir).unwrap();
        assert_eq!(s.model(), Model::default());
        // The broken file may have held an off switch: nothing is collected until the user
        // switches collection on again.
        assert!(!s.collection().enabled);
        // It counts as answered, so the follower drops what is written while collection is off,
        // as it does whenever collection is off, rather than keeping it for after the switch-on.
        assert!(s.answered() && Settings::open(&dir).unwrap().answered());
        // The recovery stands for the moment of the answer, which was in the lost file, and the
        // switch-on that answers the notice does not move it.
        let recovered_at = s.answered_at().unwrap();
        assert!(OffsetDateTime::parse(&recovered_at, &Rfc3339).is_ok());
        assert_eq!(
            Settings::open(&dir).unwrap().answered_at(),
            Some(recovered_at.clone())
        );
        let notice = |s: &Settings| {
            let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
            v["notice"].clone()
        };
        assert!(notice(&s).is_string());
        assert!(notice(&Settings::open(&dir).unwrap()).is_string());
        // Changing something else does not answer the notice.
        s.apply(update(r#"{"model":{"model":"m"}}"#)).unwrap();
        assert!(notice(&s).is_string());
        assert_eq!(
            fs::read(dir.join("settings.json.corrupt")).unwrap(),
            b"{ not json"
        );
        // ... and that holds after a restart, not only until it.
        assert!(!Settings::open(&dir).unwrap().collection().enabled);
        s.apply(update(r#"{"collection":{"enabled":true}}"#))
            .unwrap();
        assert!(s.collection().enabled);
        assert_eq!(s.answered_at(), Some(recovered_at));
        assert!(notice(&s).is_null());
        assert!(notice(&Settings::open(&dir).unwrap()).is_null());

        let _ = fs::remove_dir_all(dir);

        // A file from a newer version gets the same treatment, in a directory of its own.
        let dir = scratch("newer");
        fs::write(dir.join(FILE_NAME), br#"{"version":999}"#).unwrap();
        let s = Settings::open(&dir).unwrap();
        assert!(!s.collection().enabled);
        assert_eq!(
            fs::read(dir.join("settings.json.corrupt")).unwrap(),
            br#"{"version":999}"#
        );
        assert!(!Settings::open(&dir).unwrap().collection().enabled);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn nothing_is_collected_until_the_person_answers() {
        let dir = scratch("unanswered");
        let s = Settings::open(&dir).unwrap();
        assert!(!s.answered());
        // The switches say on, and still nothing is collected, the chat and the screen included.
        s.apply(update(r#"{"collection":{"screen":true}}"#))
            .unwrap();
        assert!(s.collection().claude_code && s.collection().screen);
        for source in TOOLS.iter().chain(&["chat", "screen"]) {
            assert!(!s.collects(source), "{source}");
        }
        assert_eq!(s.tools_off(), TOOLS);
        let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
        assert_eq!(v["answered"], false);
        // A file from before the question has no answer either.
        fs::write(
            dir.join(FILE_NAME),
            r#"{"version":1,"collection":{"enabled":true}}"#,
        )
        .unwrap();
        assert!(!Settings::open(&dir).unwrap().answered());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_answer_and_the_chosen_switches_are_saved_in_one_step_and_kept() {
        let dir = scratch("answer");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(
            r#"{"answered":true,"collection":{"enabled":true,"claude_code":true,"codex":false,
                "chatgpt":true,"claude_app":true,"screen":false}}"#,
        ))
        .unwrap();
        assert!(s.collects("claude-code") && !s.collects("codex") && s.collects("chat"));
        let again = Settings::open(&dir).unwrap();
        assert!(again.answered());
        assert!(again.collects("claude-code") && !again.collects("codex"));
        let v: serde_json::Value = serde_json::from_str(&again.get_response()).unwrap();
        assert_eq!(v["answered"], true);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn closing_the_question_answers_it_with_everything_off() {
        let dir = scratch("closed");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(
            r#"{"answered":true,"collection":{"enabled":false}}"#,
        ))
        .unwrap();
        let again = Settings::open(&dir).unwrap();
        assert!(again.answered());
        assert!(
            TOOLS
                .iter()
                .chain(&["chat", "screen"])
                .all(|t| !again.collects(t))
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn switching_collection_on_answers_the_question_and_an_answer_cannot_be_taken_back() {
        let dir = scratch("on-answers");
        let s = Settings::open(&dir).unwrap();
        s.apply(update(r#"{"collection":{"codex":false}}"#))
            .unwrap();
        assert!(!s.answered(), "a single switch is not an answer");
        s.apply(update(r#"{"collection":{"enabled":true}}"#))
            .unwrap();
        assert!(s.answered());
        assert_eq!(
            s.apply(update(r#"{"answered":false}"#)),
            Err(Error::InvalidRequest)
        );
        // Switching collection off, as "Delete everything" does, keeps the answer.
        s.apply(update(r#"{"collection":{"enabled":false}}"#))
            .unwrap();
        assert!(Settings::open(&dir).unwrap().answered());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_question_lists_every_source_this_computer_can_collect() {
        let dir = scratch("sources");
        let s = Settings::open(&dir).unwrap();
        let sources = |s: &Settings| -> serde_json::Value {
            serde_json::from_str::<serde_json::Value>(&s.get_response()).unwrap()["sources"].clone()
        };
        assert_eq!(
            sources(&s),
            serde_json::json!(["claude_code", "codex", "chatgpt", "claude_app"])
        );
        s.set_screen_supported(true);
        assert_eq!(sources(&s), serde_json::json!(SWITCHES));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_question_asks_about_every_switch_of_the_settings() {
        let fields = serde_json::to_value(Collection::default()).unwrap();
        let mut fields: Vec<&str> = fields
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .filter(|field| *field != "enabled")
            .collect();
        fields.sort_unstable();
        let mut switches = SWITCHES.to_vec();
        switches.sort_unstable();
        assert_eq!(switches, fields);
    }

    #[test]
    fn the_moment_of_the_answer_is_kept_once() {
        let dir = scratch("answered-at");
        let s = Settings::open(&dir).unwrap();
        assert_eq!(s.answered_at(), None);
        s.apply(update(
            r#"{"answered":true,"collection":{"enabled":false}}"#,
        ))
        .unwrap();
        let at = s.answered_at().unwrap();
        assert!(OffsetDateTime::parse(&at, &Rfc3339).is_ok());
        // A later answer, or switching collection on, does not move it; a restart keeps it.
        s.apply(update(r#"{"answered":true,"collection":{"enabled":true}}"#))
            .unwrap();
        assert_eq!(s.answered_at(), Some(at.clone()));
        assert_eq!(Settings::open(&dir).unwrap().answered_at(), Some(at));
        // Switching collection on is an answer too, and notes its time.
        let dir2 = scratch("answered-at-on");
        let s = Settings::open(&dir2).unwrap();
        s.apply(update(r#"{"collection":{"enabled":true}}"#))
            .unwrap();
        assert!(s.answered_at().is_some());
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(dir2);
    }

    #[test]
    fn config_dir_follows_the_platform() {
        let home = Some(PathBuf::from("/home/u"));
        assert_eq!(
            config_dir_from(Some(PathBuf::from("/x")), home.clone(), false),
            Some(PathBuf::from("/x/construct"))
        );
        assert_eq!(
            config_dir_from(None, home.clone(), false),
            Some(PathBuf::from("/home/u/.config/construct"))
        );
        assert_eq!(
            config_dir_from(Some(PathBuf::from("/x")), home, true),
            Some(PathBuf::from(
                "/home/u/Library/Application Support/construct"
            ))
        );
        assert_eq!(config_dir_from(None, None, false), None);
    }

    #[test]
    fn the_allowed_lists_are_kept_in_the_file_and_a_new_entry_is_on() {
        let dir = scratch("reads");
        let s = Settings::open(&dir).unwrap();
        let first: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
        assert_eq!(
            first["reads"],
            serde_json::json!({ "apps": [], "hosts": [] })
        );
        s.apply(update(
            r#"{"reads":{"apps":[{"bundle_id":"com.example.Zulip","name":"Zulip","on":true,"chats":["Ann"," ann","Bob"]}],
                "hosts":[{"host":"WWW.Example.org","on":true}]}}"#,
        ))
        .unwrap();
        s.apply(update(
            r#"{"reads":{"apps":[{"bundle_id":"com.example.Zulip","on":false}]}}"#,
        ))
        .unwrap();
        let again = Settings::open(&dir).unwrap();
        let v: serde_json::Value = serde_json::from_str(&again.get_response()).unwrap();
        assert_eq!(
            v["reads"]["apps"][0],
            serde_json::json!({"bundle_id": "com.example.Zulip", "name": "Zulip", "on": false, "chats": ["Ann", "Bob"]})
        );
        assert_eq!(
            v["reads"]["hosts"][0],
            serde_json::json!({"host": "example.org", "on": true, "chats": []})
        );
        // The lists are no part of the switches.
        assert!(v["collection"].get("reads").is_none());
        again
            .apply(update(
                r#"{"reads":{"apps":[{"bundle_id":"com.example.Mail"}]}}"#,
            ))
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&again.get_response()).unwrap();
        assert_eq!(v["reads"]["apps"][0]["bundle_id"], "com.example.Mail");
        assert_eq!(v["reads"]["apps"][0]["on"], true);
    }

    #[test]
    fn an_odd_entry_is_refused_and_changes_nothing() {
        let dir = scratch("reads-odd");
        let s = Settings::open(&dir).unwrap();
        for body in [
            r#"{"reads":{"apps":[{"bundle_id":" ","on":true}]}}"#,
            r#"{"reads":{"hosts":[{"host":"a/b","on":true}]}}"#,
            r#"{"reads":{"apps":[{"bundle_id":"x y"}]}}"#,
            r#"{"reads":{"apps":[{"bundle_id":"ok","on":true},{"bundle_id":""}]}}"#,
        ] {
            assert_eq!(s.apply(update(body)), Err(Error::InvalidRequest), "{body}");
        }
        let v: serde_json::Value = serde_json::from_str(&s.get_response()).unwrap();
        assert_eq!(v["reads"]["apps"], serde_json::json!([]));
    }
}
