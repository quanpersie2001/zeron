use std::collections::{BTreeMap, HashSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use zeron_harness::agent_launch::{self, AgentLaunch, Field, LaunchError, OptionKind, TextRule};
use zeron_proto::HarnessId;

use super::{LaunchPatch, LaunchStore, StoredLaunch, StoredVar, apply_patch, env_key, lock};

pub struct AgentLaunches {
    // Keep persistence and publication in the same critical section. Binary
    // version probes run outside it, since they may take seconds.
    store: Mutex<LaunchStore>,
}

impl AgentLaunches {
    pub fn open(device_root: &Path) -> Self {
        let store = LaunchStore::open(device_root);
        for (key, stored) in &store.agents {
            if let Some(id) = HarnessId::from_slug(key)
                && agent_launch::supports(id)
                && !stored.is_empty()
            {
                agent_launch::set(id, table_launch(id, stored, true));
            }
        }
        Self {
            store: Mutex::new(store),
        }
    }

    // The CLI only needs launch fields, not Settings diagnostics or a binary version probe.
    pub(crate) fn provider_row(&self, id: HarnessId, found: Option<PathBuf>, show: bool) -> serde_json::Value {
        let stored = self.stored(id);
        let binary = stored.binary
            .map(PathBuf::from)
            .or_else(|| resolve(id, &agent_launch::get(id), found).map(|r| r.path));
        let mut row = serde_json::json!({
            "provider": id,
            "binary": binary,
            "args": stored.args.unwrap_or_default(),
            "configDir": agent_launch::config_dir_variable(id).and_then(|_| stored.options.get(agent_launch::CONFIG_DIR.key)),
            "variableCount": stored.env.len(),
        });
        if show {
            row["env"] = serde_json::json!(view_env(id, stored.env));
        }
        row
    }

    pub fn view(&self, id: HarnessId, found: Option<PathBuf>) -> LaunchView {
        let stored = self.stored(id);
        let mut resolved = resolve(id, &agent_launch::get(id), found);
        let problem = custom_problem(&stored, resolved.as_ref());
        let args_problem = stored
            .args
            .as_deref()
            .and_then(|args| agent_launch::check_args(id, args).err());
        let env = view_env(id, stored.env);
        let options = view_options(id, &stored.options);
        if problem.is_none()
            && let Some(resolved) = &mut resolved
        {
            resolved.version = zeron_harness::binary_version_for(id, &resolved.path);
        }
        LaunchView {
            settings_problem: self.settings_problem(),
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
        }
    }

    fn settings_problem(&self) -> Option<crate::settings_file::Problem> {
        let path = lock(&self.store).path.clone();
        crate::settings_file::problem(&path).or_else(|| {
            crate::settings_file::problem(&path.with_file_name(crate::agent_models::FILE_NAME))
        })
    }

    pub fn stored(&self, id: HarnessId) -> StoredLaunch {
        lock(&self.store).get(id)
    }

    pub fn forget(&self, id: HarnessId) -> std::io::Result<()> {
        let mut store = lock(&self.store);
        if store.agents.contains_key(id.as_str()) {
            store.save(id, StoredLaunch::default())?;
        }
        agent_launch::set(id, AgentLaunch::default());
        Ok(())
    }

    pub fn set(&self, id: HarnessId, patch: &LaunchPatch) -> Result<Vec<Warning>, Vec<FieldError>> {
        let fields = agent_launch::fields(id);
        if fields.is_empty() {
            return Err(vec![FieldError::new("agent", "unsupported")]);
        }
        let errors = unsupported_fields(fields, patch);
        if !errors.is_empty() {
            return Err(errors);
        }
        let options = check_options(id, patch)?;
        let config_dir = options
            .get(agent_launch::CONFIG_DIR.key)
            .and_then(serde_json::Value::as_str)
            .map(PathBuf::from);
        let mut store = lock(&self.store);
        if let Some(agent) = id.registry()
            && zeron_harness::acp_registry::record(agent).is_none()
        {
            return Err(vec![FieldError::new("agent", "not_added")]);
        }
        let next = apply_patch(store.get(id), patch, options).map_err(|error| vec![error])?;
        let errors = check_launch(id, &next, patch);
        if !errors.is_empty() {
            return Err(errors);
        }
        if let Some(dir) = config_dir {
            ensure_config_dir(&dir)
                .map_err(|code| vec![FieldError::new(agent_launch::CONFIG_DIR.key, code)])?;
        }
        let launch = table_launch(id, &next, false);
        store.save(id, next).map_err(|error| {
            vec![FieldError {
                detail: Some(error.to_string()),
                ..FieldError::new("file", "couldnt_save")
            }]
        })?;
        let probe = launch
            .binary
            .as_ref()
            .filter(|_| patch.binary.is_some())
            .cloned();
        agent_launch::set(id, launch);
        drop(store);
        if let Some(binary) = probe
            && zeron_harness::binary_version_for(id, &binary).is_none()
        {
            return Ok(vec![Warning {
                field: "binary",
                code: "version_unknown",
            }]);
        }
        Ok(vec![])
    }
}

fn resolve(id: HarnessId, launch: &AgentLaunch, found: Option<PathBuf>) -> Option<ResolvedLaunch> {
    let (path, source) = if let Some(path) = launch.binary.clone() {
        (path, LaunchSource::Custom)
    } else if let Some(path) = agent_launch::executable_override(id) {
        (path, LaunchSource::Environment)
    } else {
        (found.filter(|_| agent_launch::fields(id).contains(&Field::Binary))?, LaunchSource::Found)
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
    patch: &LaunchPatch,
) -> Result<BTreeMap<String, serde_json::Value>, Vec<FieldError>> {
    let mut checked = BTreeMap::new();
    let mut errors = Vec::new();
    for (key, value) in patch.options.iter().flatten() {
        let Some(option) = agent_launch::option_field(id, key) else {
            errors.push(FieldError::new(
                key.chars().take(64).collect::<String>(),
                "unsupported",
            ));
            continue;
        };
        if value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty()) {
            checked.insert(key.clone(), serde_json::Value::Null);
            continue;
        }
        match option.normalize(value) {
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

fn ensure_config_dir(dir: &Path) -> Result<(), &'static str> {
    let failure = |err: io::Error| match err.kind() {
        ErrorKind::PermissionDenied => "dir_permission_denied",
        ErrorKind::NotADirectory => "parent_not_dir",
        _ => "dir_create_failed",
    };
    match dir.metadata() {
        Ok(meta) => return meta.is_dir().then_some(()).ok_or("not_a_dir"),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(failure(err)),
    }
    if dir
        .components()
        .any(|part| part == std::path::Component::ParentDir)
    {
        return Err("dir_traversal");
    }

    // Stop at the first existing entry, including a dangling symlink. Only
    // create the missing suffix, never change permissions on an existing root.
    let mut missing = Vec::new();
    let mut parent = dir.components().as_path();
    while let Err(err) = parent.symlink_metadata() {
        if err.kind() != ErrorKind::NotFound {
            return Err(failure(err));
        }
        missing.push(parent);
        parent = parent.parent().ok_or("dir_create_failed")?;
    }
    parent.read_dir().map_err(|err| match err.kind() {
        ErrorKind::NotFound => "dir_broken_link",
        ErrorKind::NotADirectory => "parent_not_dir",
        _ => "dir_parent_unreadable",
    })?;
    for path in missing.into_iter().rev() {
        create_private_dir(path).map_err(failure)?;
    }
    dir.is_dir().then_some(()).ok_or("dir_create_failed")
}

#[cfg(not(windows))]
fn create_private_dir(path: &Path) -> io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

#[cfg(windows)]
fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;

    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut attrs = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // Protected DACL: only the owner gets full access, inherited by children.
    // Both strings are NUL-terminated and the descriptor lives through creation.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            windows_sys::core::w!("D:P(A;OICI;FA;;;OW)"),
            SDDL_REVISION_1,
            &mut attrs.lpSecurityDescriptor,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let created = CreateDirectoryW(path.as_ptr(), &attrs);
        let error = (created == 0).then(io::Error::last_os_error);
        LocalFree(attrs.lpSecurityDescriptor);
        error.map_or(Ok(()), Err)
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
            let name = Some(var.name.as_str());
            if let Err(error) = agent_launch::check_env_name(id, &var.name) {
                errors.push(launch_error("env", name, error));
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
        if !seen.insert(env_key(&var.name)) {
            errors.push(FieldError::env(&var.name, "duplicate"));
        }
    }
    errors
}

fn stored_env_problem(
    id: HarnessId,
    var: &StoredVar,
    seen: &mut HashSet<String>,
) -> Option<&'static str> {
    if let Err(error) = agent_launch::check_env_name(id, &var.name) {
        return Some(error.code);
    }
    if let Err(error) = agent_launch::check_env_value(&var.value) {
        return Some(error.code);
    }
    if seen.len() >= 64 {
        return Some("too_many");
    }
    if !seen.insert(env_key(&var.name).into_owned()) {
        return Some("duplicate");
    }
    None
}

fn view_env(id: HarnessId, env: Vec<StoredVar>) -> Vec<LaunchEnvVar> {
    let mut seen = HashSet::new();
    env.into_iter()
        .map(|var| {
            let problem = stored_env_problem(id, &var, &mut seen);
            LaunchEnvVar {
                name: var.name,
                secret: var.secret,
                value: (!var.secret).then_some(var.value),
                problem,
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
                OptionKind::Text(TextRule::WholeNumber { min, max }) => {
                    (None, Some(min), Some(max))
                }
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
    let fields = agent_launch::fields(id);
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
        let Some(option) = agent_launch::option_field(id, key) else {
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
        if let Some(code) = stored_env_problem(id, var, &mut seen) {
            log_left_out(log, id, "env", code);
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

fn launch_error(field: &'static str, name: Option<&str>, error: LaunchError) -> FieldError {
    FieldError {
        field: field.into(),
        name: name.map(agent_launch::name_for_error),
        code: error.code,
        detail: if field == "env" {
            error
                .detail
                .map(|detail| agent_launch::name_for_error(&detail))
        } else {
            error.detail
        },
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LaunchView {
    #[serde(skip_serializing_if = "Option::is_none")]
    settings_problem: Option<crate::settings_file::Problem>,
    supported: bool,
    fields: Vec<&'static str>,
    binary: Option<String>,
    args: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    args_problem: Option<LaunchError>,
    env: Vec<LaunchEnvVar>,
    options: Vec<LaunchOption>,
    resolved: Option<ResolvedLaunch>,
    problem: Option<String>,
}

#[derive(Clone, Serialize, PartialEq)]
struct LaunchEnvVar {
    name: String,
    secret: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<&'static str>,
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
            option
                .problem
                .get_or_insert_with(|| "not_offered".to_string());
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
    code: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

impl FieldError {
    pub fn code(&self) -> &str {
        self.code
    }

    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    pub(super) fn env(name: &str, code: &'static str) -> Self {
        Self {
            name: Some(agent_launch::name_for_error(name)),
            ..Self::new("env", code)
        }
    }

    pub(crate) fn new(field: impl Into<String>, code: &'static str) -> Self {
        Self {
            field: field.into(),
            name: None,
            code,
            detail: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    field: &'static str,
    code: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_launch::{
        FILE_NAME, test_table_with_env,
        tests::{file_json, logged, patch, write_launch_file},
    };
    use serde_json::json;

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

    fn codes(errors: &[FieldError]) -> Vec<(&str, Option<&str>, &str)> {
        errors
            .iter()
            .map(|error| (error.field.as_str(), error.name(), error.code()))
            .collect()
    }

    #[test]
    fn a_good_set_is_on_disk_and_in_the_table_and_the_view_hides_secrets() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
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
        assert_eq!(
            stored["env"][1],
            json!({"name": "TOKEN", "value": secret, "secret": true})
        );

        let view = service.view(HarnessId::Pi, None);
        let view_json = serde_json::to_value(&view).unwrap();
        assert_eq!(view_json["supported"], json!(true));
        assert_eq!(
            view_json["fields"],
            json!(["binary", "args", "env", "config_dir"])
        );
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
    fn open_publishes_and_an_old_refused_arg_stays_on_disk_without_blocking_env() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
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
    fn an_env_edit_keeps_a_missing_binary_in_the_table() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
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

    #[cfg(unix)]
    #[test]
    fn the_view_does_not_run_a_custom_binary_rejected_as_a_lazy_installer() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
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

    #[test]
    fn cursor_and_antigravity_take_env_only_and_refuse_names_zeron_sets() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        for id in [HarnessId::Cursor, HarnessId::Antigravity] {
            service
                .set(
                    id,
                    &patch(json!({"env": {"put": [
                        {"name": "HTTPS_PROXY", "value": "http://proxy.test", "secret": false}
                    ]}})),
                )
                .unwrap();
            assert_eq!(
                agent_launch::get(id)
                    .env
                    .get("HTTPS_PROXY")
                    .map(String::as_str),
                Some("http://proxy.test"),
                "{id:?}"
            );
            let errors = service
                .set(
                    id,
                    &patch(json!({"binary": "/bin/sh", "args": "--verbose"})),
                )
                .unwrap_err();
            assert_eq!(
                codes(&errors),
                vec![
                    ("binary", None, "unsupported"),
                    ("args", None, "unsupported"),
                ],
                "{id:?}"
            );
        }
        for (id, name, code) in [
            (HarnessId::Cursor, "CURSOR_API_KEY", "use_sign_in"),
            (
                HarnessId::Cursor,
                "CURSOR_SDK_SHIM_EXECUTABLE",
                "reserved_name",
            ),
            (HarnessId::Antigravity, "GEMINI_HOME", "reserved_name"),
            (HarnessId::Antigravity, "CLOUD_CODE_URL", "reserved_name"),
        ] {
            let errors = service
                .set(
                    id,
                    &patch(json!({"env": {"put": [
                        {"name": name, "value": "x", "secret": false}
                    ]}})),
                )
                .unwrap_err();
            assert_eq!(
                codes(&errors),
                vec![("env", Some(name), code)],
                "{id:?} {name}"
            );
        }
    }

    #[test]
    fn an_option_is_set_by_key_viewed_published_and_cleared_with_null() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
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
            .set(
                id,
                &patch(json!({"options": {"auto_compact_window": " 0300000 "}})),
            )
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
            .set(
                id,
                &patch(json!({"options": {"auto_compact_window": null}})),
            )
            .unwrap();
        assert!(agent_launch::get(id).is_empty());
        assert!(
            !file_json(tmp.path())["agents"]
                .as_object()
                .unwrap()
                .contains_key("claude-code")
        );
    }

    fn config_patch(value: serde_json::Value) -> LaunchPatch {
        patch(json!({"options": {"config_dir": value}}))
    }

    #[test]
    fn explicit_config_saves_create_empty_private_directories_for_all_seven_agents() {
        use HarnessId::*;
        let tmp = tempfile::tempdir().unwrap();
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let _test = test_table_with_env(home, Some(tmp.path()));
        let service = AgentLaunches::open(tmp.path());
        for id in [ClaudeCode, Codex, Grok, Hermes, Pi, Opencode, Muse] {
            let name = id.as_str();
            let root = tmp.path().join(name);
            let dir = root.join("config");
            service
                .set(id, &config_patch(json!(format!("  ~/{name}/config  "))))
                .unwrap();
            assert_eq!(dir.read_dir().unwrap().count(), 0);
            #[cfg(unix)]
            for path in [&root, &dir] {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o700);
            }
            assert_eq!(
                file_json(tmp.path())["agents"][name]["options"],
                json!({"config_dir": dir})
            );
            assert_eq!(agent_launch::config_dir(id).as_ref(), Some(&dir));
            let view = serde_json::to_value(service.view(id, None)).unwrap();
            assert_eq!(
                view["options"][0],
                json!({"key": "config_dir", "kind": "text", "value": dir})
            );

            std::fs::remove_dir(&dir).unwrap();
            assert_eq!(
                service.view(id, None).options[0].problem.as_deref(),
                Some("dir_not_found")
            );
            service.set(id, &patch(json!({"args": null}))).unwrap();
            assert_eq!(agent_launch::get(id).config_dir().as_ref(), Some(&dir));
            assert!(!dir.exists());
            service.set(id, &config_patch(json!("  "))).unwrap();
            assert!(agent_launch::get(id).is_empty());
            assert!(!dir.exists());
        }
    }

    #[cfg(unix)]
    #[test]
    fn config_saves_preserve_existing_modes_and_refuse_broken_links_and_inaccessible_parents() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let _test = test_table_with_env("PI_EXECUTABLE", None);
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let root = tmp.path().join("xdg");
        std::fs::create_dir(&root).unwrap();
        let mode =
            |bits| std::fs::set_permissions(&root, std::fs::Permissions::from_mode(bits)).unwrap();
        mode(0o755);
        let id = HarnessId::Opencode;
        for path in [&root, &root.join("nested")] {
            service.set(id, &config_patch(json!(path))).unwrap();
            assert_eq!(root.metadata().unwrap().permissions().mode() & 0o777, 0o755);
        }

        let refused = |path: &Path, code| {
            let errors = service.set(id, &config_patch(json!(path))).unwrap_err();
            assert_eq!(codes(&errors), vec![("config_dir", None, code)]);
        };
        let link = tmp.path().join("dangling");
        symlink(tmp.path().join("missing"), &link).unwrap();
        refused(&link, "dir_broken_link");
        refused(&link.join("child"), "dir_broken_link");
        assert!(link.is_symlink() && !link.exists());
        if unsafe { libc::geteuid() } != 0 {
            mode(0o300);
            refused(&root.join("child"), "dir_parent_unreadable");
            mode(0o500);
            refused(&root.join("child"), "dir_permission_denied");
            mode(0o755);
            assert!(!root.join("child").exists());
        }
    }

    #[test]
    fn a_failed_settings_write_leaves_the_empty_directory_but_does_not_publish() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        std::fs::create_dir(tmp.path().join(FILE_NAME)).unwrap();
        let dir = tmp.path().join("config");
        let errors = service
            .set(HarnessId::Pi, &config_patch(json!(dir)))
            .unwrap_err();
        assert_eq!(codes(&errors), vec![("file", None, "couldnt_save")]);
        assert_eq!(dir.read_dir().unwrap().count(), 0);
        assert!(service.stored(HarnessId::Pi).is_empty());
        assert!(agent_launch::get(HarnessId::Pi).is_empty());
    }

    #[test]
    fn invalid_config_paths_are_refused_and_a_missing_saved_path_is_reported_on_load() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let dir = tmp.path().join("codex-home");
        let file = tmp.path().join("file");
        std::fs::write(&file, "").unwrap();
        for (value, code) in [
            (json!("codex-home"), "not_absolute_dir"),
            (json!(file), "not_a_dir"),
            (json!(file.join("child")), "parent_not_dir"),
            (json!(dir.join("../other")), "dir_traversal"),
        ] {
            let errors = service
                .set(HarnessId::Codex, &config_patch(value))
                .unwrap_err();
            assert_eq!(codes(&errors), vec![("config_dir", None, code)]);
        }
        assert!(!dir.exists());
        assert!(agent_launch::get(HarnessId::Codex).is_empty());
        service
            .set(HarnessId::Codex, &config_patch(json!(dir)))
            .unwrap();
        std::fs::remove_dir(&dir).unwrap();
        let (reopened, log) = logged(|| AgentLaunches::open(tmp.path()));
        assert!(
            log.contains("config_dir") && log.contains("dir_not_found"),
            "{log}"
        );
        assert_eq!(
            agent_launch::get(HarnessId::Codex).config_dir(),
            Some(dir.clone())
        );
        let view = serde_json::to_value(reopened.view(HarnessId::Codex, None)).unwrap();
        assert_eq!(view["options"][0]["problem"], json!("dir_not_found"));
        assert_eq!(
            agent_launch::get(HarnessId::Codex).config_dir_problem(),
            None
        );

        std::fs::write(&dir, "").unwrap();
        let reopened = AgentLaunches::open(tmp.path());
        assert_eq!(
            agent_launch::get(HarnessId::Codex).config_dir(),
            Some(dir.clone())
        );
        assert_eq!(
            agent_launch::get(HarnessId::Codex).config_dir_problem(),
            Some("not_a_dir")
        );
        assert_eq!(
            agent_launch::config_dir(HarnessId::Codex),
            Some(dir.clone())
        );
        let view = serde_json::to_value(reopened.view(HarnessId::Codex, None)).unwrap();
        assert_eq!(view["options"][0]["problem"], json!("not_a_dir"));
        std::fs::remove_file(&dir).unwrap();

        reopened
            .set(HarnessId::Codex, &config_patch(json!(null)))
            .unwrap();
        assert!(agent_launch::get(HarnessId::Codex).is_empty());
        assert!(!dir.exists());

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
    fn several_errors_are_collected_and_nothing_is_saved_or_published() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let secret = "bad-secret-value\0with-nul";
        let errors = service
            .set(
                HarnessId::Pi,
                &patch(json!({
                    "options": {"config_dir": tmp.path().join("not-created")},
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
                ("binary", None, "not_absolute"),
                ("args", None, "reserved_flag"),
                ("env", Some("1BAD"), "bad_name"),
                ("env", Some("PATH"), "reserved_name"),
                ("env", Some("TOKEN"), "bad_value")
            ]
        );
        assert!(!tmp.path().join(FILE_NAME).exists());
        assert!(!tmp.path().join("not-created").exists());
        assert!(agent_launch::get(HarnessId::Pi).is_empty());
        let serialized = serde_json::to_string(&errors).unwrap();
        assert!(!serialized.contains("bad-secret-value"), "{serialized}");
        let debug = format!("{errors:?}");
        assert!(!debug.contains("bad-secret-value"), "{debug}");
    }

    #[test]
    fn refused_edits_leave_the_saved_and_published_launch_unchanged() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
        let tmp = tempfile::tempdir().unwrap();
        let service = AgentLaunches::open(tmp.path());
        let id = HarnessId::Pi;
        service
            .set(
                id,
                &patch(json!({"env": {"put": [
                    {"name": "TOKEN", "value": "current", "secret": true}
                ]}})),
            )
            .unwrap();
        let before = service.stored(id);
        let published = agent_launch::get(id);
        let disk = file_json(tmp.path());
        for (edit, code) in [
            (json!({"binary": "relative"}), "not_absolute"),
            (json!({"env":{"remove":["gone"]}}), "changed"),
            (
                json!({"env":{"put":[{"name":"TOKEN","was":"gone","secret":true}]}}),
                "changed",
            ),
            (
                json!({"env":{"put":[{"name":"TOKEN","add":true,"value":"stale","secret":true}]}}),
                "duplicate",
            ),
        ] {
            let errors = service.set(id, &patch(edit)).unwrap_err();
            assert_eq!(errors[0].code(), code);
            assert_eq!(service.stored(id), before);
            assert_eq!(agent_launch::get(id), published);
            assert_eq!(file_json(tmp.path()), disk);
        }
        service
            .set(id, &patch(json!({"env":{"remove":["TOKEN"]}})))
            .unwrap();
        assert!(agent_launch::get(id).is_empty());
    }

    #[test]
    fn env_error_replies_cut_assignment_values_and_long_names() {
        let _test = test_table_with_env("PI_EXECUTABLE", None);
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
        let error = launch_error("env", Some(&long), LaunchError::about("bad_name", &long));
        let expected = format!("{}!", "A".repeat(39));
        assert_eq!(error.name.as_deref(), Some(expected.as_str()));
        assert_eq!(error.detail.as_deref(), Some(expected.as_str()));
    }

    #[cfg(unix)]
    #[test]
    fn a_slow_version_probe_does_not_block_another_agents_set() {
        use std::time::{Duration, Instant};

        let _test = test_table_with_env("PI_EXECUTABLE", None);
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
        let _test = test_table_with_env("PI_EXECUTABLE", None);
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
}
