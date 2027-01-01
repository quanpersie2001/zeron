use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use sha2::{Digest, Sha256};
use zeron_proto::HarnessId;

mod args;
mod binary;
mod env;
mod options;

pub use args::check_args;
pub use binary::{binary_path, check_binary, launchable_file};
pub(crate) use env::valid_env_name;
pub use env::{
    check_common_env_name, check_env_name, check_env_value, check_registry_env_name, name_for_error,
};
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
}

impl AgentLaunch {
    pub fn is_empty(&self) -> bool {
        self.binary.is_none()
            && self.args.is_empty()
            && self.env.is_empty()
            && self.options.is_empty()
    }

    pub fn option(&self, option: &AgentOption) -> Option<&serde_json::Value> {
        self.options.get(option.key)
    }

    pub fn apply_env(&self, cmd: &mut crate::process::Command) {
        for (key, value) in &self.env {
            cmd.env(key, value);
        }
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
    }
}

impl std::fmt::Debug for AgentLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentLaunch")
            .field("binary", &self.binary)
            .field("args", &self.args.len())
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .field("options", &self.options)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LaunchError {
    pub code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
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

/// Only built-in CLIs have executable environment overrides. The second
/// variable, where present, also enables the config directory setting.
fn cli_env(id: HarnessId) -> Option<(&'static str, Option<&'static str>)> {
    use HarnessId::*;
    Some(match id {
        ClaudeCode => ("CLAUDE_CODE_EXECUTABLE", Some("CLAUDE_CONFIG_DIR")),
        Codex => ("CODEX_EXECUTABLE", Some("CODEX_HOME")),
        Grok => ("GROK_EXECUTABLE", Some("GROK_HOME")),
        Hermes => ("HERMES_EXECUTABLE", Some("HERMES_HOME")),
        Pi => ("PI_EXECUTABLE", Some("PI_CODING_AGENT_DIR")),
        Opencode => ("OPENCODE_EXECUTABLE", Some("XDG_DATA_HOME")),
        Muse => ("MUSE_EXECUTABLE", Some("XDG_CONFIG_HOME")),
        Devin => ("DEVIN_EXECUTABLE", None),
        Fx => ("FX_EXECUTABLE", None),
        _ => return None,
    })
}

pub fn fields(id: HarnessId) -> &'static [Field] {
    use Field::*;
    match id {
        HarnessId::ClaudeCode => &[
            Binary,
            Args,
            Env,
            Option(&CONFIG_DIR),
            Option(&AUTO_COMPACT_WINDOW),
        ],
        HarnessId::Cursor | HarnessId::Antigravity => &[Env],
        HarnessId::Registry(agent)
            if agent
                .registry_id()
                .starts_with(crate::acp_registry::OWN_PREFIX) =>
        {
            &[Binary, Args, Env, Option(&SIGN_IN_METHOD)]
        }
        HarnessId::Registry(_) => &[Binary, Env, Option(&SIGN_IN_METHOD)],
        _ => match cli_env(id) {
            Some((_, Some(_))) => &[Binary, Args, Env, Option(&CONFIG_DIR)],
            Some((_, None)) => &[Binary, Args, Env],
            None => &[],
        },
    }
}

pub fn supports(id: HarnessId) -> bool {
    !fields(id).is_empty()
}

pub fn has_custom_binary(id: HarnessId) -> bool {
    supports(id) && get(id).binary.is_some()
}

pub fn option_field(id: HarnessId, key: &str) -> Option<&'static AgentOption> {
    fields(id).iter().find_map(|field| match field {
        Field::Option(option) if option.key == key => Some(*option),
        _ => None,
    })
}

pub fn config_dir_variable(id: HarnessId) -> Option<&'static str> {
    cli_env(id)?.1
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

pub fn executable_override(id: HarnessId) -> Option<PathBuf> {
    env_path(cli_env(id)?.0)
}

pub fn config_dir(id: HarnessId) -> Option<PathBuf> {
    let name = config_dir_variable(id)?;
    get(id).config_dir().or_else(|| env_path(name))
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
    let agent = if cli_env(id).is_some() {
        zeron_proto::providers::provider_name(id)
    } else {
        id.as_str()
    };
    Err(crate::HarnessError::NotInstalled(format!(
        "{} can't be run. Change it in Settings › Harnesses › {agent}.",
        path.display()
    )))
}

#[derive(Default)]
struct Table {
    launches: HashMap<HarnessId, Arc<AgentLaunch>>,
    /// Secrets no longer configured: a running turn may still hold and print them.
    replaced: VecDeque<String>,
}

fn table() -> &'static RwLock<Table> {
    static TABLE: OnceLock<RwLock<Table>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

const MIN_REDACTED_BYTES: usize = 8;
const REPLACED_SECRETS_KEPT: usize = 64;

fn secret_values(launch: &AgentLaunch) -> impl Iterator<Item = &str> {
    launch
        .secrets
        .iter()
        .filter_map(|name| launch.env.get(name))
        .map(String::as_str)
        .filter(|value| !value.trim().is_empty())
}

impl Table {
    fn replace(&mut self, id: HarnessId, launch: AgentLaunch) {
        let old = if launch.is_empty() {
            self.launches.remove(&id)
        } else {
            self.launches.insert(id, Arc::new(launch))
        };
        let Some(old) = old else { return };
        let kept: BTreeSet<_> = self
            .launches
            .get(&id)
            .into_iter()
            .flat_map(|launch| secret_values(launch))
            .collect();
        for value in secret_values(&old).filter(|value| !kept.contains(value)) {
            self.replaced.retain(|seen| seen != value);
            self.replaced.push_back(value.to_owned());
            if self.replaced.len() > REPLACED_SECRETS_KEPT {
                self.replaced.pop_front();
            }
        }
    }
}

pub fn set(id: HarnessId, launch: AgentLaunch) {
    table()
        .write()
        .unwrap_or_else(PoisonError::into_inner)
        .replace(id, launch);
}

/// Hides the secret values, current and recently replaced. For text that leaves the
/// process: chat errors, stderr tails, sign-in output and RPC errors.
pub fn redact(text: &str) -> Cow<'_, str> {
    redact_values(text, false)
}

/// Short configured values are meaningful only in sign-in failure text.
/// Strip terminal escapes before checking their word boundaries.
pub fn redact_sign_in(text: &str) -> String {
    let plain = crate::redact::strip_ansi(text);
    redact_values(&plain, true).into_owned()
}

fn redact_values(text: &str, short_values: bool) -> Cow<'_, str> {
    let table = table().read().unwrap_or_else(PoisonError::into_inner);
    let mut secrets: Vec<&str> = table
        .launches
        .values()
        .flat_map(|launch| secret_values(launch))
        .chain(table.replaced.iter().map(String::as_str))
        .flat_map(|value| {
            // Output read line by line never holds a multi-line value whole.
            let lines = value
                .lines()
                .filter(|line| line.len() >= MIN_REDACTED_BYTES && !line.trim().is_empty());
            std::iter::once(value).filter(move |value| short_values || value.len() >= MIN_REDACTED_BYTES).chain(lines)
        })
        .collect();
    // Longest first, so a value holding another one goes whole.
    secrets.sort_by_key(|value| std::cmp::Reverse(value.len()));
    let mut redacted = Cow::Borrowed(text);
    for secret in secrets {
        let word = |c: char| c.is_alphanumeric() || c == '_';
        let mut next = String::new();
        let mut copied = 0;
        for (start, _) in redacted.match_indices(secret) {
            let end = start + secret.len();
            if secret.len() < MIN_REDACTED_BYTES
                && (redacted[..start].chars().next_back().is_some_and(word)
                    || redacted[end..].chars().next().is_some_and(word))
            {
                continue;
            }
            next.push_str(&redacted[copied..start]);
            next.push_str("[redacted]");
            copied = end;
        }
        if copied != 0 {
            next.push_str(&redacted[copied..]);
            redacted = Cow::Owned(next);
        }
    }
    redacted
}

pub fn get(id: HarnessId) -> Arc<AgentLaunch> {
    table()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .launches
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
    fn redact_hides_long_secret_values_and_nothing_else() {
        let id = HarnessId::Grok;
        let mut launch = env_only(&[
            ("LONG", "outer-secret-value-123"),
            ("PART", "secret-value"),
            ("SHORT", "1234567"),
            ("PLAIN", "production"),
        ]);
        launch.secrets.remove("PLAIN");
        set(id, launch);
        assert_eq!(
            redact("a outer-secret-value-123 b secret-value 1234567 production"),
            "a [redacted] b [redacted] 1234567 production"
        );
        assert_eq!(redact("error: '1234567'; x1234567 1234567x"),
            "error: '1234567'; x1234567 1234567x");
        assert_eq!(redact_sign_in("error: '\x1b[31m1234567\x1b[0m'; x1234567 1234567x"),
            "error: '[redacted]'; x1234567 1234567x");
        set(id, AgentLaunch::default());
    }

    #[test]
    fn redact_still_hides_replaced_secrets_and_lines_of_long_ones() {
        let id = HarnessId::Devin;
        set(id, env_only(&[("KEY", "sk-old-0f3b9a27")]));
        set(id, env_only(&[("KEY", "sk-new-51c8d2e4")]));
        assert_eq!(
            redact("invalid sk-old-0f3b9a27, sk-new-51c8d2e4"),
            "invalid [redacted], [redacted]"
        );
        set(id, AgentLaunch::default());
        assert_eq!(redact("sk-new-51c8d2e4"), "[redacted]");

        set(
            id,
            env_only(&[("PEM", "first-line-77aa\nshort\nsecond-line-88bb\n")]),
        );
        assert_eq!(
            redact("got second-line-88bb, short"),
            "got [redacted], short"
        );
        assert_eq!(redact_sign_in("got short, second-line-88bb"), "got short, [redacted]");
        set(id, env_only(&[("JSON", "{\n  \"token\": \"long-value-123\"\n}")]));
        assert_eq!(redact("401 {\"error\": {\"code\": 5}}"), "401 {\"error\": {\"code\": 5}}");
        set(id, AgentLaunch::default());
    }

    #[test]
    fn only_the_last_64_distinct_replaced_secrets_are_kept() {
        let mut table = Table::default();
        for i in (0..=64).chain([1, 65]) {
            table.replace(
                HarnessId::Pi,
                env_only(&[
                    ("ROTATING", &format!("rotating-{i}")),
                    ("FIXED", "still-active"),
                ]),
            );
        }
        let expected: VecDeque<_> = (2..=64)
            .chain([1])
            .map(|i| format!("rotating-{i}"))
            .collect();
        assert_eq!(table.replaced, expected);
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
        assert_eq!(config_dir_variable(HarnessId::Fx), None);
        assert_eq!(config_dir(HarnessId::Fx), None);

        let mut cmd = crate::process::Command::new("codex");
        configured.apply_config_dir(id, &mut cmd).unwrap();
        configured
            .apply_config_dir(HarnessId::Fx, &mut cmd)
            .unwrap();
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
            (
                temp.path().join("missing").to_string_lossy().into_owned(),
                None,
            ),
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
        assert_eq!(option_field(HarnessId::Fx, "config_dir"), None);
        for id in [
            HarnessId::Pi,
            HarnessId::Opencode,
            HarnessId::Fx,
            HarnessId::Hermes,
            HarnessId::Devin,
            HarnessId::Grok,
            HarnessId::Muse,
        ] {
            let home = config_dir_variable(id).map(|_| Field::Option(&CONFIG_DIR));
            let expected: Vec<Field> = [Field::Binary, Field::Args, Field::Env]
                .into_iter()
                .chain(home)
                .collect();
            assert_eq!(fields(id), expected, "{id:?}");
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
                    "{} can't be run. Change it in Settings › Harnesses › {name}.",
                    missing.display()
                ))
                .to_string()
            );
        }
    }

    #[test]
    fn debug_names_variables_without_their_values() {
        let launch = AgentLaunch {
            args: vec!["--key=sk-hidden".into()],
            env: BTreeMap::from([("TOKEN".into(), "sk-hidden".into())]),
            ..Default::default()
        };
        let text = format!("{launch:?}");
        assert!(
            text.contains("TOKEN") && !text.contains("sk-hidden"),
            "{text}"
        );
    }
}
