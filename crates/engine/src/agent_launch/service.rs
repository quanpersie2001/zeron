use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use zeron_harness::agent_launch::{self, AgentLaunch, Field, LaunchError, OptionKind, TextRule};
use zeron_proto::HarnessId;

use super::{
    Kept, LaunchFileState, LaunchPatch, LaunchStore, PatchError, SecretStore, StoredLaunch,
    StoredVar, UpdateError, lock,
};

const LEGACY_ENV_IMPORTED: &str = "legacyEnvImported";

pub struct AgentLaunches {
    store: LaunchStore,
    updates: Mutex<()>,
}

impl AgentLaunches {
    pub fn open(device_root: &Path) -> Self {
        let launches = Self {
            store: LaunchStore::open(device_root),
            updates: Mutex::new(()),
        };
        launches.publish_all();
        launches
    }

    pub fn open_in_background(device_root: &Path, device_id: &str) -> Arc<Self> {
        Self::read_in_background(LaunchStore::open_with(
            device_root,
            super::default_secrets(device_root, Some(device_id)),
        ))
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn open_with(device_root: &Path, secrets: Arc<dyn SecretStore>) -> Arc<Self> {
        Self::read_in_background(LaunchStore::open_with(device_root, secrets))
    }

    fn read_in_background(store: LaunchStore) -> Arc<Self> {
        for (key, stored) in store.unread() {
            if let Some(id) = HarnessId::from_slug(&key)
                && agent_launch::supports(id)
                && stored != StoredLaunch::default()
            {
                let launch = table_launch(id, &stored, false);
                if launch.unreadable.is_empty() {
                    agent_launch::set(id, launch);
                } else {
                    agent_launch::set_pending(id, launch);
                }
            }
        }
        let launches = Arc::new(Self {
            store,
            updates: Mutex::new(()),
        });
        let reading = launches.clone();
        let spawned = std::thread::Builder::new()
            .name("agent-launch-secrets".into())
            .spawn(move || reading.publish_all());
        if let Err(error) = spawned {
            tracing::warn!(%error, "agent launch secrets are read before starting");
            launches.publish_all();
        }
        launches
    }

    fn publish_all(&self) {
        let _update = lock(&self.updates);
        for id in self.store.ids() {
            let stored = self.store.get(id);
            if agent_launch::supports(id) && stored != StoredLaunch::default() {
                agent_launch::set(id, table_launch(id, &stored, true));
            }
        }
    }

    pub fn view(&self, id: HarnessId, found: Option<PathBuf>) -> LaunchView {
        let stored = self.store.get(id);
        let found = found.filter(|_| agent_launch::fields(id).contains(&Field::Binary));
        let mut resolved = resolve(id, &agent_launch::get(id), found);
        let problem = custom_problem(&stored, resolved.as_ref());
        let args_problem = stored_args_problem(id, &stored);
        let env = view_env(id, stored.env);
        let options = view_options(id, &stored.options);
        if problem.is_none()
            && let Some(resolved) = &mut resolved
        {
            resolved.version = zeron_harness::binary_version_for(id, &resolved.path);
        }
        LaunchView {
            supported: agent_launch::supports(id),
            fields: agent_launch::fields(id)
                .iter()
                .map(|field| field.as_str())
                .collect(),
            binary: stored.binary,
            args: stored.args.unwrap_or_default(),
            args_problem,
            env,
            options,
            resolved,
            problem,
            file: self.store.file(id),
        }
    }

    pub fn stored(&self, id: HarnessId) -> StoredLaunch {
        self.store.get(id)
    }

    pub fn forget(&self, id: HarnessId) -> std::io::Result<()> {
        self.forget_then(id, || Ok(()))
    }

    pub fn forget_then(
        &self,
        id: HarnessId,
        then: impl FnOnce() -> std::io::Result<()>,
    ) -> std::io::Result<()> {
        let _update = lock(&self.updates);
        let outcome = self.store.remove(id);
        if let Some(recovered) = &outcome.recovered {
            publish_recovered(recovered);
        }
        match outcome.result {
            Ok(()) => {
                agent_launch::set(id, AgentLaunch::default());
                then()
            }
            Err(UpdateError::Io(error)) => Err(error),
            Err(error) => Err(std::io::Error::other(error.to_string())),
        }
    }

    pub fn set(&self, id: HarnessId, patch: &LaunchPatch) -> Result<Vec<Warning>, Vec<FieldError>> {
        self.set_checked(id, patch, None, None)
    }

    pub(crate) fn set_if_same_agent(
        &self,
        id: HarnessId,
        patch: &LaunchPatch,
        generation: u64,
    ) -> Result<Vec<Warning>, Vec<FieldError>> {
        self.set_checked(id, patch, Some(generation), None)
    }

    pub(crate) fn import_legacy_env(&self, id: HarnessId, patch: &LaunchPatch) -> Result<Vec<Warning>, Vec<FieldError>> {
        self.set_checked(id, patch, None, Some(LEGACY_ENV_IMPORTED))
    }

    pub(crate) fn legacy_env_imported(&self, id: HarnessId) -> bool {
        self.store.get(id).extra.get(LEGACY_ENV_IMPORTED) == Some(&serde_json::Value::Bool(true))
    }

    fn set_checked(
        &self,
        id: HarnessId,
        patch: &LaunchPatch,
        generation: Option<u64>,
        mark: Option<&str>,
    ) -> Result<Vec<Warning>, Vec<FieldError>> {
        let fields = agent_launch::fields(id);
        if fields.is_empty() {
            return Err(vec![FieldError::new("agent", "unsupported")]);
        }
        let errors = unsupported_fields(fields, patch);
        if !errors.is_empty() {
            return Err(errors);
        }
        let checked;
        let patch = match &patch.options {
            Some(options) => {
                checked = LaunchPatch {
                    options: Some(check_options(id, options)?),
                    ..patch.clone()
                };
                &checked
            }
            None => patch,
        };
        let _update = lock(&self.updates);
        if let Some(agent) = id.registry()
            && zeron_harness::acp_registry::record(agent).is_none()
        {
            return Err(vec![FieldError::new("agent", "not_added")]);
        }
        if let (Some(agent), Some(generation)) = (id.registry(), generation)
            && zeron_harness::acp_registry::generation(agent) != generation
        {
            return Err(vec![FieldError::new("agent", "changed")]);
        }
        let mut publish = None;
        let outcome = self.store.update(id, patch, |next| {
            if let Some(mark) = mark {
                next.extra.insert(mark.to_owned(), true.into());
            }
            let errors = check_launch(id, next, patch);
            if errors.is_empty() {
                publish = Some(table_launch(id, next, false));
                Ok(())
            } else {
                Err(errors)
            }
        });
        if let Some(recovered) = &outcome.recovered {
            publish_recovered(recovered);
        }
        match outcome.result {
            Ok(()) => {
                let launch = publish.unwrap_or_default();
                agent_launch::set(id, launch.clone());
                drop(_update);
                let mut warnings = Vec::new();
                if patch.binary.is_some()
                    && let Some(binary) = &launch.binary
                    && zeron_harness::binary_version_for(id, binary).is_none()
                {
                    warnings.push(Warning::new("binary", "version_unknown"));
                }
                Ok(warnings)
            }
            Err(UpdateError::Patch(error)) => Err(vec![patch_error(error)]),
            Err(UpdateError::Check(errors)) => Err(errors),
            Err(UpdateError::Store(name, error)) => Err(vec![FieldError {
                field: "env".into(),
                name: Some(agent_launch::name_for_error(&name)),
                code: if super::secrets::locked(&error) {
                    "secret_store_locked".into()
                } else {
                    "secret_not_stored".into()
                },
                detail: Some(error.to_string()),
            }]),
            Err(UpdateError::StoredNotSaved(name, error)) => Err(vec![FieldError {
                field: "env".into(),
                name: Some(agent_launch::name_for_error(&name)),
                code: "stored_not_saved".into(),
                detail: Some(error.to_string()),
            }]),
            Err(UpdateError::Io(error)) => Err(vec![FieldError {
                field: "file".into(),
                name: None,
                code: if error.kind() == std::io::ErrorKind::Unsupported {
                    "newer_file".into()
                } else {
                    "couldnt_save".into()
                },
                detail: Some(error.to_string()),
            }]),
        }
    }
}

fn resolve(id: HarnessId, launch: &AgentLaunch, found: Option<PathBuf>) -> Option<ResolvedLaunch> {
    let (path, source) = if let Some(path) = launch.binary.clone() {
        (path, LaunchSource::Custom)
    } else if let Some(path) = executable_override(id) {
        (path, LaunchSource::Environment)
    } else {
        (found?, LaunchSource::Found)
    };
    Some(ResolvedLaunch {
        path,
        version: None,
        source,
    })
}

fn custom_problem(stored: &StoredLaunch, resolved: Option<&ResolvedLaunch>) -> Option<String> {
    if resolved?.source != LaunchSource::Custom {
        return None;
    }
    agent_launch::check_binary(stored.binary.as_deref()?)
        .err()
        .map(|error| error.code.to_string())
}

fn stored_args_problem(id: HarnessId, stored: &StoredLaunch) -> Option<ArgsProblem> {
    agent_launch::check_args(id, stored.args.as_deref()?)
        .err()
        .map(|error| ArgsProblem {
            code: error.code.into(),
            detail: error.detail,
        })
}

fn executable_override(id: HarnessId) -> Option<PathBuf> {
    std::env::var_os(executable_override_name(id)?)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn executable_override_name(id: HarnessId) -> Option<&'static str> {
    Some(match id {
        HarnessId::ClaudeCode => "CLAUDE_CODE_EXECUTABLE",
        HarnessId::Codex => "CODEX_EXECUTABLE",
        HarnessId::Pi => "PI_EXECUTABLE",
        HarnessId::Fx => "FX_EXECUTABLE",
        HarnessId::Hermes => "HERMES_EXECUTABLE",
        HarnessId::Devin => "DEVIN_EXECUTABLE",
        HarnessId::Grok => "GROK_EXECUTABLE",
        HarnessId::Muse => "MUSE_EXECUTABLE",
        HarnessId::Opencode => "OPENCODE_EXECUTABLE",
        _ => return None,
    })
}

fn unsupported_fields(fields: &[Field], patch: &LaunchPatch) -> Vec<FieldError> {
    [
        (Field::Binary, patch.binary.is_some()),
        (Field::Args, patch.args.is_some()),
        (Field::Env, patch.env.is_some()),
    ]
    .into_iter()
    .filter(|(field, touched)| *touched && !fields.contains(field))
    .map(|(field, _)| FieldError::new(field.as_str(), "unsupported"))
    .collect()
}

fn check_options(
    id: HarnessId,
    options: &BTreeMap<String, serde_json::Value>,
) -> Result<BTreeMap<String, serde_json::Value>, Vec<FieldError>> {
    let mut checked = BTreeMap::new();
    let mut errors = Vec::new();
    for (key, value) in options {
        let Some(option) = agent_launch::option_field(id, key) else {
            errors.push(FieldError {
                field: key.chars().take(64).collect(),
                name: None,
                code: "unsupported".into(),
                detail: None,
            });
            continue;
        };
        if value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty()) {
            checked.insert(key.clone(), serde_json::Value::Null);
            continue;
        }
        match option.check(value) {
            Ok(value) => {
                checked.insert(key.clone(), value);
            }
            Err(error) => errors.push(launch_error(option.key, None, error)),
        }
    }
    if errors.is_empty() {
        Ok(checked)
    } else {
        Err(errors)
    }
}

fn check_launch(id: HarnessId, next: &StoredLaunch, patch: &LaunchPatch) -> Vec<FieldError> {
    let mut errors = Vec::new();
    if patch.binary.is_some()
        && let Some(binary) = &next.binary
        && let Err(error) = agent_launch::check_binary(binary)
    {
        errors.push(launch_error("binary", None, error));
    }
    if patch.args.is_some()
        && let Some(args) = &next.args
        && let Err(error) = agent_launch::check_args(id, args)
    {
        errors.push(launch_error("args", None, error));
    }
    if let Some(env_patch) = &patch.env
        && !patch.only_removes_env()
    {
        let put: HashSet<&str> = env_patch.put.iter().map(|var| var.name.as_str()).collect();
        for var in &next.env {
            if !put.contains(var.name.as_str()) {
                continue;
            }
            let name = Some(agent_launch::name_for_error(&var.name));
            if let Err(error) = agent_launch::check_env_name(id, &var.name) {
                errors.push(launch_error("env", name.clone(), error));
            }
            if let Err(error) = agent_launch::check_env_value(&var.value) {
                errors.push(launch_error("env", name, error));
            }
        }
        if next.env.len() > 64 {
            errors.push(FieldError::new("env", "too_many"));
        }
        errors.extend(duplicate_errors(&next.env));
    }
    errors
}

fn duplicate_errors(env: &[StoredVar]) -> Vec<FieldError> {
    let mut seen = HashSet::new();
    let mut errors = Vec::new();
    for var in env {
        if !seen.insert(duplicate_key(&var.name)) {
            errors.push(FieldError {
                field: "env".into(),
                name: Some(agent_launch::name_for_error(&var.name)),
                code: "duplicate".into(),
                detail: None,
            });
        }
    }
    errors
}

#[cfg(windows)]
fn duplicate_key(name: &str) -> String {
    name.to_lowercase()
}

#[cfg(not(windows))]
fn duplicate_key(name: &str) -> String {
    name.to_string()
}

fn publish_recovered(recovered: &BTreeMap<String, StoredLaunch>) {
    for (key, stored) in recovered {
        if let Some(id) = HarnessId::from_slug(key)
            && agent_launch::supports(id)
        {
            agent_launch::set(id, table_launch(id, stored, true));
        }
    }
}

fn stored_env_problem(
    id: HarnessId,
    var: &StoredVar,
    accepted: usize,
    seen: &mut HashSet<String>,
) -> Option<&'static str> {
    if let Err(error) = agent_launch::check_env_name(id, &var.name) {
        return Some(error.code);
    }
    if let Err(error) = agent_launch::check_env_value(&var.value) {
        return Some(error.code);
    }
    if accepted >= 64 {
        return Some("too_many");
    }
    if !seen.insert(duplicate_key(&var.name)) {
        return Some("duplicate");
    }
    None
}

fn view_env(id: HarnessId, env: Vec<StoredVar>) -> Vec<LaunchEnvVar> {
    let mut seen = HashSet::new();
    let mut accepted = 0;
    env.into_iter()
        .map(|var| {
            let problem = stored_env_problem(id, &var, accepted, &mut seen).map(str::to_string);
            if problem.is_none() {
                accepted += 1;
            }
            if var.secret {
                let problem = problem.or_else(|| {
                    matches!(var.kept, Kept::NotRead | Kept::Unreadable)
                        .then(|| "secret_unreadable".to_string())
                });
                LaunchEnvVar::secret(var.name, problem)
            } else {
                LaunchEnvVar::plain(var.name, var.value, problem)
            }
        })
        .collect()
}

fn view_options(id: HarnessId, stored: &BTreeMap<String, serde_json::Value>) -> Vec<LaunchOption> {
    agent_launch::fields(id)
        .iter()
        .filter_map(|field| match field {
            Field::Option(option) => Some(*option),
            _ => None,
        })
        .map(|option| {
            let value = stored.get(option.key).cloned();
            let problem = value
                .as_ref()
                .and_then(|value| option.check(value).err())
                .map(|error| error.code.to_string());
            let (choices, min, max) = match option.kind {
                OptionKind::Text(TextRule::WholeNumber { min, max }) => (None, Some(min), Some(max)),
                OptionKind::Text(TextRule::Directory) => (None, None, None),
                OptionKind::Select(choices) => (
                    Some(choices.iter().copied().map(Choice::Fixed).collect()),
                    None,
                    None,
                ),
                OptionKind::Offered => (
                    Some(
                        value
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(|value| Choice::offered(value, value))
                            .collect(),
                    ),
                    None,
                    None,
                ),
                OptionKind::Switch => (None, None, None),
            };
            LaunchOption {
                key: option.key,
                kind: option.kind.as_str(),
                choices,
                min,
                max,
                value,
                problem,
            }
        })
        .collect()
}

fn table_launch(id: HarnessId, stored: &StoredLaunch, log: bool) -> AgentLaunch {
    table_launch_with(id, agent_launch::fields(id), stored, log)
}

fn table_launch_with(
    id: HarnessId,
    fields: &[Field],
    stored: &StoredLaunch,
    log: bool,
) -> AgentLaunch {
    let mut launch = AgentLaunch::default();
    if stored.binary.is_some() && !fields.contains(&Field::Binary) {
        log_left_out(log, id, "binary", "unsupported");
    } else if let Some(binary) = &stored.binary {
        match agent_launch::check_binary(binary) {
            Ok(binary) => launch.binary = binary,
            Err(error) => {
                log_left_out(log, id, "binary", error.code);
                if matches!(error.code, "not_found" | "not_executable") {
                    launch.binary = agent_launch::binary_path(binary);
                }
            }
        }
    }
    if stored.args.is_some() && !fields.contains(&Field::Args) {
        log_left_out(log, id, "args", "unsupported");
    } else if let Some(args) = &stored.args {
        match agent_launch::check_args(id, args) {
            Ok(args) => launch.args = args,
            Err(error) => log_left_out(log, id, "args", error.code),
        }
    }
    for (key, value) in &stored.options {
        let Some(option) = fields.iter().find_map(|field| match field {
            Field::Option(option) if option.key == key => Some(*option),
            _ => None,
        }) else {
            log_left_out(log, id, "options", "unsupported");
            continue;
        };
        match option.check(value) {
            Ok(value) => {
                launch.options.insert(option.key, value);
            }
            Err(error) => {
                log_left_out(log, id, option.key, error.code);
                if option.kind == OptionKind::Text(TextRule::Directory) {
                    let dir = match value.as_str() {
                        Some(text) => agent_launch::binary_path(text)
                            .map(|dir| dir.to_string_lossy().into_owned())
                            .unwrap_or_else(|| text.trim().to_owned()),
                        None => value.to_string(),
                    };
                    launch.options.insert(option.key, dir.into());
                }
            }
        }
    }
    if !stored.env.is_empty() && !fields.contains(&Field::Env) {
        log_left_out(log, id, "env", "unsupported");
        return launch;
    }
    let mut seen = HashSet::new();
    for var in &stored.env {
        if let Some(code) = stored_env_problem(id, var, launch.env.len(), &mut seen) {
            log_left_out(log, id, "env", code);
            continue;
        }
        if var.secret && matches!(var.kept, Kept::NotRead | Kept::Unreadable) {
            launch.unreadable.insert(var.name.clone());
            continue;
        }
        launch.env.insert(var.name.clone(), var.value.clone());
        if var.secret {
            launch.secrets.insert(var.name.clone());
        }
    }
    launch
}

fn log_left_out(log: bool, id: HarnessId, part: &'static str, code: &'static str) {
    if log {
        tracing::warn!(
            agent = id.as_str(),
            part,
            code,
            "a stored agent launch setting was left out"
        );
    }
}

fn launch_error(field: &'static str, name: Option<String>, error: LaunchError) -> FieldError {
    FieldError {
        field: field.into(),
        name: if field == "env" {
            name.map(|name| agent_launch::name_for_error(&name))
        } else {
            name
        },
        code: error.code.into(),
        detail: if field == "env" {
            error.detail.map(|detail| agent_launch::name_for_error(&detail))
        } else {
            error.detail
        },
    }
}

fn patch_error(error: PatchError) -> FieldError {
    let (name, code) = match error {
        PatchError::ValueNeeded(name) => (name, "value_needed"),
        PatchError::Duplicate(name) => (name, "duplicate"),
        PatchError::Changed(name) => (name, "changed"),
    };
    FieldError {
        field: "env".into(),
        name: Some(agent_launch::name_for_error(&name)),
        code: code.into(),
        detail: None,
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
struct ArgsProblem {
    code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

#[derive(Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LaunchView {
    supported: bool,
    fields: Vec<&'static str>,
    binary: Option<String>,
    args: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    args_problem: Option<ArgsProblem>,
    env: Vec<LaunchEnvVar>,
    options: Vec<LaunchOption>,
    resolved: Option<ResolvedLaunch>,
    problem: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<LaunchFileState>,
}

impl std::fmt::Debug for LaunchView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchView")
            .field("supported", &self.supported)
            .field("fields", &self.fields)
            .field("binary", &self.binary)
            .field("args", &self.args)
            .field("args_problem", &self.args_problem)
            .field("env", &self.env)
            .field("options", &self.options)
            .field("resolved", &self.resolved)
            .field("problem", &self.problem)
            .field("file", &self.file)
            .finish()
    }
}

#[derive(Clone, PartialEq)]
struct LaunchEnvVar {
    name: String,
    secret: bool,
    value: Option<String>,
    problem: Option<String>,
}

impl LaunchEnvVar {
    fn plain(name: String, value: String, problem: Option<String>) -> Self {
        Self {
            name,
            secret: false,
            value: Some(value),
            problem,
        }
    }

    fn secret(name: String, problem: Option<String>) -> Self {
        Self {
            name,
            secret: true,
            value: None,
            problem,
        }
    }
}

impl Serialize for LaunchEnvVar {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut fields = if self.secret { 2 } else { 3 };
        if self.problem.is_some() {
            fields += 1;
        }
        let mut state = serializer.serialize_struct("LaunchEnvVar", fields)?;
        state.serialize_field("name", &self.name)?;
        state.serialize_field("secret", &self.secret)?;
        if !self.secret {
            state.serialize_field("value", self.value.as_deref().unwrap_or(""))?;
        }
        if let Some(problem) = &self.problem {
            state.serialize_field("problem", problem)?;
        }
        state.end()
    }
}

impl std::fmt::Debug for LaunchEnvVar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchEnvVar")
            .field("name", &self.name)
            .field("secret", &self.secret)
            .field("problem", &self.problem)
            .finish()
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
struct LaunchOption {
    key: &'static str,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    choices: Option<Vec<Choice>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<u64>,
    value: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(untagged)]
enum Choice {
    Fixed(&'static str),
    Offered { value: String, label: String },
}

impl Choice {
    fn offered(value: &str, label: &str) -> Self {
        Choice::Offered {
            value: value.to_owned(),
            label: label.to_owned(),
        }
    }
}

impl LaunchView {
    pub fn offer(&mut self, key: &str, offered: &[(String, String)]) {
        let Some(option) = self.options.iter_mut().find(|option| option.key == key) else {
            return;
        };
        let mut choices: Vec<Choice> = offered
            .iter()
            .map(|(value, label)| Choice::offered(value, label))
            .collect();
        if let Some(value) = option.value.as_ref().and_then(serde_json::Value::as_str)
            && !offered.iter().any(|(id, _)| id == value)
        {
            choices.push(Choice::offered(value, value));
            option.problem.get_or_insert_with(|| "not_offered".to_string());
        }
        option.choices = Some(choices);
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ResolvedLaunch {
    path: PathBuf,
    version: Option<String>,
    source: LaunchSource,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum LaunchSource {
    Custom,
    Environment,
    Found,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FieldError {
    field: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

impl FieldError {
    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub(crate) fn new(field: &'static str, code: &'static str) -> Self {
        Self {
            field: field.into(),
            name: None,
            code: code.into(),
            detail: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    field: String,
    code: String,
}

impl Warning {
    fn new(field: &'static str, code: &'static str) -> Self {
        Self {
            field: field.into(),
            code: code.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_launch::FILE_NAME;
    use serde_json::json;
    use std::ffi::OsString;

    struct TableGuard {
        _table: super::super::TestTable,
        pi_executable: Option<OsString>,
    }

    impl Drop for TableGuard {
        fn drop(&mut self) {
            unsafe {
                match &self.pi_executable {
                    Some(value) => std::env::set_var("PI_EXECUTABLE", value),
                    None => std::env::remove_var("PI_EXECUTABLE"),
                }
            }
        }
    }

    fn table_guard() -> TableGuard {
        let table = super::super::test_table();
        let pi_executable = std::env::var_os("PI_EXECUTABLE");
        unsafe { std::env::remove_var("PI_EXECUTABLE") };
        TableGuard {
            _table: table,
            pi_executable,
        }
    }

    fn patch(value: serde_json::Value) -> LaunchPatch {
        serde_json::from_value(value).unwrap()
    }

    fn file_json(root: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(root.join(FILE_NAME)).unwrap()).unwrap()
    }

    fn write_launch_file(root: &Path, value: serde_json::Value) {
        let mut bytes = serde_json::to_vec_pretty(&value).unwrap();
        bytes.push(b'\n');
        std::fs::write(root.join(FILE_NAME), bytes).unwrap();
    }

    fn executable(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("agent.exe");
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }

    fn codes(errors: &[FieldError]) -> Vec<(String, Option<String>, String)> {
        errors
            .iter()
            .map(|error| (error.field.clone(), error.name.clone(), error.code.clone()))
            .collect()
    }

    #[test]
    fn a_good_set_is_on_disk_and_in_the_table_and_the_view_hides_secrets() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let binary = executable(tmp.path(), "#!/bin/sh\necho 1.2.3\n");
        let binary_text = binary.to_string_lossy().into_owned();
        let plain = "plain-value-for-tests";
        let secret = "secret-value-for-tests";
        let change = patch(json!({
            "binary": binary_text,
            "args": "--append-system-prompt \"be brief\"",
            "env": {"put": [
                {"name": "PLAIN", "value": plain, "secret": false},
                {"name": "TOKEN", "value": secret, "secret": true}
            ]}
        }));
        let warnings = service.set(HarnessId::Pi, &change).unwrap();
        #[cfg(unix)]
        assert!(warnings.is_empty(), "{warnings:?}");

        let table = agent_launch::get(HarnessId::Pi);
        assert_eq!(table.binary.as_deref(), Some(binary.as_path()));
        assert_eq!(table.args, ["--append-system-prompt", "be brief"]);
        assert_eq!(table.env.get("PLAIN").map(String::as_str), Some(plain));
        assert_eq!(table.env.get("TOKEN").map(String::as_str), Some(secret));
        assert!(!table.secrets.contains("PLAIN"));
        assert!(table.secrets.contains("TOKEN"));

        let disk = file_json(tmp.path());
        let stored = &disk["agents"]["pi"];
        assert_eq!(stored["binary"], json!(binary_text));
        assert_eq!(stored["args"], json!("--append-system-prompt \"be brief\""));
        assert_eq!(stored["env"][0]["value"], json!(plain));
        assert_eq!(stored["env"][1], json!({"name": "TOKEN", "secret": true}));
        assert_eq!(
            super::super::secrets::memory_for(tmp.path())
                .value("pi", "TOKEN")
                .as_deref(),
            Some(secret)
        );

        let view = service.view(HarnessId::Pi, None);
        let view_json = serde_json::to_value(&view).unwrap();
        assert_eq!(view_json["supported"], json!(true));
        assert_eq!(view_json["fields"], json!(["binary", "args", "env"]));
        assert_eq!(view_json["binary"], json!(binary_text));
        assert_eq!(
            view_json["args"],
            json!("--append-system-prompt \"be brief\"")
        );
        assert_eq!(
            view_json["env"],
            json!([
                {"name": "PLAIN", "secret": false, "value": plain},
                {"name": "TOKEN", "secret": true}
            ])
        );
        assert_eq!(view_json["resolved"]["source"], json!("custom"));
        assert_eq!(view_json["resolved"]["path"], json!(binary_text));
        assert_eq!(view_json["problem"], serde_json::Value::Null);
        #[cfg(unix)]
        assert_eq!(view_json["resolved"]["version"], json!("1.2.3"));
        let serialized = view_json.to_string();
        assert!(serialized.contains(plain));
        assert!(!serialized.contains(secret), "{serialized}");
        let debug = format!("{view:?}");
        assert!(!debug.contains(plain), "{debug}");
        assert!(!debug.contains(secret), "{debug}");
    }

    #[test]
    fn a_secret_that_cant_be_read_is_a_row_problem_and_refuses_the_spawn() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"env": [
                    {"name": "PLAIN", "value": "plain-value-for-tests", "secret": false},
                    {"name": "TOKEN", "secret": true}
                ]}}
            }),
        );
        let service = AgentLaunches::open(tmp.path());
        let view_json = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(
            view_json["env"],
            json!([
                {"name": "PLAIN", "secret": false, "value": "plain-value-for-tests"},
                {"name": "TOKEN", "secret": true, "problem": "secret_unreadable"}
            ])
        );
        let table = agent_launch::get(HarnessId::Pi);
        assert!(table.unreadable.contains("TOKEN"));
        assert!(!table.env.contains_key("TOKEN"));
        let mut cmd = zeron_harness::process::Command::new("pi");
        let error = table.apply_env(&mut cmd).unwrap_err().to_string();
        assert!(error.contains("TOKEN"), "{error}");

        service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "TOKEN", "value": "entered-again-for-tests", "secret": true}
                ]}})),
            )
            .unwrap();
        let table = agent_launch::get(HarnessId::Pi);
        assert!(table.unreadable.is_empty());
        assert!(table.apply_env(&mut cmd).is_ok());
        let view_json = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view_json["env"][1], json!({"name": "TOKEN", "secret": true}));
    }

    #[test]
    fn secrets_read_in_the_background_reach_the_table_before_a_spawn_reads_it() {
        struct SlowStore(super::super::secrets::MemoryStore);

        impl SecretStore for SlowStore {
            fn get(&self, agent: &str, name: &str) -> std::io::Result<Option<String>> {
                std::thread::sleep(std::time::Duration::from_millis(200));
                self.0.get(agent, name)
            }

            fn set(&self, agent: &str, name: &str, value: &str) -> std::io::Result<()> {
                self.0.set(agent, name, value)
            }

            fn delete(&self, agent: &str, name: &str) -> std::io::Result<()> {
                self.0.delete(agent, name)
            }
        }

        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let secret = "background-secret-for-tests";
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"args": "--from-settings", "env": [{"name": "TOKEN", "secret": true}]}}
            }),
        );
        let store = SlowStore(Default::default());
        store.0.set("pi", "TOKEN", secret).unwrap();
        let _service = AgentLaunches::open_with(tmp.path(), Arc::new(store));
        let table = agent_launch::get(HarnessId::Pi);
        assert_eq!(table.args, ["--from-settings"]);
        assert_eq!(table.env.get("TOKEN").map(String::as_str), Some(secret));
        assert!(table.unreadable.is_empty());
        assert_eq!(agent_launch::redact(secret).as_ref(), "[redacted]");
    }

    #[test]
    fn renaming_a_secret_keeps_its_value_in_the_table() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let secret = "renamed-secret-value";
        service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "TOKEN", "value": secret, "secret": true}
                ]}})),
            )
            .unwrap();
        service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "NEW_TOKEN", "was": "TOKEN", "secret": true}
                ]}})),
            )
            .unwrap();
        let table = agent_launch::get(HarnessId::Pi);
        assert_eq!(table.env.get("NEW_TOKEN").map(String::as_str), Some(secret));
        assert!(!table.env.contains_key("TOKEN"));
        let view_json = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(
            view_json["env"],
            json!([{"name": "NEW_TOKEN", "secret": true}])
        );
        assert!(!view_json.to_string().contains(secret));
    }

    #[test]
    fn open_publishes_and_an_old_refused_arg_stays_on_disk_without_blocking_env() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let binary = executable(tmp.path(), "#!/bin/sh\nexit 0\n");
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {
                    "pi": {
                        "binary": binary.to_string_lossy(),
                        "args": "--print",
                        "env": [{"name": "A", "value": "1", "secret": false}]
                    }
                }
            }),
        );
        let service = AgentLaunches::open(tmp.path());
        let table = agent_launch::get(HarnessId::Pi);
        assert_eq!(table.binary.as_deref(), Some(binary.as_path()));
        assert!(table.args.is_empty());
        assert_eq!(table.env.get("A").map(String::as_str), Some("1"));

        service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "B", "value": "2", "secret": false}
                ]}})),
            )
            .unwrap();
        let table = agent_launch::get(HarnessId::Pi);
        assert!(table.args.is_empty());
        assert_eq!(table.env.get("B").map(String::as_str), Some("2"));
        let disk = file_json(tmp.path());
        assert_eq!(disk["agents"]["pi"]["args"], json!("--print"));
    }

    #[test]
    fn the_view_marks_stored_args_and_env_left_out() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {
                    "pi": {
                        "args": "--chrome --print",
                        "env": [
                            {"name": "A", "value": "1", "secret": false},
                            {"name": "PATH", "value": "x", "secret": false},
                            {"name": "TOKEN", "value": "bad-secret\0value", "secret": true}
                        ]
                    }
                }
            }),
        );
        let service = AgentLaunches::open(tmp.path());
        let table = agent_launch::get(HarnessId::Pi);
        assert!(table.args.is_empty());
        assert_eq!(table.env.len(), 1);
        assert_eq!(table.env.get("A").map(String::as_str), Some("1"));

        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(
            view["argsProblem"],
            json!({"code": "reserved_flag", "detail": "--print"})
        );
        assert_eq!(
            view["env"],
            json!([
                {"name": "A", "secret": false, "value": "1"},
                {"name": "PATH", "secret": false, "value": "x", "problem": "reserved_name"},
                {"name": "TOKEN", "secret": true, "problem": "bad_value"}
            ])
        );
        assert!(!view.to_string().contains("bad-secret"));
    }

    #[test]
    fn the_view_marks_a_newer_file_until_a_save_reads_the_file_again() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({"version": 3, "agents": {"pi": {"args": "--newer"}}}),
        );
        let service = AgentLaunches::open(tmp.path());
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view["file"], json!("newer"));

        write_launch_file(
            tmp.path(),
            json!({"version": 1, "agents": {"pi": {"args": "--safe"}}}),
        );
        service.set(HarnessId::Pi, &patch(json!({}))).unwrap();
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert!(view.get("file").is_none(), "{view}");
    }

    #[cfg(unix)]
    #[test]
    fn the_view_marks_an_unreadable_file_until_a_save_reads_it_again() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({"version": 1, "agents": {"pi": {"args": "--safe"}}}),
        );
        let path = tmp.path().join(FILE_NAME);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let service = AgentLaunches::open(tmp.path());
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view["file"], json!("unreadable"));

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        service.set(HarnessId::Pi, &patch(json!({}))).unwrap();
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert!(view.get("file").is_none(), "{view}");
    }

    #[test]
    fn the_view_marks_a_reset_file_until_a_save_succeeds() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(FILE_NAME), b"not json").unwrap();
        let service = AgentLaunches::open(tmp.path());
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view["file"], json!("reset"));

        service.set(HarnessId::Pi, &patch(json!({}))).unwrap();
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert!(view.get("file").is_none(), "{view}");
    }

    #[test]
    fn a_reset_file_notice_clears_only_for_the_saved_agent() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(FILE_NAME), b"not json").unwrap();
        let service = AgentLaunches::open(tmp.path());
        for id in [HarnessId::Pi, HarnessId::ClaudeCode, HarnessId::Codex] {
            let view = serde_json::to_value(service.view(id, None)).unwrap();
            assert_eq!(view["file"], json!("reset"));
        }

        service.set(HarnessId::Pi, &patch(json!({}))).unwrap();
        let pi = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        let claude = serde_json::to_value(service.view(HarnessId::ClaudeCode, None)).unwrap();
        let codex = serde_json::to_value(service.view(HarnessId::Codex, None)).unwrap();
        assert!(pi.get("file").is_none(), "{pi}");
        assert_eq!(claude["file"], json!("reset"));
        assert_eq!(codex["file"], json!("reset"));

        service
            .set(HarnessId::ClaudeCode, &patch(json!({})))
            .unwrap();
        let claude = serde_json::to_value(service.view(HarnessId::ClaudeCode, None)).unwrap();
        let codex = serde_json::to_value(service.view(HarnessId::Codex, None)).unwrap();
        assert!(claude.get("file").is_none(), "{claude}");
        assert_eq!(codex["file"], json!("reset"));
    }

    #[test]
    fn the_view_marks_only_the_agent_whose_entry_was_left_out() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {
                    "claude-code": {"binary": 7},
                    "pi": {"args": "--safe"}
                }
            }),
        );
        let service = AgentLaunches::open(tmp.path());
        let claude = serde_json::to_value(service.view(HarnessId::ClaudeCode, None)).unwrap();
        let pi = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(claude["file"], json!("reset"));
        assert!(pi.get("file").is_none(), "{pi}");

        service.set(HarnessId::Pi, &patch(json!({}))).unwrap();
        service.set(HarnessId::Pi, &patch(json!({}))).unwrap();
        let claude = serde_json::to_value(service.view(HarnessId::ClaudeCode, None)).unwrap();
        assert_eq!(claude["file"], json!("reset"));
        assert!(tmp.path().join("agent-launch.json.bad").exists());
        assert!(!tmp.path().join("agent-launch.json.bad.1").exists());

        service
            .set(HarnessId::ClaudeCode, &patch(json!({})))
            .unwrap();
        let claude = serde_json::to_value(service.view(HarnessId::ClaudeCode, None)).unwrap();
        assert!(claude.get("file").is_none(), "{claude}");
    }

    #[test]
    fn open_keeps_a_missing_custom_binary_in_the_table() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let binary = executable(tmp.path(), "#!/bin/sh\nexit 0\n");
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"binary": binary.to_string_lossy()}}
            }),
        );
        std::fs::remove_file(&binary).unwrap();
        let service = AgentLaunches::open(tmp.path());
        assert_eq!(
            agent_launch::get(HarnessId::Pi).binary.as_deref(),
            Some(binary.as_path())
        );
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view["resolved"]["source"], json!("custom"));
        assert_eq!(view["resolved"]["path"], json!(binary.to_string_lossy()));
        assert_eq!(view["resolved"]["version"], serde_json::Value::Null);
        assert_eq!(view["problem"], json!("not_found"));
    }

    #[test]
    fn an_env_edit_keeps_a_missing_binary_in_the_table() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let binary = executable(tmp.path(), "#!/bin/sh\nexit 0\n");
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"binary": binary.to_string_lossy()}}
            }),
        );
        std::fs::remove_file(&binary).unwrap();
        let service = AgentLaunches::open(tmp.path());
        service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "A", "value": "1", "secret": false}
                ]}})),
            )
            .unwrap();
        let table = agent_launch::get(HarnessId::Pi);
        assert_eq!(table.binary.as_deref(), Some(binary.as_path()));
        assert_eq!(table.env.get("A").map(String::as_str), Some("1"));
    }

    #[test]
    fn a_new_missing_binary_is_refused() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let missing = tmp.path().join("missing-agent");
        let errors = service
            .set(
                HarnessId::Pi,
                &patch(json!({"binary": missing.to_string_lossy()})),
            )
            .unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![("binary".to_string(), None, "not_found".to_string())]
        );
        assert!(agent_launch::get(HarnessId::Pi).is_empty());
    }

    #[test]
    fn the_view_marks_a_custom_binary_that_is_not_executable() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        #[cfg(windows)]
        let binary = tmp.path().join("agent.txt");
        #[cfg(not(windows))]
        let binary = tmp.path().join("agent");
        std::fs::write(&binary, "not launchable").unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"binary": binary.to_string_lossy()}}
            }),
        );
        let service = AgentLaunches::open(tmp.path());
        assert_eq!(
            agent_launch::get(HarnessId::Pi).binary.as_deref(),
            Some(binary.as_path())
        );
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view["resolved"]["source"], json!("custom"));
        assert_eq!(view["resolved"]["version"], serde_json::Value::Null);
        assert_eq!(view["problem"], json!("not_executable"));
    }

    #[cfg(unix)]
    #[test]
    fn the_view_does_not_run_a_custom_binary_rejected_as_a_lazy_installer() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let marker = tmp.path().join("ran-marker");
        let marker_text = marker.to_string_lossy().replace('\'', "'\\''");
        let binary = executable(
            tmp.path(),
            &format!("#!/bin/sh\n# ascii-lazy-harness pi\ntouch '{marker_text}'\necho 1.2.3\n"),
        );
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"binary": binary.to_string_lossy()}}
            }),
        );
        let service = AgentLaunches::open(tmp.path());
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view["problem"], json!("not_executable"));
        assert_eq!(view["resolved"]["path"], json!(binary.to_string_lossy()));
        assert_eq!(view["resolved"]["version"], serde_json::Value::Null);
        assert!(!marker.exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_view_of_an_agent_without_a_binary_field_does_not_run_its_executable() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let marker = tmp.path().join("ran-marker");
        let marker_text = marker.to_string_lossy().replace('\'', "'\\''");
        let found = executable(tmp.path(), &format!("#!/bin/sh\ntouch '{marker_text}'\necho 1.2.3\n"));
        let service = AgentLaunches::open(tmp.path());
        for id in [HarnessId::Cursor, HarnessId::Antigravity, HarnessId::Mock] {
            let view = serde_json::to_value(service.view(id, Some(found.clone()))).unwrap();
            assert_eq!(view["resolved"], serde_json::Value::Null, "{id:?}");
        }
        assert!(!marker.exists());
    }

    #[test]
    fn cursor_and_antigravity_take_env_only_and_refuse_names_zeron_sets() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        for id in [HarnessId::Cursor, HarnessId::Antigravity] {
            service
                .set(id, &patch(json!({"env": {"put": [
                    {"name": "HTTPS_PROXY", "value": "http://proxy.test", "secret": false}
                ]}})))
                .unwrap();
            assert_eq!(
                agent_launch::get(id).env.get("HTTPS_PROXY").map(String::as_str),
                Some("http://proxy.test"),
                "{id:?}"
            );
            let errors = service
                .set(id, &patch(json!({"binary": "/bin/sh", "args": "--verbose"})))
                .unwrap_err();
            assert_eq!(
                codes(&errors),
                vec![
                    ("binary".to_string(), None, "unsupported".to_string()),
                    ("args".to_string(), None, "unsupported".to_string()),
                ],
                "{id:?}"
            );
        }
        for (id, name, code) in [
            (HarnessId::Cursor, "CURSOR_API_KEY", "use_sign_in"),
            (HarnessId::Cursor, "CURSOR_SDK_SHIM_EXECUTABLE", "reserved_name"),
            (HarnessId::Antigravity, "GEMINI_HOME", "reserved_name"),
            (HarnessId::Antigravity, "CLOUD_CODE_URL", "reserved_name"),
        ] {
            let errors = service
                .set(id, &patch(json!({"env": {"put": [
                    {"name": name, "value": "x", "secret": false}
                ]}})))
                .unwrap_err();
            assert_eq!(
                codes(&errors),
                vec![("env".to_string(), Some(name.to_string()), code.to_string())],
                "{id:?} {name}"
            );
        }
    }

    #[test]
    fn an_unsupported_agent_is_rejected_and_views_as_unsupported() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let errors = service.set(HarnessId::Mock, &patch(json!({}))).unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![("agent".to_string(), None, "unsupported".to_string())]
        );
        let found = tmp.path().join("mock-agent");
        let view = serde_json::to_value(service.view(HarnessId::Mock, Some(found.clone()))).unwrap();
        assert_eq!(
            view,
            json!({
                "supported": false,
                "fields": [],
                "binary": null,
                "args": "",
                "env": [],
                "options": [],
                "resolved": null,
                "problem": null
            })
        );
    }

    #[test]
    fn the_view_lists_the_fields_each_agent_has() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let claude = serde_json::to_value(service.view(HarnessId::ClaudeCode, None)).unwrap();
        assert_eq!(
            claude["fields"],
            json!(["binary", "args", "env", "config_dir", "auto_compact_window"])
        );
        let codex = serde_json::to_value(service.view(HarnessId::Codex, None)).unwrap();
        assert_eq!(
            codex["fields"],
            json!(["binary", "args", "env", "config_dir"])
        );
        let pi = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(pi["fields"], json!(["binary", "args", "env"]));
        for id in HarnessId::ALL {
            let view = serde_json::to_value(service.view(id, None)).unwrap();
            let fields: Vec<&str> = agent_launch::fields(id)
                .iter()
                .map(|field| field.as_str())
                .collect();
            assert_eq!(view["fields"], json!(fields), "{id:?}");
            assert_eq!(view["supported"], json!(!fields.is_empty()), "{id:?}");
        }
    }

    #[test]
    fn an_option_is_set_by_key_viewed_published_and_cleared_with_null() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        let view = serde_json::to_value(service.view(id, None)).unwrap();
        assert_eq!(
            view["options"],
            json!([
                {"key": "config_dir", "kind": "text", "value": null},
                {
                    "key": "auto_compact_window",
                    "kind": "text",
                    "min": 100000,
                    "max": 1000000,
                    "value": null
                }
            ])
        );

        service
            .set(id, &patch(json!({"options": {"auto_compact_window": " 0300000 "}})))
            .unwrap();
        assert_eq!(
            file_json(tmp.path())["agents"]["claude-code"]["options"],
            json!({"auto_compact_window": "300000"})
        );
        let table = agent_launch::get(id);
        assert_eq!(
            table.option(&agent_launch::AUTO_COMPACT_WINDOW),
            Some(&json!("300000"))
        );
        let view = serde_json::to_value(service.view(id, None)).unwrap();
        assert_eq!(view["options"][1]["value"], json!("300000"));
        assert!(view["options"][1].get("problem").is_none());

        service
            .set(id, &patch(json!({"options": {"auto_compact_window": null}})))
            .unwrap();
        assert!(agent_launch::get(id).is_empty());
        assert!(
            !file_json(tmp.path())["agents"]
                .as_object()
                .unwrap()
                .contains_key("claude-code")
        );
    }

    #[test]
    fn unknown_unsupported_and_bad_options_are_refused_and_nothing_is_saved() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        service
            .set(
                HarnessId::ClaudeCode,
                &patch(json!({"options": {"auto_compact_window": "200000"}})),
            )
            .unwrap();
        let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        for (id, options, expected) in [
            (
                HarnessId::Codex,
                json!({"auto_compact_window": "300000"}),
                ("auto_compact_window", "unsupported"),
            ),
            (
                HarnessId::ClaudeCode,
                json!({"future_option": true}),
                ("future_option", "unsupported"),
            ),
            (
                HarnessId::ClaudeCode,
                json!({"auto_compact_window": "99999"}),
                ("auto_compact_window", "out_of_range"),
            ),
            (
                HarnessId::ClaudeCode,
                json!({"auto_compact_window": "300k"}),
                ("auto_compact_window", "not_a_number"),
            ),
            (
                HarnessId::ClaudeCode,
                json!({"auto_compact_window": 300000}),
                ("auto_compact_window", "bad_value"),
            ),
        ] {
            let errors = service
                .set(id, &patch(json!({"options": options})))
                .unwrap_err();
            assert_eq!(
                codes(&errors),
                vec![(expected.0.to_string(), None, expected.1.to_string())],
                "{id:?} {options}"
            );
        }
        assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
        assert_eq!(
            agent_launch::get(HarnessId::ClaudeCode).option(&agent_launch::AUTO_COMPACT_WINDOW),
            Some(&json!("200000"))
        );
    }

    #[test]
    fn a_config_dir_is_saved_expanded_and_refused_unless_it_is_a_directory() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let dir = tmp.path().join("codex-home");
        std::fs::create_dir_all(&dir).unwrap();
        let file = tmp.path().join("file");
        std::fs::write(&file, "").unwrap();
        for (value, code) in [
            (json!("codex-home"), "not_absolute_dir"),
            (json!(tmp.path().join("missing")), "dir_not_found"),
            (json!(file), "not_a_dir"),
        ] {
            let errors = service
                .set(
                    HarnessId::Codex,
                    &patch(json!({"options": {"config_dir": value}})),
                )
                .unwrap_err();
            assert_eq!(
                codes(&errors),
                vec![("config_dir".to_string(), None, code.to_string())]
            );
        }
        assert!(agent_launch::get(HarnessId::Codex).is_empty());

        let text = dir.to_string_lossy().into_owned();
        service
            .set(
                HarnessId::Codex,
                &patch(json!({"options": {"config_dir": format!(" {text} ")}})),
            )
            .unwrap();
        assert_eq!(
            file_json(tmp.path())["agents"]["codex"]["options"],
            json!({"config_dir": text})
        );
        assert_eq!(
            agent_launch::get(HarnessId::Codex).config_dir(),
            Some(dir.clone())
        );
        assert_eq!(
            agent_launch::config_dir(HarnessId::Codex),
            Some(dir.clone())
        );
        let view = serde_json::to_value(service.view(HarnessId::Codex, None)).unwrap();
        assert_eq!(
            view["options"],
            json!([{"key": "config_dir", "kind": "text", "value": text}])
        );

        std::fs::remove_dir(&dir).unwrap();
        let (reopened, log) = super::super::tests::logged(|| AgentLaunches::open(tmp.path()));
        assert!(
            log.contains("config_dir") && log.contains("dir_not_found"),
            "{log}"
        );
        assert_eq!(agent_launch::get(HarnessId::Codex).config_dir(), Some(dir.clone()));
        let view = serde_json::to_value(reopened.view(HarnessId::Codex, None)).unwrap();
        assert_eq!(view["options"][0]["problem"], json!("dir_not_found"));
        assert_eq!(agent_launch::get(HarnessId::Codex).config_dir_problem(), None);

        std::fs::write(&dir, "").unwrap();
        let reopened = AgentLaunches::open(tmp.path());
        assert_eq!(agent_launch::get(HarnessId::Codex).config_dir(), Some(dir.clone()));
        assert_eq!(
            agent_launch::get(HarnessId::Codex).config_dir_problem(),
            Some("not_a_dir")
        );
        assert_eq!(agent_launch::config_dir(HarnessId::Codex), Some(dir.clone()));
        let view = serde_json::to_value(reopened.view(HarnessId::Codex, None)).unwrap();
        assert_eq!(view["options"][0]["problem"], json!("not_a_dir"));
        std::fs::remove_file(&dir).unwrap();

        reopened
            .set(
                HarnessId::Codex,
                &patch(json!({"options": {"config_dir": null}})),
            )
            .unwrap();
        assert!(agent_launch::get(HarnessId::Codex).is_empty());

        write_launch_file(
            tmp.path(),
            json!({"version": 1, "agents": {"codex": {"options": {"config_dir": "codex-home"}}}}),
        );
        AgentLaunches::open(tmp.path());
        assert_eq!(
            agent_launch::get(HarnessId::Codex).config_dir_problem(),
            Some("not_absolute_dir")
        );
    }

    #[test]
    fn stored_options_that_dont_apply_are_left_out_logged_and_kept_on_disk() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {
                    "claude-code": {
                        "options": {"auto_compact_window": "50", "future_option": {"a": 1}}
                    },
                    "codex": {"options": {"auto_compact_window": "300000"}}
                }
            }),
        );
        let (service, log) = super::super::tests::logged(|| AgentLaunches::open(tmp.path()));
        assert!(agent_launch::get(HarnessId::ClaudeCode).is_empty());
        assert!(agent_launch::get(HarnessId::Codex).is_empty());
        assert!(log.contains("auto_compact_window") && log.contains("out_of_range"), "{log}");
        assert!(log.contains("options") && log.contains("unsupported"), "{log}");
        let view = serde_json::to_value(service.view(HarnessId::ClaudeCode, None)).unwrap();
        assert_eq!(view["options"][1]["value"], json!("50"));
        assert_eq!(view["options"][1]["problem"], json!("out_of_range"));

        service
            .set(HarnessId::ClaudeCode, &patch(json!({"args": "--chrome"})))
            .unwrap();
        let disk = file_json(tmp.path());
        assert_eq!(
            disk["agents"]["claude-code"]["options"],
            json!({"auto_compact_window": "50", "future_option": {"a": 1}})
        );
        assert_eq!(
            disk["agents"]["codex"]["options"],
            json!({"auto_compact_window": "300000"})
        );
    }

    #[test]
    fn a_patch_for_a_field_the_agent_does_not_have_is_refused() {
        let binary_and_env = [Field::Binary, Field::Env];
        let errors = unsupported_fields(
            &binary_and_env,
            &patch(json!({"binary": null, "args": "--verbose", "env": {"put": []}})),
        );
        assert_eq!(
            codes(&errors),
            vec![("args".to_string(), None, "unsupported".to_string())]
        );
        for (fields, change, field) in [
            (&binary_and_env[..], json!({"args": null}), "args"),
            (&[Field::Env][..], json!({"binary": null}), "binary"),
            (&[Field::Binary][..], json!({"env": {"put": []}}), "env"),
        ] {
            assert_eq!(
                codes(&unsupported_fields(fields, &patch(change))),
                vec![(field.to_string(), None, "unsupported".to_string())]
            );
        }
        assert!(
            unsupported_fields(
                &[Field::Binary, Field::Args, Field::Env],
                &patch(json!({"binary": null, "args": "--verbose", "env": {"put": []}})),
            )
            .is_empty()
        );

        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let errors = service
            .set(HarnessId::Cursor, &patch(json!({"args": "--verbose"})))
            .unwrap_err();
        let refused = if agent_launch::fields(HarnessId::Cursor).is_empty() {
            "agent"
        } else {
            "args"
        };
        assert_eq!(
            codes(&errors),
            vec![(refused.to_string(), None, "unsupported".to_string())]
        );
        assert!(!tmp.path().join(FILE_NAME).exists());
        assert!(agent_launch::get(HarnessId::Cursor).args.is_empty());
    }

    #[test]
    fn a_stored_field_the_agent_does_not_have_is_not_applied() {
        let stored = StoredLaunch {
            binary: Some("/bin/sh".into()),
            args: Some("--append-system-prompt brief".into()),
            env: vec![StoredVar {
                name: "A".into(),
                value: "1".into(),
                secret: false,
                extra: Default::default(),
                kept: Default::default(),
            }],
            ..Default::default()
        };
        let all = table_launch_with(
            HarnessId::Pi,
            &[Field::Binary, Field::Args, Field::Env],
            &stored,
            false,
        );
        assert_eq!(all.args, ["--append-system-prompt", "brief"]);

        let launch = table_launch_with(HarnessId::Pi, &[Field::Binary, Field::Env], &stored, false);
        assert!(launch.args.is_empty());
        assert_eq!(launch.binary, all.binary);
        assert_eq!(launch.env.get("A").map(String::as_str), Some("1"));

        let launch = table_launch_with(HarnessId::Pi, &[Field::Args], &stored, false);
        assert_eq!(launch.binary, None);
        assert!(launch.env.is_empty());
        assert_eq!(launch.args, ["--append-system-prompt", "brief"]);

        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"cursor": {"args": "--verbose"}}
            }),
        );
        let _service = AgentLaunches::open(tmp.path());
        assert!(agent_launch::get(HarnessId::Cursor).args.is_empty());
    }

    #[test]
    fn several_errors_are_collected_and_nothing_is_saved_or_published() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let secret = "bad-secret-value\0with-nul";
        let errors = service
            .set(
                HarnessId::Pi,
                &patch(json!({
                    "binary": "relative-agent",
                    "args": "--print",
                    "env": {"put": [
                        {"name": "1BAD", "value": "x", "secret": false},
                        {"name": "PATH", "value": "x", "secret": false},
                        {"name": "TOKEN", "value": secret, "secret": true}
                    ]}
                })),
            )
            .unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![
                ("binary".to_string(), None, "not_absolute".to_string()),
                ("args".to_string(), None, "reserved_flag".to_string()),
                (
                    "env".to_string(),
                    Some("1BAD".to_string()),
                    "bad_name".to_string()
                ),
                (
                    "env".to_string(),
                    Some("PATH".to_string()),
                    "reserved_name".to_string()
                ),
                (
                    "env".to_string(),
                    Some("TOKEN".to_string()),
                    "bad_value".to_string()
                )
            ]
        );
        assert!(!tmp.path().join(FILE_NAME).exists());
        assert!(agent_launch::get(HarnessId::Pi).is_empty());
        let serialized = serde_json::to_string(&errors).unwrap();
        assert!(!serialized.contains("bad-secret-value"), "{serialized}");
        let debug = format!("{errors:?}");
        assert!(!debug.contains("bad-secret-value"), "{debug}");
    }

    #[test]
    fn every_binary_check_error_is_returned() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let missing = tmp.path().join("missing-agent");
        #[cfg(windows)]
        let not_executable = {
            let path = tmp.path().join("agent.txt");
            std::fs::write(&path, "not launchable").unwrap();
            path
        };
        #[cfg(not(windows))]
        let not_executable = {
            let path = tmp.path().join("agent");
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            path
        };
        for (binary, code) in [
            ("relative-agent".to_string(), "not_absolute"),
            (missing.to_string_lossy().into_owned(), "not_found"),
            (
                not_executable.to_string_lossy().into_owned(),
                "not_executable",
            ),
        ] {
            let errors = service
                .set(HarnessId::Pi, &patch(json!({"binary": binary})))
                .unwrap_err();
            assert_eq!(
                codes(&errors),
                vec![("binary".to_string(), None, code.to_string())]
            );
        }
    }

    #[test]
    fn every_args_check_error_is_returned() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let long = format!("--x {}", "a".repeat(4100));
        for (args, code) in [
            (long, "too_long"),
            ("--x \"unclosed".to_string(), "unclosed_quote"),
            ("--x\0".to_string(), "bad_value"),
            ("--x | more".to_string(), "shell_syntax"),
            ("plain".to_string(), "not_a_flag"),
            ("--print".to_string(), "reserved_flag"),
        ] {
            let errors = service
                .set(HarnessId::Pi, &patch(json!({"args": args})))
                .unwrap_err();
            assert_eq!(
                codes(&errors),
                vec![("args".to_string(), None, code.to_string())]
            );
        }
    }

    #[test]
    fn env_check_and_patch_errors_are_returned() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let use_accounts = service
            .set(
                HarnessId::Codex,
                &patch(json!({"env": {"put": [
                    {"name": "OPENAI_API_KEY", "value": "x", "secret": true}
                ]}})),
            )
            .unwrap_err();
        assert_eq!(
            codes(&use_accounts),
            vec![(
                "env".to_string(),
                Some("OPENAI_API_KEY".to_string()),
                "use_accounts".to_string()
            )]
        );
        let value_needed = service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "TOKEN", "secret": true}
                ]}})),
            )
            .unwrap_err();
        assert_eq!(
            codes(&value_needed),
            vec![(
                "env".to_string(),
                Some("TOKEN".to_string()),
                "value_needed".to_string()
            )]
        );
    }

    #[test]
    fn env_remove_of_a_missing_variable_is_changed() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "A", "value": "1", "secret": false}
                ]}})),
            )
            .unwrap();
        let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let errors = service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"remove": ["UNKNOWN"]}})),
            )
            .unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![(
                "env".to_string(),
                Some("UNKNOWN".to_string()),
                "changed".to_string()
            )]
        );
        assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
    }

    #[test]
    fn env_error_replies_cut_assignment_values_and_long_names() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let secret = "sk-abc-secret";
        let pasted = format!("TOKEN={secret}");
        let errors = service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": pasted, "value": "x", "secret": true}
                ]}})),
            )
            .unwrap_err();
        assert_eq!(
            serde_json::to_value(&errors).unwrap(),
            json!([{
                "field": "env",
                "name": "TOKEN",
                "code": "bad_name",
                "detail": "TOKEN"
            }])
        );
        let serialized = serde_json::to_string(&errors).unwrap();
        assert!(!serialized.contains(secret), "{serialized}");

        let long = format!("{}!{}", "A".repeat(39), "Z".repeat(80));
        let error = launch_error(
            "env",
            Some(long.clone()),
            LaunchError::about("bad_name", long),
        );
        let expected = format!("{}!", "A".repeat(39));
        assert_eq!(error.name.as_deref(), Some(expected.as_str()));
        assert_eq!(error.detail.as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn duplicate_env_error_names_cut_assignment_values() {
        let secret = "sk-duplicate-secret";
        let pasted = format!("TOKEN={secret}");
        let var = |name: &str| StoredVar {
            name: name.to_string(),
            value: "x".to_string(),
            secret: true,
            extra: Default::default(),
            kept: Default::default(),
        };
        let errors = duplicate_errors(&[var(&pasted), var(&pasted)]);
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].name.as_deref(), Some("TOKEN"));
        let serialized = serde_json::to_string(&errors).unwrap();
        assert!(!serialized.contains(secret), "{serialized}");

        let error = patch_error(PatchError::Duplicate(pasted));
        assert_eq!(error.name.as_deref(), Some("TOKEN"));
        let serialized = serde_json::to_string(&error).unwrap();
        assert!(!serialized.contains(secret), "{serialized}");
    }

    #[test]
    fn invalid_env_can_be_repaired_one_removal_at_a_time() {
        let _test = table_guard();
        for names in [
            vec!["A".into(), "A".into(), "B".into(), "B".into()],
            (0..66).map(|i| format!("VAR{i}")).collect(),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let env = names
                .iter()
                .map(|name| json!({"name": name, "value": "x", "secret": false}))
                .collect::<Vec<_>>();
            write_launch_file(
                tmp.path(),
                json!({"version": 1, "agents": {"pi": {"env": env}}}),
            );
            let service = AgentLaunches::open(tmp.path());
            let remove = patch(json!({"env": {"remove": [names[0]]}}));
            service.set(HarnessId::Pi, &remove).unwrap();
            assert!(service.set(HarnessId::Pi, &remove).is_err());
            let add =
                patch(json!({"env": {"put": [{"name": "NEW", "value": "x", "secret": false}]}}));
            assert!(service.set(HarnessId::Pi, &add).is_err());
            let remove = patch(json!({"env": {"remove": [names.last()]}}));
            service.set(HarnessId::Pi, &remove).unwrap();
        }
    }

    #[test]
    fn duplicate_and_too_many_env_errors_save_nothing() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"env": [
                    {"name": "A", "value": "1", "secret": false},
                    {"name": "B", "value": "2", "secret": false}
                ]}}
            }),
        );
        let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let service = AgentLaunches::open(tmp.path());
        let duplicate = service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "B", "was": "A", "value": "changed", "secret": false}
                ]}})),
            )
            .unwrap_err();
        assert_eq!(
            codes(&duplicate),
            vec![(
                "env".to_string(),
                Some("B".to_string()),
                "duplicate".to_string()
            )]
        );
        assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);

        let tmp = tempfile::tempdir().unwrap();
        let env = (0..64)
            .map(|index| json!({"name": format!("VAR{index}"), "value": "x", "secret": false}))
            .collect::<Vec<_>>();
        write_launch_file(
            tmp.path(),
            json!({"version": 1, "agents": {"pi": {"env": env}}}),
        );
        let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let service = AgentLaunches::open(tmp.path());
        let too_many = service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "VAR64", "value": "x", "secret": false}
                ]}})),
            )
            .unwrap_err();
        assert_eq!(
            codes(&too_many),
            vec![("env".to_string(), None, "too_many".to_string())]
        );
        assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
    }

    #[cfg(windows)]
    #[test]
    fn duplicate_env_names_ignore_case_on_windows() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({"version": 1, "agents": {"pi": {"env": [
                {"name": "NAME", "value": "1", "secret": false}
            ]}}}),
        );
        let service = AgentLaunches::open(tmp.path());
        let errors = service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "name", "value": "2", "secret": false, "add": true}
                ]}})),
            )
            .unwrap_err();
        assert!(errors.iter().any(|error| error.code == "duplicate"));
    }

    #[test]
    fn a_secret_the_store_refuses_is_a_row_error() {
        struct Locked;

        impl SecretStore for Locked {
            fn get(&self, _: &str, _: &str) -> std::io::Result<Option<String>> {
                Ok(None)
            }

            fn set(&self, _: &str, _: &str, _: &str) -> std::io::Result<()> {
                Err(std::io::Error::other("the secret store is locked"))
            }

            fn delete(&self, _: &str, _: &str) -> std::io::Result<()> {
                Ok(())
            }
        }

        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open_with(tmp.path(), Arc::new(Locked));
        let errors = service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "TOKEN", "value": "refused-secret-1234", "secret": true}
                ]}})),
            )
            .unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![(
                "env".to_string(),
                Some("TOKEN".to_string()),
                "secret_not_stored".to_string()
            )]
        );
        assert!(!tmp.path().join(FILE_NAME).exists());
    }

    #[test]
    fn a_locked_keychain_is_named_in_the_row_error() {
        struct KeychainLocked;

        impl SecretStore for KeychainLocked {
            fn get(&self, _: &str, _: &str) -> std::io::Result<Option<String>> {
                Ok(None)
            }

            fn set(&self, _: &str, _: &str, _: &str) -> std::io::Result<()> {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    super::super::secrets::Locked("the Keychain is locked".into()),
                ))
            }

            fn delete(&self, _: &str, _: &str) -> std::io::Result<()> {
                Ok(())
            }
        }

        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open_with(tmp.path(), Arc::new(KeychainLocked));
        let errors = service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "TOKEN", "value": "refused-secret-1234", "secret": true}
                ]}})),
            )
            .unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![(
                "env".to_string(),
                Some("TOKEN".to_string()),
                "secret_store_locked".to_string()
            )]
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_io_error_is_couldnt_save() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let result = service.set(HarnessId::Pi, &patch(json!({})));
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let errors = result.unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![("file".to_string(), None, "couldnt_save".to_string())]
        );
    }

    #[cfg(unix)]
    #[test]
    fn recovery_publishes_every_agent_when_the_patch_is_saved() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {
                    "pi": {"env": [{"name": "A", "value": "1", "secret": false}]},
                    "codex": {"env": [{"name": "B", "value": "2", "secret": false}]}
                }
            }),
        );
        let path = tmp.path().join(FILE_NAME);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let service = AgentLaunches::open(tmp.path());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

        service
            .set(
                HarnessId::Pi,
                &patch(json!({"env": {"put": [
                    {"name": "C", "value": "3", "secret": false}
                ]}})),
            )
            .unwrap();
        let pi = agent_launch::get(HarnessId::Pi);
        assert_eq!(pi.env.get("A").map(String::as_str), Some("1"));
        assert_eq!(pi.env.get("C").map(String::as_str), Some("3"));
        assert_eq!(
            agent_launch::get(HarnessId::Codex)
                .env
                .get("B")
                .map(String::as_str),
            Some("2")
        );
    }

    #[cfg(unix)]
    #[test]
    fn recovery_publishes_every_agent_even_when_the_patch_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {
                    "pi": {"env": [{"name": "A", "value": "1", "secret": false}]},
                    "codex": {"env": [{"name": "B", "value": "2", "secret": false}]}
                }
            }),
        );
        let path = tmp.path().join(FILE_NAME);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let service = AgentLaunches::open(tmp.path());
        assert!(agent_launch::get(HarnessId::Pi).is_empty());
        assert!(agent_launch::get(HarnessId::Codex).is_empty());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

        let errors = service
            .set(HarnessId::Pi, &patch(json!({"args": "--print"})))
            .unwrap_err();
        assert_eq!(
            codes(&errors),
            vec![("args".to_string(), None, "reserved_flag".to_string())]
        );
        assert_eq!(
            agent_launch::get(HarnessId::Pi)
                .env
                .get("A")
                .map(String::as_str),
            Some("1")
        );
        assert_eq!(
            agent_launch::get(HarnessId::Codex)
                .env
                .get("B")
                .map(String::as_str),
            Some("2")
        );
    }

    #[test]
    fn a_new_binary_without_a_version_only_warns() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let binary = executable(tmp.path(), "#!/bin/sh\nexit 0\n");
        let warnings = service
            .set(
                HarnessId::Pi,
                &patch(json!({"binary": binary.to_string_lossy()})),
            )
            .unwrap();
        assert_eq!(
            serde_json::to_value(&warnings).unwrap(),
            json!([{"field": "binary", "code": "version_unknown"}])
        );
        assert_eq!(
            agent_launch::get(HarnessId::Pi).binary.as_deref(),
            Some(binary.as_path())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_slow_version_probe_does_not_block_another_agents_set() {
        use std::time::{Duration, Instant};

        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let marker = tmp.path().join("probe-started");
        let marker_text = marker.to_string_lossy().replace('\'', "'\\''");
        let binary = executable(
            tmp.path(),
            &format!("#!/bin/sh\ntouch '{marker_text}'\nsleep 4\necho 1.2.3\n"),
        );
        let change = patch(json!({"binary": binary.to_string_lossy()}));
        std::thread::scope(|scope| {
            let first = scope.spawn(|| service.set(HarnessId::Pi, &change));
            for _ in 0..1000 {
                if marker.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(marker.exists());
            let started = Instant::now();
            service.set(HarnessId::Codex, &patch(json!({}))).unwrap();
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "another agent's set waited {:?}",
                started.elapsed()
            );
            first.join().unwrap().unwrap();
        });
    }

    #[test]
    fn the_view_resolves_environment_found_or_nothing() {
        let _test = table_guard();
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let environment = tmp.path().join("environment-agent");
        unsafe { std::env::set_var("PI_EXECUTABLE", &environment) };
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view["resolved"]["source"], json!("environment"));
        assert_eq!(
            view["resolved"]["path"],
            json!(environment.to_string_lossy())
        );
        assert_eq!(view["resolved"]["version"], serde_json::Value::Null);

        unsafe { std::env::set_var("PI_EXECUTABLE", "") };
        let found = tmp.path().join("found-agent");
        let view = serde_json::to_value(service.view(HarnessId::Pi, Some(found.clone()))).unwrap();
        assert_eq!(view["resolved"]["source"], json!("found"));
        assert_eq!(view["resolved"]["path"], json!(found.to_string_lossy()));

        unsafe { std::env::remove_var("PI_EXECUTABLE") };
        let view = serde_json::to_value(service.view(HarnessId::Pi, None)).unwrap();
        assert_eq!(view["resolved"], serde_json::Value::Null);
    }

    #[test]
    fn each_agent_with_a_binary_field_reads_its_own_executable_variable() {
        for (id, name) in [
            (HarnessId::ClaudeCode, "CLAUDE_CODE_EXECUTABLE"),
            (HarnessId::Codex, "CODEX_EXECUTABLE"),
            (HarnessId::Pi, "PI_EXECUTABLE"),
            (HarnessId::Fx, "FX_EXECUTABLE"),
            (HarnessId::Hermes, "HERMES_EXECUTABLE"),
            (HarnessId::Devin, "DEVIN_EXECUTABLE"),
            (HarnessId::Grok, "GROK_EXECUTABLE"),
            (HarnessId::Muse, "MUSE_EXECUTABLE"),
            (HarnessId::Opencode, "OPENCODE_EXECUTABLE"),
        ] {
            assert_eq!(executable_override_name(id), Some(name), "{id:?}");
        }
        for id in HarnessId::ALL {
            assert_eq!(
                executable_override_name(id).is_some(),
                agent_launch::fields(id).contains(&Field::Binary),
                "{id:?}"
            );
        }
    }
}
