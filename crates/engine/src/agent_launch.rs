use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use zeron_proto::HarnessId;

mod service;

pub use service::{AgentLaunches, FieldError, LaunchView, Warning};

const FILE_NAME: &str = "agent-launch.json";
const VERSION: u32 = 2;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct StoredLaunch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<StoredVar>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, serde_json::Value>,
}

impl StoredLaunch {
    fn is_empty(&self) -> bool {
        self.binary.is_none()
            && self.args.is_none()
            && self.env.is_empty()
            && self.options.is_empty()
    }
}

impl std::fmt::Debug for StoredLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredLaunch")
            .field("binary", &self.binary.as_ref().map(|_| "<set>"))
            .field("args", &self.args.as_ref().map(|_| "<set>"))
            .field(
                "env",
                &self
                    .env
                    .iter()
                    .map(|var| var.name.as_str())
                    .collect::<Vec<_>>(),
            )
            .field("options", &self.options)
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredVar {
    pub name: String,
    #[serde(default)]
    pub value: String,
    /// A secret value is never sent back to the UI or logged.
    #[serde(default = "default_secret")]
    pub secret: bool,
}

fn default_secret() -> bool {
    true
}

impl std::fmt::Debug for StoredVar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredVar")
            .field("name", &self.name)
            .field("secret", &self.secret)
            .finish()
    }
}

fn absent_null_or_string<'de, D>(deserializer: D) -> Result<Option<Option<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::Null => Ok(Some(None)),
        serde_json::Value::String(value) => Ok(Some(Some(value))),
        _ => Err(serde::de::Error::custom("expected a string or null")),
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchPatch {
    #[serde(default, deserialize_with = "absent_null_or_string")]
    pub binary: Option<Option<String>>,
    #[serde(default, deserialize_with = "absent_null_or_string")]
    pub args: Option<Option<String>>,
    #[serde(default)]
    pub env: Option<EnvPatch>,
    #[serde(default)]
    pub options: Option<BTreeMap<String, serde_json::Value>>,
}

impl LaunchPatch {
    fn only_removes_env(&self) -> bool {
        self.binary.is_none()
            && self.args.is_none()
            && self.options.is_none()
            && self
                .env
                .as_ref()
                .is_some_and(|env| env.put.is_empty() && !env.remove.is_empty())
    }
}

impl std::fmt::Debug for LaunchPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LaunchPatch")
            .field(
                "binary",
                &self
                    .binary
                    .as_ref()
                    .map(|value| value.as_ref().map(|_| "<set>")),
            )
            .field(
                "args",
                &self
                    .args
                    .as_ref()
                    .map(|value| value.as_ref().map(|_| "<set>")),
            )
            .field("env", &self.env)
            .field("options", &self.options)
            .finish()
    }
}

#[derive(Clone, Deserialize)]
pub struct EnvPatch {
    #[serde(default)]
    pub put: Vec<VarPatch>,
    #[serde(default)]
    pub remove: Vec<String>,
}

impl std::fmt::Debug for EnvPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnvPatch")
            .field("put", &self.put)
            .field("remove", &self.remove)
            .finish()
    }
}

#[derive(Clone, Deserialize)]
pub struct VarPatch {
    pub name: String,
    #[serde(default)]
    pub was: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    pub secret: bool,
    #[serde(default)]
    pub add: bool,
}

impl std::fmt::Debug for VarPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VarPatch")
            .field("name", &self.name)
            .field("was", &self.was)
            .field("value", &self.value.as_ref().map(|_| "<set>"))
            .field("secret", &self.secret)
            .field("add", &self.add)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PatchError {
    #[error("a value is needed for {0}")]
    ValueNeeded(String),
    #[error("duplicate environment variable {0}")]
    Duplicate(String),
    #[error("environment variable {0} changed elsewhere")]
    Changed(String),
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError<E> {
    #[error(transparent)]
    Patch(#[from] PatchError),
    #[error("the launch settings check failed")]
    Check(E),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Default, Serialize, Deserialize)]
struct LaunchFile {
    version: u32,
    #[serde(default)]
    agents: BTreeMap<String, StoredLaunch>,
}

fn parse_launch_file(bytes: &[u8]) -> Option<LaunchFile> {
    let file: LaunchFile = serde_json::from_slice(bytes).ok()?;
    (file.version <= VERSION).then_some(file)
}

pub struct LaunchStore {
    path: PathBuf,
    agents: Mutex<BTreeMap<String, StoredLaunch>>,
}

impl LaunchStore {
    pub fn open(device_root: &Path) -> LaunchStore {
        let path = device_root.join(FILE_NAME);
        let agents = crate::settings_file::load(&path, parse_launch_file).agents;
        LaunchStore {
            path,
            agents: Mutex::new(agents),
        }
    }

    pub fn get(&self, id: HarnessId) -> StoredLaunch {
        lock(&self.agents)
            .get(id.as_str())
            .cloned()
            .unwrap_or_default()
    }

    pub fn ids(&self) -> Vec<HarnessId> {
        lock(&self.agents)
            .keys()
            .filter_map(|key| HarnessId::from_slug(key))
            .collect()
    }

    pub fn update<E>(
        &self,
        id: HarnessId,
        patch: &LaunchPatch,
        check: impl FnOnce(&mut StoredLaunch) -> Result<(), E>,
    ) -> Result<(), UpdateError<E>> {
        let mut agents = lock(&self.agents);
        let current = agents.get(id.as_str()).cloned().unwrap_or_default();
        let mut next = apply_patch(current, patch).map_err(UpdateError::Patch)?;
        check(&mut next).map_err(UpdateError::Check)?;
        let mut changed = agents.clone();
        if next.is_empty() {
            changed.remove(id.as_str());
        } else {
            changed.insert(id.as_str().to_string(), next);
        }
        self.write(&mut agents, changed)?;
        Ok(())
    }

    pub fn remove(&self, id: HarnessId) -> std::io::Result<()> {
        let mut agents = lock(&self.agents);
        let mut changed = agents.clone();
        if changed.remove(id.as_str()).is_none() {
            return Ok(());
        }
        self.write(&mut agents, changed)
    }

    /// Memory changes only once the file has.
    fn write(
        &self,
        agents: &mut BTreeMap<String, StoredLaunch>,
        changed: BTreeMap<String, StoredLaunch>,
    ) -> std::io::Result<()> {
        let file = LaunchFile {
            version: VERSION,
            agents: changed,
        };
        crate::settings_file::save(&self.path, &file)?;
        *agents = file.agents;
        Ok(())
    }
}

fn same_name(left: &str, right: &str) -> bool {
    #[cfg(windows)]
    {
        left.to_lowercase() == right.to_lowercase()
    }
    #[cfg(not(windows))]
    {
        left == right
    }
}

fn apply_patch(mut launch: StoredLaunch, patch: &LaunchPatch) -> Result<StoredLaunch, PatchError> {
    apply_text(&mut launch.binary, &patch.binary);
    apply_text(&mut launch.args, &patch.args);
    for (key, value) in patch.options.iter().flatten() {
        if value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty()) {
            launch.options.remove(key);
        } else {
            launch.options.insert(key.clone(), value.clone());
        }
    }
    if let Some(env_patch) = &patch.env {
        for name in &env_patch.remove {
            let before = launch.env.len();
            launch.env.retain(|var| !same_name(&var.name, name));
            if launch.env.len() == before {
                return Err(PatchError::Changed(name.clone()));
            }
        }
        if patch.only_removes_env() {
            return Ok(launch);
        }
        for var_patch in &env_patch.put {
            apply_var(&mut launch.env, var_patch)?;
        }
        for (index, var) in launch.env.iter().enumerate() {
            if launch.env[..index]
                .iter()
                .any(|prior| prior.name == var.name)
            {
                return Err(PatchError::Duplicate(var.name.clone()));
            }
        }
    }
    Ok(launch)
}

fn apply_text(current: &mut Option<String>, patch: &Option<Option<String>>) {
    let Some(value) = patch else { return };
    match value {
        Some(value) if !value.trim().is_empty() => *current = Some(value.clone()),
        _ => *current = None,
    }
}

fn apply_var(env: &mut Vec<StoredVar>, patch: &VarPatch) -> Result<(), PatchError> {
    let position = if let Some(was) = &patch.was {
        let Some(position) = env.iter().position(|var| same_name(&var.name, was)) else {
            return Err(PatchError::Changed(patch.name.clone()));
        };
        if !same_name(was, &patch.name)
            && env
                .iter()
                .any(|var| same_name(&var.name, &patch.name))
        {
            return Err(PatchError::Duplicate(patch.name.clone()));
        }
        Some(position)
    } else if patch.add {
        if env.iter().any(|var| same_name(&var.name, &patch.name)) {
            return Err(PatchError::Duplicate(patch.name.clone()));
        }
        None
    } else {
        env.iter().position(|var| same_name(&var.name, &patch.name))
    };
    if let Some(position) = position {
        let mut var = env[position].clone();
        if let Some(value) = &patch.value {
            var.value = value.clone();
        } else if var.secret && !patch.secret {
            // Unmasking would show the stored value.
            return Err(PatchError::ValueNeeded(patch.name.clone()));
        }
        var.name = patch.name.clone();
        var.secret = patch.secret;
        if let Some(was) = &patch.was {
            env.retain(|row| !same_name(&row.name, was));
            env.insert(position, var);
        } else {
            env[position] = var;
        }
    } else {
        let Some(value) = patch.value.clone() else {
            return Err(PatchError::ValueNeeded(patch.name.clone()));
        };
        env.push(StoredVar {
            name: patch.name.clone(),
            value,
            secret: patch.secret,
        });
    }
    Ok(())
}

#[cfg(test)]
pub(crate) struct TestTable {
    _guard: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
pub(crate) fn test_table() -> TestTable {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|error| error.into_inner());
    clear_table();
    TestTable { _guard: guard }
}

#[cfg(test)]
fn clear_table() {
    for id in HarnessId::ALL {
        if zeron_harness::agent_launch::supports(id) {
            zeron_harness::agent_launch::set(id, Default::default());
        }
    }
}

#[cfg(test)]
impl Drop for TestTable {
    fn drop(&mut self) {
        clear_table();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn var(name: &str, value: &str, secret: bool) -> StoredVar {
        StoredVar {
            name: name.into(),
            value: value.into(),
            secret,
        }
    }

    fn launch(binary: Option<&str>, args: Option<&str>, env: Vec<StoredVar>) -> StoredLaunch {
        StoredLaunch {
            binary: binary.map(str::to_string),
            args: args.map(str::to_string),
            env,
            options: BTreeMap::new(),
        }
    }

    fn patch(value: serde_json::Value) -> LaunchPatch {
        serde_json::from_value(value).unwrap()
    }

    fn update(store: &LaunchStore, id: HarnessId, value: serde_json::Value) {
        let change = patch(value);
        store
            .update(id, &change, |_| Ok::<(), &'static str>(()))
            .unwrap();
    }

    fn file_json(root: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(root.join(FILE_NAME)).unwrap()).unwrap()
    }

    fn write_launch_file(root: &Path, value: serde_json::Value) {
        let mut bytes = serde_json::to_vec_pretty(&value).unwrap();
        bytes.push(b'\n');
        std::fs::write(root.join(FILE_NAME), bytes).unwrap();
    }

    pub(super) fn logged<T>(run: impl FnOnce() -> T) -> (T, String) {
        #[derive(Clone, Default)]
        struct Sink(std::sync::Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Sink {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                lock(&self.0).extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sink = Sink::default();
        let writer = sink.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        let guard = tracing::subscriber::set_default(subscriber);
        let out = run();
        drop(guard);
        let text = String::from_utf8_lossy(&lock(&sink.0)).into_owned();
        (out, text)
    }

    #[test]
    fn round_trip_and_empty_agents_are_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let id = HarnessId::ClaudeCode;
        let stored = launch(
            Some("~/bin/claude"),
            Some("--chrome"),
            vec![var("A", "1", false), var("TOKEN", "secret", true)],
        );
        let store = LaunchStore::open(tmp.path());
        update(
            &store,
            id,
            json!({
                "binary": "~/bin/claude",
                "args": "--chrome",
                "env": {"put": [
                    {"name": "A", "value": "1", "secret": false},
                    {"name": "TOKEN", "value": "secret", "secret": true}
                ]}
            }),
        );
        let reloaded = LaunchStore::open(tmp.path());
        assert_eq!(reloaded.get(id), stored);
        assert_eq!(reloaded.get(HarnessId::Codex), StoredLaunch::default());
        update(
            &reloaded,
            id,
            json!({"binary": null, "args": null, "env": {"remove": ["A", "TOKEN"]}}),
        );
        assert!(
            !file_json(tmp.path())["agents"]
                .as_object()
                .unwrap()
                .contains_key("claude-code")
        );
    }

    #[cfg(unix)]
    #[test]
    fn written_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        update(&store, HarnessId::Codex, json!({"args": "--x"}));
        let mode = std::fs::metadata(tmp.path().join(FILE_NAME))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_damaged_or_newer_file_is_kept_as_bad_and_the_store_starts_empty() {
        for text in ["not json", r#"{"version": 99, "agents": {"pi": {"args": "-x"}}}"#] {
            let tmp = tempfile::tempdir().unwrap();
            std::fs::write(tmp.path().join(FILE_NAME), text).unwrap();
            let store = LaunchStore::open(tmp.path());
            assert!(store.ids().is_empty());
            let bad = tmp.path().join(format!("{FILE_NAME}.bad"));
            assert_eq!(std::fs::read_to_string(bad).unwrap(), text);
            update(&store, HarnessId::Pi, json!({"args": "--new"}));
            assert_eq!(file_json(tmp.path())["agents"]["pi"]["args"], json!("--new"));
        }
    }

    #[test]
    fn a_set_aside_settings_file_is_named_in_the_view() {
        let tmp = tempfile::tempdir().unwrap();
        let notice = |launches: &AgentLaunches| {
            serde_json::to_value(launches.view(HarnessId::ClaudeCode, None)).unwrap()
                ["settingsProblem"]
                .clone()
        };
        assert_eq!(notice(&AgentLaunches::open(tmp.path())), json!(null));
        std::fs::write(tmp.path().join(FILE_NAME), "not json").unwrap();
        let bad = tmp.path().join(format!("{FILE_NAME}.bad"));
        assert_eq!(
            notice(&AgentLaunches::open(tmp.path())),
            json!({"kind": "set_aside", "path": bad})
        );
    }

    #[test]
    fn absent_null_string_and_blank_text_patch_fields_are_distinct() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        update(
            &store,
            id,
            json!({"binary": "/bin/old", "args": "--old"}),
        );

        update(&store, id, json!({}));
        assert_eq!(store.get(id).binary.as_deref(), Some("/bin/old"));
        assert_eq!(store.get(id).args.as_deref(), Some("--old"));

        update(&store, id, json!({"binary": null, "args": null}));
        assert_eq!(store.get(id).binary, None);
        assert_eq!(store.get(id).args, None);

        update(
            &store,
            id,
            json!({"binary": " /bin/new ", "args": " --new "}),
        );
        assert_eq!(store.get(id).binary.as_deref(), Some(" /bin/new "));
        assert_eq!(store.get(id).args.as_deref(), Some(" --new "));

        update(&store, id, json!({"binary": " \t", "args": ""}));
        assert_eq!(store.get(id).binary, None);
        assert_eq!(store.get(id).args, None);
    }

    #[test]
    fn options_are_patched_by_key_and_blank_or_null_removes_one() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        update(&store, id, json!({"options": {"a": "1", "b": true}}));
        update(&store, id, json!({"options": {"a": "2"}}));
        assert_eq!(
            LaunchStore::open(tmp.path()).get(id).options,
            BTreeMap::from([("a".to_string(), json!("2")), ("b".to_string(), json!(true))])
        );
        update(&store, id, json!({"options": {"a": " ", "b": null}}));
        assert!(store.get(id).options.is_empty());
        assert!(
            !file_json(tmp.path())["agents"]
                .as_object()
                .unwrap()
                .contains_key("claude-code")
        );
    }

    #[test]
    fn env_puts_add_change_and_remove_variables() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Codex;
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "A", "value": "1", "secret": false}]}}),
        );
        update(
            &store,
            id,
            json!({"env": {"put": [
                {"name": "A", "value": "2", "secret": false},
                {"name": "B", "value": "3", "secret": true}
            ]}}),
        );
        assert_eq!(
            store.get(id).env,
            vec![var("A", "2", false), var("B", "3", true)]
        );
        update(&store, id, json!({"env": {"remove": ["A"]}}));
        assert_eq!(store.get(id).env, vec![var("B", "3", true)]);
    }

    #[test]
    fn env_remove_removes_every_duplicate_row() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"env": [
                    {"name": "A", "value": "active", "secret": false},
                    {"name": "A", "value": "ignored", "secret": false},
                    {"name": "B", "value": "kept", "secret": false}
                ]}}
            }),
        );
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        update(&store, id, json!({"env": {"remove": ["A"]}}));
        assert_eq!(store.get(id).env, vec![var("B", "kept", false)]);
    }

    #[test]
    fn env_rename_does_not_activate_a_duplicate_row() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"env": [
                    {"name": "A", "value": "active", "secret": false},
                    {"name": "A", "value": "ignored", "secret": false}
                ]}}
            }),
        );
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        update(
            &store,
            id,
            json!({"env": {"put": [
                {"name": "B", "was": "A", "value": "renamed", "secret": false}
            ]}}),
        );
        assert_eq!(store.get(id).env, vec![var("B", "renamed", false)]);
    }

    #[cfg(not(windows))]
    #[test]
    fn env_remove_refuses_a_name_left_behind_by_a_rename() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Codex;
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "Token", "value": "1", "secret": false}]}}),
        );
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "TOKEN", "was": "Token", "secret": false}]}}),
        );
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let change = patch(json!({"env": {"remove": ["Token"]}}));
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        assert!(
            matches!(outcome, Err(UpdateError::Patch(PatchError::Changed(name))) if name == "Token")
        );
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );
    }

    #[cfg(windows)]
    #[test]
    fn env_remove_uses_the_same_name_rule_as_renames() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Codex;
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "Token", "value": "1", "secret": false}]}}),
        );
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "TOKEN", "was": "Token", "secret": false}]}}),
        );
        update(&store, id, json!({"env": {"remove": ["Token"]}}));
        assert_eq!(store.get(id).env, vec![]);
    }

    #[test]
    fn env_renames_keep_their_place_and_can_keep_secret_values() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        update(
            &store,
            id,
            json!({"env": {"put": [
                {"name": "X", "value": "x", "secret": false},
                {"name": "A", "value": "1", "secret": false},
                {"name": "Y", "value": "y", "secret": false}
            ]}}),
        );
        update(
            &store,
            id,
            json!({"env": {"put": [
                {"name": "B", "was": "A", "secret": false}
            ]}}),
        );
        assert_eq!(
            store.get(id).env,
            vec![
                var("X", "x", false),
                var("B", "1", false),
                var("Y", "y", false)
            ]
        );

        update(
            &store,
            id,
            json!({"env": {
                "remove": ["X", "B", "Y"],
                "put": [{"name": "TOKEN", "value": "secret", "secret": true}]
            }}),
        );
        update(
            &store,
            id,
            json!({"env": {"put": [
                {"name": "NEW_TOKEN", "was": "TOKEN", "secret": true}
            ]}}),
        );
        assert_eq!(store.get(id).env, vec![var("NEW_TOKEN", "secret", true)]);
    }

    #[test]
    fn env_patch_errors_when_a_value_is_needed_or_names_collide() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        update(
            &store,
            id,
            json!({"env": {"put": [
                {"name": "TOKEN", "value": "secret", "secret": true},
                {"name": "A", "value": "1", "secret": false},
                {"name": "B", "value": "2", "secret": false}
            ]}}),
        );
        for (value, name) in [
            (
                json!({"env": {"put": [{"name": "TOKEN", "secret": false}]}}),
                "TOKEN",
            ),
            (
                json!({"env": {"put": [{"name": "NEW", "secret": true}]}}),
                "NEW",
            ),
        ] {
            let change = patch(value);
            let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
            assert!(matches!(
                outcome,
                Err(UpdateError::Patch(PatchError::ValueNeeded(ref needed))) if needed == name
            ));
        }
        let change = patch(
            json!({"env": {"put": [{"name": "B", "was": "A", "secret": false}]}}),
        );
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        assert!(matches!(
            outcome,
            Err(UpdateError::Patch(PatchError::Duplicate(ref name))) if name == "B"
        ));
    }

    #[test]
    fn env_rename_refuses_when_the_old_row_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Codex;
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "B", "value": "other", "secret": false}]}}),
        );
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let change = patch(json!({"env": {"put": [
            {"name": "B", "was": "A", "value": "stale", "secret": false}
        ]}}));
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        assert!(
            matches!(outcome, Err(UpdateError::Patch(PatchError::Changed(name))) if name == "B")
        );
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );
    }

    #[test]
    fn env_add_refuses_when_the_name_is_already_there() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "TOKEN", "value": "current", "secret": true}]}}),
        );
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let change = patch(json!({"env": {"put": [
            {"name": "TOKEN", "value": "stale", "secret": true, "add": true}
        ]}}));
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        assert!(
            matches!(outcome, Err(UpdateError::Patch(PatchError::Duplicate(name))) if name == "TOKEN")
        );
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );
    }

    #[test]
    fn a_failing_check_leaves_memory_and_disk_as_they_were() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Codex;
        update(&store, id, json!({"binary": "/bin/old"}));
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let change = patch(json!({"binary": "/bin/new"}));
        let outcome = store.update(id, &change, |next| {
            assert_eq!(next.binary.as_deref(), Some("/bin/new"));
            Err("stop")
        });
        assert!(matches!(outcome, Err(UpdateError::Check("stop"))));
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );

        store
            .update(id, &change, |_| Ok::<(), &'static str>(()))
            .unwrap();
        assert_eq!(store.get(id).binary.as_deref(), Some("/bin/new"));
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_write_leaves_memory_and_disk_as_they_were() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        update(&store, id, json!({"binary": "/bin/old"}));
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let change = patch(json!({"binary": "/bin/new"}));
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(outcome.is_err());
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );
    }

    #[test]
    fn debug_names_variables_without_values() {
        let stored = launch(
            Some("/binary/value"),
            Some("--arg=value"),
            vec![var("TOKEN", "env-secret", true)],
        );
        let stored_debug = format!("{stored:?} {:?}", stored.env[0]);
        assert!(stored_debug.contains("TOKEN"));
        for value in ["/binary/value", "--arg=value", "env-secret"] {
            assert!(!stored_debug.contains(value), "{stored_debug}");
        }

        let patch = patch(json!({
            "binary": "/patch/binary",
            "args": "--patch=value",
            "env": {"put": [{"name": "TOKEN", "value": "patch-secret", "secret": true}]}
        }));
        let patch_debug = format!("{patch:?}");
        for value in ["/patch/binary", "--patch=value", "patch-secret"] {
            assert!(!patch_debug.contains(value), "{patch_debug}");
        }
    }
}
