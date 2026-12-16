use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use sha2::{Digest, Sha256};
use zeron_proto::HarnessId;

mod args;
mod binary;
mod env;
mod options;

pub use args::check_args;
pub use binary::{binary_path, check_binary, launchable_file};
pub use env::{check_common_env_name, check_env_name, check_env_value, name_for_error};
pub use options::{
    AUTO_COMPACT_WINDOW, AgentOption, CONFIG_DIR, OptionKind, SIGN_IN_METHOD, TextRule,
};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct AgentLaunch {
    pub binary: Option<PathBuf>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub secrets: BTreeSet<String>,
    pub options: BTreeMap<&'static str, serde_json::Value>,
    pub unreadable: BTreeSet<String>,
}

impl AgentLaunch {
    pub fn is_empty(&self) -> bool {
        self.binary.is_none()
            && self.args.is_empty()
            && self.env.is_empty()
            && self.options.is_empty()
            && self.unreadable.is_empty()
    }

    pub fn option(&self, option: &AgentOption) -> Option<&serde_json::Value> {
        self.options.get(option.key)
    }

    pub fn check_secrets(&self) -> Result<(), crate::HarnessError> {
        match self.unreadable.first() {
            Some(name) => Err(crate::HarnessError::Protocol(format!(
                "the secret variable {} couldn't be read, so the agent didn't start. Enter its value again in the agent's settings.",
                name_for_error(name)
            ))),
            None => Ok(()),
        }
    }

    pub fn apply_env(&self, cmd: &mut crate::process::Command) -> Result<(), crate::HarnessError> {
        self.check_secrets()?;
        for (key, value) in &self.env {
            cmd.env(key, value);
        }
        Ok(())
    }

    pub fn config_dir(&self) -> Option<PathBuf> {
        self.option(&CONFIG_DIR)
            .and_then(serde_json::Value::as_str)
            .map(PathBuf::from)
    }

    pub fn config_dir_problem(&self) -> Option<&'static str> {
        match CONFIG_DIR.check(self.option(&CONFIG_DIR)?) {
            Err(error) if error.code != "dir_not_found" => Some(error.code),
            _ => None,
        }
    }

    pub fn apply_config_dir(
        &self,
        id: HarnessId,
        cmd: &mut crate::process::Command,
    ) -> Result<(), crate::HarnessError> {
        if let (Some(name), Some(dir)) = (config_dir_variable(id), self.config_dir()) {
            if self.config_dir_problem().is_some() {
                return Err(crate::HarnessError::Protocol(
                    "the config directory in the agent's settings isn't a folder Zeron can use, so the agent didn't start. Fix it in the agent's settings.".into(),
                ));
            }
            cmd.env(name, dir);
        }
        Ok(())
    }

    pub fn fingerprint(&self) -> [u8; 32] {
        let mut hash = Sha256::new();
        self.hash_into(&mut hash);
        hash.finalize().into()
    }

    pub(crate) fn hash_into(&self, hash: &mut Sha256) {
        if self.is_empty() {
            return;
        }
        let mut field = |bytes: &[u8]| {
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        };
        match &self.binary {
            Some(binary) => {
                field(b"binary");
                field(binary.as_os_str().as_encoded_bytes());
            }
            None => field(b"found"),
        }
        field(&(self.args.len() as u64).to_le_bytes());
        for arg in &self.args {
            field(arg.as_bytes());
        }
        for (key, value) in &self.env {
            field(key.as_bytes());
            field(value.as_bytes());
        }
        for (key, value) in &self.options {
            field(b"option");
            field(key.as_bytes());
            field(value.to_string().as_bytes());
        }
        for name in &self.unreadable {
            field(b"unreadable");
            field(name.as_bytes());
        }
    }
}

impl std::fmt::Debug for AgentLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentLaunch")
            .field("binary", &self.binary)
            .field("args", &self.args.len())
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("options", &self.options)
            .field("unreadable", &self.unreadable)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchError {
    pub code: &'static str,
    pub detail: Option<String>,
}

impl LaunchError {
    pub fn new(code: &'static str) -> Self {
        Self { code, detail: None }
    }

    pub fn about(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Binary,
    Args,
    Env,
    Option(&'static AgentOption),
}

impl Field {
    pub fn as_str(self) -> &'static str {
        match self {
            Field::Binary => "binary",
            Field::Args => "args",
            Field::Env => "env",
            Field::Option(option) => option.key,
        }
    }
}

const ALL_FIELDS: &[Field] = &[Field::Binary, Field::Args, Field::Env];
const CLAUDE_FIELDS: &[Field] = &[
    Field::Binary,
    Field::Args,
    Field::Env,
    Field::Option(&CONFIG_DIR),
    Field::Option(&AUTO_COMPACT_WINDOW),
];
const CODEX_FIELDS: &[Field] = &[
    Field::Binary,
    Field::Args,
    Field::Env,
    Field::Option(&CONFIG_DIR),
];
const OWN_FIELDS: &[Field] = &[
    Field::Binary,
    Field::Args,
    Field::Env,
    Field::Option(&SIGN_IN_METHOD),
];
const REGISTRY_FIELDS: &[Field] = &[Field::Binary, Field::Env, Field::Option(&SIGN_IN_METHOD)];
const ENV_ONLY: &[Field] = &[Field::Env];

pub fn fields(id: HarnessId) -> &'static [Field] {
    match id {
        HarnessId::ClaudeCode => CLAUDE_FIELDS,
        HarnessId::Codex => CODEX_FIELDS,
        HarnessId::Pi
        | HarnessId::Opencode
        | HarnessId::Fx
        | HarnessId::Hermes
        | HarnessId::Devin
        | HarnessId::Grok
        | HarnessId::Muse => ALL_FIELDS,
        HarnessId::Cursor | HarnessId::Antigravity => ENV_ONLY,
        HarnessId::Registry(agent)
            if agent
                .registry_id()
                .starts_with(crate::acp_registry::OWN_PREFIX) =>
        {
            OWN_FIELDS
        }
        HarnessId::Registry(_) => REGISTRY_FIELDS,
        _ => &[],
    }
}

pub fn supports(id: HarnessId) -> bool {
    !fields(id).is_empty()
}

pub fn option_field(id: HarnessId, key: &str) -> Option<&'static AgentOption> {
    fields(id).iter().find_map(|field| match field {
        Field::Option(option) if option.key == key => Some(*option),
        _ => None,
    })
}

pub fn config_dir_variable(id: HarnessId) -> Option<&'static str> {
    match id {
        HarnessId::ClaudeCode => Some("CLAUDE_CONFIG_DIR"),
        HarnessId::Codex => Some("CODEX_HOME"),
        _ => None,
    }
}

pub fn config_dir(id: HarnessId) -> Option<PathBuf> {
    let name = config_dir_variable(id)?;
    get(id).config_dir().or_else(|| {
        std::env::var_os(name)
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
    })
}

pub fn config_dir_in(id: HarnessId, env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let name = config_dir_variable(id)?;
    env.get(name)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| config_dir(id))
}

pub(super) fn has_bad_control(value: &str) -> bool {
    value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
}

pub fn validate_configured_binary(
    id: HarnessId,
    path: &Path,
) -> Result<PathBuf, crate::HarnessError> {
    if launchable_file(path) {
        return Ok(path.to_path_buf());
    }
    let agent = match id {
        HarnessId::ClaudeCode => "Claude Code",
        HarnessId::Codex => "Codex",
        HarnessId::Pi => "Pi",
        HarnessId::Fx => "fx",
        HarnessId::Hermes => "Hermes",
        HarnessId::Devin => "Devin",
        HarnessId::Grok => "Grok",
        HarnessId::Muse => "Muse Code",
        HarnessId::Opencode => "OpenCode",
        _ => id.as_str(),
    };
    Err(crate::HarnessError::NotInstalled(format!(
        "{} can't be run. Change it in Settings › Providers › {agent}.",
        path.display()
    )))
}

fn table() -> &'static RwLock<HashMap<HarnessId, Arc<AgentLaunch>>> {
    static TABLE: OnceLock<RwLock<HashMap<HarnessId, Arc<AgentLaunch>>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

const MIN_REDACTED_BYTES: usize = 8;
const REMEMBERED_VALUES: usize = 256;
const REDACTED: &str = "[redacted]";

#[derive(Clone, PartialEq, Eq)]
struct Redaction {
    value: String,
    whole_word: bool,
}

fn redaction_for(value: &str) -> Option<Redaction> {
    if value.len() < 4
        || value.trim().is_empty()
        || value.eq_ignore_ascii_case("true")
        || value.eq_ignore_ascii_case("false")
    {
        return None;
    }
    Some(Redaction {
        value: value.to_owned(),
        whole_word: value.len() < MIN_REDACTED_BYTES,
    })
}

fn escaped_rendering(value: &str) -> Option<String> {
    let encoded = serde_json::to_string(value).ok()?;
    let escaped = encoded.strip_prefix('"')?.strip_suffix('"')?;
    (escaped != value).then(|| escaped.to_owned())
}

fn node_inspect_rendering(value: &str) -> String {
    let escape_single_quote = value.contains('"') && (value.contains('`') || value.contains("${"));
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '\'' if escape_single_quote => escaped.push_str("\\'"),
            '\x08' => escaped.push_str("\\b"),
            '\t' => escaped.push_str("\\t"),
            '\n' => escaped.push_str("\\n"),
            '\x0c' => escaped.push_str("\\f"),
            '\r' => escaped.push_str("\\r"),
            c if c.is_control() => write!(escaped, "\\x{:02X}", c as u32).unwrap(),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn punctuated_rendering(
    value: &str,
    backslash: bool,
    double_quote: bool,
    single_quote: bool,
) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' if backslash => escaped.push_str("\\\\"),
            '"' if double_quote => escaped.push_str("\\\""),
            '\'' if single_quote => escaped.push_str("\\'"),
            _ => escaped.push(character),
        }
    }
    escaped
}

fn push_rendering(renderings: &mut Vec<String>, value: &str, rendering: String) {
    if rendering != value && !renderings.contains(&rendering) {
        renderings.push(rendering);
    }
}

fn escaped_renderings(value: &str) -> Vec<String> {
    let mut renderings = Vec::new();
    for (backslash, double_quote, single_quote) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (true, true, false),
        (true, false, true),
        (false, true, true),
        (true, true, true),
    ] {
        push_rendering(
            &mut renderings,
            value,
            punctuated_rendering(value, backslash, double_quote, single_quote),
        );
    }
    push_rendering(&mut renderings, value, node_inspect_rendering(value));
    if let Some(json) = escaped_rendering(value) {
        push_rendering(&mut renderings, value, json.clone());
        push_rendering(&mut renderings, value, json.replace('\'', "\\'"));
    }
    renderings
}

fn redactions_for(value: &str) -> Vec<Redaction> {
    let Some(base) = redaction_for(value) else {
        return Vec::new();
    };
    let mut redactions = vec![base.clone()];
    for escaped in escaped_renderings(&base.value) {
        redactions.push(Redaction {
            value: escaped,
            whole_word: base.whole_word,
        });
    }
    redactions
}

struct RememberedValues {
    order: VecDeque<String>,
    values: HashSet<String>,
    ready: Vec<Redaction>,
}

impl RememberedValues {
    fn remember(&mut self, value: &str) {
        if redaction_for(value).is_none() || self.values.contains(value) {
            return;
        }
        let value = value.to_owned();
        self.values.insert(value.clone());
        self.order.push_back(value);
        while self.order.len() > REMEMBERED_VALUES {
            if let Some(oldest) = self.order.pop_front() {
                self.values.remove(&oldest);
            }
        }
    }

    fn rebuild(&mut self, table: &HashMap<HarnessId, Arc<AgentLaunch>>) {
        let mut values: Vec<String> = table
            .values()
            .flat_map(|launch| {
                launch.env.iter().filter_map(|(name, value)| {
                    launch.secrets.contains(name).then_some(value)
                })
            })
            .filter(|value| !value.trim().is_empty())
            .cloned()
            .collect();
        values.extend(self.values.iter().cloned());
        values.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        values.dedup();
        let mut ready = Vec::new();
        for value in values {
            ready.extend(redactions_for(&value));
            for line in value.lines().map(str::trim) {
                ready.extend(redactions_for(line));
            }
        }
        ready.sort_by(|a, b| {
            b.value
                .len()
                .cmp(&a.value.len())
                .then_with(|| a.value.cmp(&b.value))
                .then_with(|| a.whole_word.cmp(&b.whole_word))
        });
        ready.dedup_by(|a, b| a.value == b.value && a.whole_word == b.whole_word);
        self.ready = ready;
    }
}

fn remembered_values() -> &'static RwLock<RememberedValues> {
    static VALUES: OnceLock<RwLock<RememberedValues>> = OnceLock::new();
    VALUES.get_or_init(|| {
        RwLock::new(RememberedValues {
            order: VecDeque::new(),
            values: HashSet::new(),
            ready: Vec::new(),
        })
    })
}

const PENDING_WAIT: Duration = Duration::from_secs(10);

fn pending() -> &'static (Mutex<HashSet<HarnessId>>, Condvar) {
    static PENDING: OnceLock<(Mutex<HashSet<HarnessId>>, Condvar)> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

pub fn set_pending(id: HarnessId, launch: AgentLaunch) {
    let (ids, _) = pending();
    let mut ids = ids.lock().unwrap_or_else(PoisonError::into_inner);
    publish(id, launch);
    ids.insert(id);
}

pub fn set(id: HarnessId, launch: AgentLaunch) {
    let (ids, ready) = pending();
    let mut ids = ids.lock().unwrap_or_else(PoisonError::into_inner);
    publish(id, launch);
    if ids.remove(&id) {
        ready.notify_all();
    }
}

fn wait_until_read(id: HarnessId) {
    let (ids, ready) = pending();
    let ids = ids.lock().unwrap_or_else(PoisonError::into_inner);
    if ids.contains(&id) {
        drop(
            ready
                .wait_timeout_while(ids, PENDING_WAIT, |ids| ids.contains(&id))
                .unwrap_or_else(PoisonError::into_inner),
        );
    }
}

fn publish(id: HarnessId, launch: AgentLaunch) {
    let mut table = table().write().unwrap_or_else(PoisonError::into_inner);
    let mut remembered = remembered_values()
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    for (name, value) in &launch.env {
        if launch.secrets.contains(name) {
            remembered.remember(value);
        }
    }
    if launch.is_empty() {
        table.remove(&id);
    } else {
        table.insert(id, Arc::new(launch));
    }
    remembered.rebuild(&table);
}

fn ascii_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn replace_whole_word(text: &str, value: &str) -> Option<String> {
    let mut replaced = String::new();
    let mut offset = 0;
    let mut search = 0;
    let mut found = false;
    while search < text.len() {
        let Some(start) = text[search..].find(value).map(|index| search + index) else {
            break;
        };
        let end = start + value.len();
        let before = start > 0 && ascii_word_byte(text.as_bytes()[start - 1]);
        let after = end < text.len() && ascii_word_byte(text.as_bytes()[end]);
        if before || after {
            search = start + 1;
            while search < text.len() && !text.is_char_boundary(search) {
                search += 1;
            }
            continue;
        }
        replaced.push_str(&text[offset..start]);
        replaced.push_str(REDACTED);
        offset = end;
        search = end;
        found = true;
    }
    if !found {
        return None;
    }
    replaced.push_str(&text[offset..]);
    Some(replaced)
}

pub fn redact(text: &str) -> Cow<'_, str> {
    let remembered = remembered_values()
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    let mut redacted = Cow::Borrowed(text);
    for redaction in &remembered.ready {
        if !redacted.contains(&redaction.value) {
            continue;
        }
        let mut changed = false;
        let parts: Vec<Cow<'_, str>> = redacted
            .split(REDACTED)
            .map(|part| {
                let replaced = if redaction.whole_word {
                    replace_whole_word(part, &redaction.value)
                } else if part.contains(&redaction.value) {
                    Some(part.replace(&redaction.value, REDACTED))
                } else {
                    None
                };
                match replaced {
                    Some(replaced) => {
                        changed = true;
                        Cow::Owned(replaced)
                    }
                    None => Cow::Borrowed(part),
                }
            })
            .collect();
        if changed {
            redacted = Cow::Owned(parts.join(REDACTED));
        }
    }
    redacted
}

pub fn get(id: HarnessId) -> Arc<AgentLaunch> {
    wait_until_read(id);
    table()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&id)
        .cloned()
        .unwrap_or_default()
}

pub fn fingerprint(id: HarnessId) -> [u8; 32] {
    get(id).fingerprint()
}

pub(crate) fn hash_into(hash: &mut Sha256, id: HarnessId) {
    get(id).hash_into(hash);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> AgentLaunch {
        AgentLaunch {
            args: list.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    fn env_only(entries: &[(&str, &str)]) -> AgentLaunch {
        AgentLaunch {
            env: entries
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            secrets: entries.iter().map(|(key, _)| (*key).to_owned()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn redact_hides_values_inside_a_longer_line() {
        let id = HarnessId::Grok;
        let value = "inside-line-value-12345";
        set(id, env_only(&[("TOKEN", value)]));
        let text = format!("command failed with prefix {value} suffix");
        assert_eq!(
            redact(&text).as_ref(),
            "command failed with prefix [redacted] suffix"
        );
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_replaces_containing_values_before_their_parts() {
        let id = HarnessId::Devin;
        let containing = "nested-launch-value-123456789";
        let part = "launch-value-123";
        set(
            id,
            env_only(&[("CONTAINING", containing), ("PART", part)]),
        );
        let text = format!("{containing} then {part}");
        assert_eq!(redact(&text).as_ref(), "[redacted] then [redacted]");
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_hides_short_secrets_only_as_whole_words() {
        let id = HarnessId::Hermes;
        set(id, env_only(&[("SHORT", "z9xy")]));
        assert_eq!(
            redact("z9xy xz9xy z9xyx _z9xy z9xy_ z9xy.").as_ref(),
            "[redacted] xz9xy z9xyx _z9xy z9xy_ [redacted]."
        );
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_finds_a_whole_word_after_an_overlapping_rejection() {
        let id = HarnessId::Registry(
            zeron_proto::RegistryAgent::new("overlapping-redaction").unwrap(),
        );
        set(id, env_only(&[("SHORT", "q#q#")]));
        assert_eq!(redact("q#q#q#").as_ref(), "q#[redacted]");
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_hides_escaped_renderings_of_a_secret() {
        let id = HarnessId::Registry(
            zeron_proto::RegistryAgent::new("escaped-redaction").unwrap(),
        );
        let proxy = "http://user:pa\\ss@host:8080";
        let quoted = "json-secret-\"quote\"\\slash\nsecond-line-9f3a";
        set(
            id,
            env_only(&[("HTTPS_PROXY", proxy), ("QUOTED", quoted)]),
        );
        let node = "TypeError: Invalid URL ... input: 'http://user:pa\\\\ss@host:8080'";
        assert_eq!(
            redact(node).as_ref(),
            "TypeError: Invalid URL ... input: '[redacted]'"
        );
        let json = serde_json::json!({ "error": quoted }).to_string();
        assert_eq!(redact(&json).as_ref(), r#"{"error":"[redacted]"}"#);
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_hides_each_escaped_rendering_of_mixed_quotes_and_backslashes() {
        let id = HarnessId::Registry(
            zeron_proto::RegistryAgent::new("mixed-escaped-redaction").unwrap(),
        );
        let value = r#"mixed-aa"bb\cc'dd"#;
        set(id, env_only(&[("QUOTED", value)]));
        let renderings = [
            r#"mixed-aa"bb\\cc'dd"#,
            r#"mixed-aa\"bb\cc'dd"#,
            r#"mixed-aa\"bb\\cc'dd"#,
            r#"mixed-aa"bb\cc\'dd"#,
            r#"mixed-aa"bb\\cc\'dd"#,
            r#"mixed-aa\"bb\cc\'dd"#,
            r#"mixed-aa\"bb\\cc\'dd"#,
        ];
        for rendering in renderings {
            let text = format!("input: '{rendering}'");
            assert_eq!(
                redact(&text).as_ref(),
                "input: '[redacted]'",
                "rendering: {rendering}"
            );
        }
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_hides_node_inspected_secrets_without_masking_similar_urls() {
        let id = HarnessId::Registry(
            zeron_proto::RegistryAgent::new("node-inspect-redaction").unwrap(),
        );
        for (value, literal) in [
            (
                "http://fixture:bad\"pa\\ss@proxy.\tinvalid:8080",
                r#"'http://fixture:bad"pa\\ss@proxy.\tinvalid:8080'"#,
            ),
            (
                "http://fixture:\"ab\\cd@x\t:8",
                r#"'http://fixture:"ab\\cd@x\t:8'"#,
            ),
            ("http://fixture:ab'\\\tcd@x:8", r#""http://fixture:ab'\\\tcd@x:8""#),
            ("both'\"\x08\t\n\x0c\r\x0b\x7f", r#"`both'"\b\t\n\f\r\x0B\x7F`"#),
            ("both'\"${x}\u{009f}", r#"'both\'"${x}\x9F'"#),
            ("all\'\"`\r", r#"'all\'"`\r'"#),
        ] {
            set(id, env_only(&[("HTTPS_PROXY", value)]));
            let quote = &literal[..1];
            assert_eq!(
                redact(&format!("input: {literal}")),
                format!("input: {quote}[redacted]{quote}")
            );
        }
        let harmless = "could not connect to http://fixture:8080";
        assert_eq!(redact(harmless), harmless);
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redacting_again_leaves_an_earlier_mark_alone() {
        let id = HarnessId::Registry(zeron_proto::RegistryAgent::new("mark-redaction").unwrap());
        let launch = env_only(&[("FIRST", "redacted"), ("SECOND", "first-long-secret")]);
        set(id, launch);
        let once = redact("token redacted and first-long-secret failed").into_owned();
        assert_eq!(once, "token [redacted] and [redacted] failed");
        assert_eq!(redact(&once), once);
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redaction_depends_on_length_and_content() {
        let id = HarnessId::ClaudeCode;
        set(
            id,
            env_only(&[
                ("PIN", "861204"),
                ("FOUR", "wxyz"),
                ("TOKEN", "sk-live-9f"),
                ("ONE", "1"),
                ("LOWER", "true"),
                ("UPPER", "TRUE"),
                ("LINES", "ab12c\n  de34f  "),
            ]),
        );
        let cases = [
            ("pin 861204.", "pin [redacted]."),
            ("pre861204post", "pre861204post"),
            ("wxyz xwxyz", "[redacted] xwxyz"),
            ("xxsk-live-9fyy", "xx[redacted]yy"),
            ("count 1 or a1b", "count 1 or a1b"),
            ("DEBUG=true or TRUE", "DEBUG=true or TRUE"),
            ("ab12c xab12c de34f", "[redacted] xab12c [redacted]"),
        ];
        for (input, expected) in cases {
            assert_eq!(redact(input).as_ref(), expected, "input: {input}");
        }
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_skips_empty_and_whitespace_secrets() {
        let id = HarnessId::Antigravity;
        set(id, env_only(&[("EMPTY", ""), ("BLANK", " \t\n  ")]));
        let text = "empty and whitespace secrets leave this line untouched";
        assert_eq!(redact(text).as_ref(), text);
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_hides_each_long_line_of_a_multiline_secret() {
        let id = HarnessId::Muse;
        let first = "multiline-first-12345";
        let second = "multiline-second-12345";
        let value = format!("{first}\n  {second}  \nabc");
        set(id, env_only(&[("TOKEN", &value)]));
        let text = format!("{first} then {second} then abc");
        assert_eq!(
            redact(&text).as_ref(),
            "[redacted] then [redacted] then abc"
        );
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_uses_secret_marks_and_not_plain_values() {
        let id = HarnessId::Cursor;
        let mut launch = env_only(&[("NODE_ENV", "production")]);
        launch.secrets.clear();
        set(id, launch.clone());
        assert_eq!(
            redact("NODE_ENV=production").as_ref(),
            "NODE_ENV=production"
        );
        launch.secrets.insert("NODE_ENV".into());
        set(id, launch);
        assert_eq!(
            redact("NODE_ENV=production").as_ref(),
            "NODE_ENV=[redacted]"
        );
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_still_hides_values_since_replaced() {
        let id = HarnessId::Fx;
        let replaced = "replaced-launch-value-12345";
        let current = "current-launch-value-12345";
        set(id, env_only(&[("TOKEN", replaced)]));
        set(id, env_only(&[("TOKEN", current)]));
        let text = format!("{replaced} and {current}");
        assert_eq!(redact(&text).as_ref(), "[redacted] and [redacted]");
        set(id, AgentLaunch::default());
    }

    #[test]
    fn every_part_changes_the_fingerprint_and_empty_clears() {
        let id = HarnessId::Mock;
        let none = fingerprint(id);
        set(id, args(&["a", "b"]));
        let two = fingerprint(id);
        assert_ne!(two, none);
        set(id, args(&["ab"]));
        assert_ne!(fingerprint(id), two, "words keep their edges");
        set(
            id,
            AgentLaunch {
                binary: Some("/bin/a".into()),
                ..Default::default()
            },
        );
        let binary = fingerprint(id);
        assert!(binary != none && binary != two);
        set(
            id,
            AgentLaunch {
                env: BTreeMap::from([("A".into(), "1".into())]),
                ..Default::default()
            },
        );
        let env = fingerprint(id);
        assert!(![none, two, binary].contains(&env));
        set(
            id,
            AgentLaunch {
                options: BTreeMap::from([(AUTO_COMPACT_WINDOW.key, "300000".into())]),
                ..Default::default()
            },
        );
        let option = fingerprint(id);
        assert!(![none, two, binary, env].contains(&option));
        set(
            id,
            AgentLaunch {
                options: BTreeMap::from([(AUTO_COMPACT_WINDOW.key, "400000".into())]),
                ..Default::default()
            },
        );
        assert!(![none, two, binary, env, option].contains(&fingerprint(id)));
        set(id, AgentLaunch::default());
        assert_eq!(fingerprint(id), none);
        assert!(get(id).is_empty());
    }

    #[test]
    fn the_config_dir_changes_the_fingerprint() {
        let id =
            HarnessId::Registry(zeron_proto::RegistryAgent::new("config-dir-fingerprint").unwrap());
        let with_dir = |dir: &str| AgentLaunch {
            options: BTreeMap::from([(CONFIG_DIR.key, dir.into())]),
            ..Default::default()
        };
        let none = fingerprint(id);
        set(id, with_dir("/tmp/one"));
        let one = fingerprint(id);
        set(id, with_dir("/tmp/two"));
        assert!(![none, one].contains(&fingerprint(id)));
        assert_ne!(one, none);
        set(id, AgentLaunch::default());
    }

    #[test]
    fn the_config_dir_comes_from_the_run_env_then_the_settings() {
        let id = HarnessId::Codex;
        let configured = AgentLaunch {
            options: BTreeMap::from([(CONFIG_DIR.key, "/tmp/zeron-codex-home".into())]),
            ..Default::default()
        };
        set(id, configured.clone());
        assert_eq!(config_dir(id), Some(PathBuf::from("/tmp/zeron-codex-home")));
        let mut env = BTreeMap::new();
        assert_eq!(
            config_dir_in(id, &env),
            Some(PathBuf::from("/tmp/zeron-codex-home"))
        );
        env.insert("CODEX_HOME".to_owned(), "/managed".to_owned());
        assert_eq!(config_dir_in(id, &env), Some(PathBuf::from("/managed")));
        let temp = tempfile::tempdir().unwrap();
        let binary = temp.path().join("codex");
        std::fs::write(&binary, "").unwrap();
        let hash = || {
            crate::model_context::context(id, &binary, &[])
                .unwrap()
                .hash
        };
        let home = temp.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let mut moved = configured.clone();
        moved
            .options
            .insert(CONFIG_DIR.key, home.to_string_lossy().into_owned().into());
        set(id, moved);
        std::fs::write(home.join("auth.json"), "first").unwrap();
        let first = hash();
        std::fs::write(home.join("auth.json"), "second").unwrap();
        assert_ne!(hash(), first);
        set(id, AgentLaunch::default());
        assert_eq!(config_dir_variable(HarnessId::Pi), None);
        assert_eq!(config_dir(HarnessId::Pi), None);

        let mut cmd = crate::process::Command::new("codex");
        configured.apply_config_dir(id, &mut cmd).unwrap();
        configured.apply_config_dir(HarnessId::Pi, &mut cmd).unwrap();
        let envs: Vec<_> = cmd.as_std().get_envs().collect();
        assert_eq!(
            envs,
            [(
                std::ffi::OsStr::new("CODEX_HOME"),
                Some(std::ffi::OsStr::new("/tmp/zeron-codex-home"))
            )]
        );
    }

    #[test]
    fn a_config_dir_that_isnt_a_folder_refuses_the_spawn() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("codex-home");
        std::fs::write(&file, "").unwrap();
        for (value, problem) in [
            (file.to_string_lossy().into_owned(), Some("not_a_dir")),
            ("codex-home".to_owned(), Some("not_absolute_dir")),
            (temp.path().join("missing").to_string_lossy().into_owned(), None),
        ] {
            let launch = AgentLaunch {
                options: BTreeMap::from([(CONFIG_DIR.key, value.clone().into())]),
                ..Default::default()
            };
            assert_eq!(launch.config_dir_problem(), problem, "{value}");
            let mut cmd = crate::process::Command::new("codex");
            let applied = launch.apply_config_dir(HarnessId::Codex, &mut cmd);
            assert_eq!(applied.is_err(), problem.is_some(), "{value}");
            let envs = cmd.as_std().get_envs().count();
            assert_eq!(envs, usize::from(problem.is_none()), "{value}");
        }
    }

    #[test]
    fn secret_marks_do_not_change_the_fingerprint() {
        let id = HarnessId::Opencode;
        let mut launch = env_only(&[("TOKEN", "fingerprint-secret-12345")]);
        launch.secrets.clear();
        set(id, launch.clone());
        let unmarked = fingerprint(id);
        launch.secrets.insert("TOKEN".into());
        set(id, launch);
        assert_eq!(fingerprint(id), unmarked);
        set(id, AgentLaunch::default());
    }

    #[test]
    fn remembered_values_stay_bounded_but_current_secrets_are_ready() {
        let current = "current-secret-value-12345";
        let mut remembered = RememberedValues {
            order: VecDeque::new(),
            values: HashSet::new(),
            ready: Vec::new(),
        };
        remembered.remember(current);
        for index in 0..REMEMBERED_VALUES {
            remembered.remember(&format!("replaced-{index}-secret-value"));
        }
        assert_eq!(remembered.values.len(), REMEMBERED_VALUES);
        assert!(!remembered.values.contains(current));
        let mut table = HashMap::new();
        table.insert(HarnessId::Pi, Arc::new(env_only(&[("TOKEN", current)])));
        remembered.rebuild(&table);
        assert!(
            remembered
                .ready
                .iter()
                .any(|redaction| redaction.value == current)
        );
    }

    #[test]
    fn fields_follow_each_agent() {
        assert_eq!(
            fields(HarnessId::ClaudeCode),
            [
                Field::Binary,
                Field::Args,
                Field::Env,
                Field::Option(&CONFIG_DIR),
                Field::Option(&AUTO_COMPACT_WINDOW)
            ]
        );
        assert_eq!(
            fields(HarnessId::Codex),
            [
                Field::Binary,
                Field::Args,
                Field::Env,
                Field::Option(&CONFIG_DIR)
            ]
        );
        assert_eq!(
            option_field(HarnessId::ClaudeCode, "auto_compact_window"),
            Some(&AUTO_COMPACT_WINDOW)
        );
        assert_eq!(option_field(HarnessId::Codex, "auto_compact_window"), None);
        assert_eq!(
            option_field(HarnessId::Codex, "config_dir"),
            Some(&CONFIG_DIR)
        );
        assert_eq!(option_field(HarnessId::Pi, "config_dir"), None);
        for id in [
            HarnessId::Pi,
            HarnessId::Opencode,
            HarnessId::Fx,
            HarnessId::Hermes,
            HarnessId::Devin,
            HarnessId::Grok,
            HarnessId::Muse,
        ] {
            assert_eq!(
                fields(id),
                [Field::Binary, Field::Args, Field::Env],
                "{id:?}"
            );
        }
        for id in [HarnessId::Cursor, HarnessId::Antigravity] {
            assert_eq!(fields(id), [Field::Env], "{id:?}");
        }
        assert!(fields(HarnessId::Mock).is_empty());
        let registry = |id| HarnessId::Registry(zeron_proto::RegistryAgent::new(id).unwrap());
        assert_eq!(
            fields(registry("fields-test")),
            [Field::Binary, Field::Env, Field::Option(&SIGN_IN_METHOD)]
        );
        assert_eq!(
            fields(registry("own.fields-test")),
            [
                Field::Binary,
                Field::Args,
                Field::Env,
                Field::Option(&SIGN_IN_METHOD)
            ]
        );
        for id in HarnessId::ALL {
            assert_eq!(supports(id), !fields(id).is_empty(), "{id:?}");
        }
    }

    #[test]
    fn a_configured_binary_that_cant_run_names_the_agent_settings_page() {
        let missing = Path::new("/nonexistent/zeron-agent");
        for (id, name) in [
            (HarnessId::Fx, "fx"),
            (HarnessId::Hermes, "Hermes"),
            (HarnessId::Devin, "Devin"),
            (HarnessId::Grok, "Grok"),
            (HarnessId::Muse, "Muse Code"),
            (HarnessId::Opencode, "OpenCode"),
        ] {
            let error = validate_configured_binary(id, missing).unwrap_err();
            assert_eq!(
                error.to_string(),
                crate::HarnessError::NotInstalled(format!(
                    "{} can't be run. Change it in Settings › Providers › {name}.",
                    missing.display()
                ))
                .to_string()
            );
        }
    }

    #[test]
    fn an_unreadable_secret_refuses_the_spawn_and_names_only_the_variable() {
        let launch = AgentLaunch {
            env: BTreeMap::from([("PLAIN".into(), "plain-value-1234".into())]),
            unreadable: BTreeSet::from(["TOKEN".into()]),
            ..Default::default()
        };
        assert!(!launch.is_empty());
        assert_ne!(launch.fingerprint(), AgentLaunch::default().fingerprint());
        let mut cmd = crate::process::Command::new("agent");
        let error = launch.apply_env(&mut cmd).unwrap_err().to_string();
        assert!(error.contains("TOKEN"), "{error}");
        assert!(!error.contains("plain-value-1234"), "{error}");
        let readable = AgentLaunch {
            unreadable: BTreeSet::new(),
            ..launch
        };
        assert!(readable.apply_env(&mut cmd).is_ok());
    }

    #[test]
    fn get_waits_while_an_agents_secrets_are_being_read() {
        let id = HarnessId::Registry(zeron_proto::RegistryAgent::new("pending-secrets").unwrap());
        let value = "pending-secret-value-12345";
        set_pending(
            id,
            AgentLaunch {
                unreadable: BTreeSet::from(["TOKEN".into()]),
                ..Default::default()
            },
        );
        let reader = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            set(id, env_only(&[("TOKEN", value)]));
        });
        let launch = get(id);
        reader.join().unwrap();
        assert_eq!(launch.env.get("TOKEN").map(String::as_str), Some(value));
        assert!(launch.unreadable.is_empty());
        assert_eq!(redact(value).as_ref(), "[redacted]");
        set(id, AgentLaunch::default());
    }

    #[test]
    fn debug_names_variables_without_their_values() {
        let launch = AgentLaunch {
            args: vec!["--key=sk-hidden".into()],
            env: BTreeMap::from([("TOKEN".into(), "sk-hidden".into())]),
            ..Default::default()
        };
        let text = format!("{launch:?}");
        assert!(text.contains("TOKEN") && !text.contains("sk-hidden"), "{text}");
    }
}
