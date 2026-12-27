use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use zeron_proto::HarnessId;

use crate::settings_file::{lock, text_patch};

mod service;

pub use service::{AgentLaunches, FieldError, LaunchView, Warning};

const FILE_NAME: &str = "agent-launch.json";
const VERSION: u32 = 2;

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
        self == &Self::default()
    }
}

impl std::fmt::Debug for StoredLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredLaunch")
            .field("binary", &self.binary.as_ref().map(|_| "<set>"))
            .field("args", &self.args.as_ref().map(|_| "<set>"))
            .field("env", &self.env)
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

#[derive(Clone, Default, Deserialize)]
pub struct LaunchPatch {
    #[serde(default, deserialize_with = "text_patch")]
    pub binary: Option<Option<String>>,
    #[serde(default, deserialize_with = "text_patch")]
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

#[derive(Clone, Debug, Default, Deserialize)]
pub struct EnvPatch {
    #[serde(default)]
    pub put: Vec<VarPatch>,
    #[serde(default)]
    pub remove: Vec<String>,
}

#[derive(Clone, Default, Deserialize)]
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
enum PatchError {
    #[error("a value is needed for {0}")]
    ValueNeeded(String),
    #[error("duplicate environment variable {0}")]
    Duplicate(String),
    #[error("environment variable {0} changed elsewhere")]
    Changed(String),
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

struct LaunchStore {
    path: PathBuf,
    agents: BTreeMap<String, StoredLaunch>,
}

impl LaunchStore {
    fn open(device_root: &Path) -> Self {
        let path = device_root.join(FILE_NAME);
        let agents = crate::settings_file::load(&path, parse_launch_file).agents;
        Self { path, agents }
    }

    fn get(&self, id: HarnessId) -> StoredLaunch {
        self.agents.get(id.as_str()).cloned().unwrap_or_default()
    }

    /// Publish only after the owner-only file has been replaced successfully.
    fn save(&mut self, id: HarnessId, next: StoredLaunch) -> std::io::Result<()> {
        let mut agents = self.agents.clone();
        if next.is_empty() {
            agents.remove(id.as_str());
        } else {
            agents.insert(id.as_str().to_owned(), next);
        }
        let file = LaunchFile {
            version: VERSION,
            agents,
        };
        crate::settings_file::save(&self.path, &file)?;
        self.agents = file.agents;
        Ok(())
    }
}

fn env_key(name: &str) -> std::borrow::Cow<'_, str> {
    #[cfg(windows)]
    {
        name.to_lowercase().into()
    }
    #[cfg(not(windows))]
    {
        name.into()
    }
}

fn same_name(left: &str, right: &str) -> bool {
    env_key(left) == env_key(right)
}

fn apply_patch(
    mut launch: StoredLaunch,
    patch: &LaunchPatch,
    options: BTreeMap<String, serde_json::Value>,
) -> Result<StoredLaunch, PatchError> {
    apply_text(&mut launch.binary, &patch.binary);
    apply_text(&mut launch.args, &patch.args);
    for (key, value) in options {
        if value.is_null() || value.as_str().is_some_and(|text| text.trim().is_empty()) {
            launch.options.remove(&key);
        } else {
            launch.options.insert(key, value);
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
    let find = |name: &str| env.iter().position(|var| same_name(&var.name, name));
    let position = if let Some(was) = &patch.was {
        let index = find(was).ok_or_else(|| PatchError::Changed(patch.name.clone()))?;
        if !same_name(was, &patch.name) && find(&patch.name).is_some() {
            return Err(PatchError::Duplicate(patch.name.clone()));
        }
        Some(index)
    } else {
        let at = find(&patch.name);
        if patch.add && at.is_some() {
            return Err(PatchError::Duplicate(patch.name.clone()));
        }
        at
    };
    let value = match (&patch.value, position) {
        (Some(value), _) => value.clone(),
        // Unmasking must not expose a stored secret.
        (None, Some(i)) if !env[i].secret || patch.secret => std::mem::take(&mut env[i].value),
        _ => return Err(PatchError::ValueNeeded(patch.name.clone())),
    };
    let var = StoredVar {
        name: patch.name.clone(),
        value,
        secret: patch.secret,
    };
    match (position, &patch.was) {
        (Some(index), Some(was)) => {
            // Remove shadowed duplicates too, so a rename cannot make one active.
            env.retain(|row| !same_name(&row.name, was));
            env.insert(index, var);
        }
        (Some(index), None) => env[index] = var,
        (None, _) => env.push(var),
    }
    Ok(())
}

#[cfg(test)]
pub(crate) struct TestTable {
    _guard: std::sync::MutexGuard<'static, ()>,
    restore: Option<(&'static str, Option<std::ffi::OsString>)>,
}

#[cfg(test)]
pub(crate) fn test_table() -> TestTable {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = lock(&LOCK);
    clear_table();
    TestTable {
        _guard: guard,
        restore: None,
    }
}

#[cfg(test)]
pub(crate) fn test_table_with_env(name: &'static str, value: Option<&Path>) -> TestTable {
    let mut table = test_table();
    table.restore = Some((name, std::env::var_os(name)));
    set_test_env(name, value.map(Path::as_os_str));
    table
}

#[cfg(test)]
fn set_test_env(name: &str, value: Option<&std::ffi::OsStr>) {
    // Only change launch overrides while the shared test table is locked.
    unsafe {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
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
        if let Some((name, value)) = &self.restore {
            set_test_env(name, value.as_deref());
        }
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

    pub(super) fn patch(value: serde_json::Value) -> LaunchPatch {
        serde_json::from_value(value).unwrap()
    }

    fn apply_raw(launch: StoredLaunch, patch: &LaunchPatch) -> Result<StoredLaunch, PatchError> {
        apply_patch(launch, patch, patch.options.clone().unwrap_or_default())
    }

    fn update(store: &mut LaunchStore, id: HarnessId, value: serde_json::Value) {
        let next = apply_raw(store.get(id), &patch(value)).unwrap();
        store.save(id, next).unwrap();
    }

    pub(super) fn file_json(root: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(root.join(FILE_NAME)).unwrap()).unwrap()
    }

    pub(super) fn write_launch_file(root: &Path, value: serde_json::Value) {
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
        let mut store = LaunchStore::open(tmp.path());
        update(
            &mut store,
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
        let mut reloaded = LaunchStore::open(tmp.path());
        assert_eq!(reloaded.get(id), stored);
        assert_eq!(reloaded.get(HarnessId::Codex), StoredLaunch::default());
        update(
            &mut reloaded,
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
        let mut store = LaunchStore::open(tmp.path());
        update(&mut store, HarnessId::Codex, json!({"args": "--x"}));
        let mode = std::fs::metadata(tmp.path().join(FILE_NAME))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_damaged_or_newer_file_is_kept_as_bad_and_the_store_starts_empty() {
        for text in [
            "not json",
            r#"{"version": 99, "agents": {"pi": {"args": "-x"}}}"#,
        ] {
            let tmp = tempfile::tempdir().unwrap();
            std::fs::write(tmp.path().join(FILE_NAME), text).unwrap();
            let mut store = LaunchStore::open(tmp.path());
            assert!(store.agents.is_empty());
            let bad = tmp.path().join(format!("{FILE_NAME}.bad"));
            assert_eq!(std::fs::read_to_string(bad).unwrap(), text);
            update(&mut store, HarnessId::Pi, json!({"args": "--new"}));
            assert_eq!(
                file_json(tmp.path())["agents"]["pi"]["args"],
                json!("--new")
            );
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
        let mut store = LaunchStore::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        update(
            &mut store,
            id,
            json!({"binary": "/bin/old", "args": "--old"}),
        );

        update(&mut store, id, json!({}));
        assert_eq!(store.get(id).binary.as_deref(), Some("/bin/old"));
        assert_eq!(store.get(id).args.as_deref(), Some("--old"));

        update(&mut store, id, json!({"binary": null, "args": null}));
        assert_eq!(store.get(id).binary, None);
        assert_eq!(store.get(id).args, None);

        update(
            &mut store,
            id,
            json!({"binary": " /bin/new ", "args": " --new "}),
        );
        assert_eq!(store.get(id).binary.as_deref(), Some(" /bin/new "));
        assert_eq!(store.get(id).args.as_deref(), Some(" --new "));

        update(&mut store, id, json!({"binary": " \t", "args": ""}));
        assert_eq!(store.get(id).binary, None);
        assert_eq!(store.get(id).args, None);
    }

    #[test]
    fn options_are_patched_by_key_and_blank_or_null_removes_one() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LaunchStore::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        update(&mut store, id, json!({"options": {"a": "1", "b": true}}));
        update(&mut store, id, json!({"options": {"a": "2"}}));
        assert_eq!(
            LaunchStore::open(tmp.path()).get(id).options,
            BTreeMap::from([
                ("a".to_string(), json!("2")),
                ("b".to_string(), json!(true))
            ])
        );
        update(&mut store, id, json!({"options": {"a": " ", "b": null}}));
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
        let mut store = LaunchStore::open(tmp.path());
        let id = HarnessId::Codex;
        update(
            &mut store,
            id,
            json!({"env": {"put": [{"name": "A", "value": "1", "secret": false}]}}),
        );
        update(
            &mut store,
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
        update(&mut store, id, json!({"env": {"remove": ["A"]}}));
        assert_eq!(store.get(id).env, vec![var("B", "3", true)]);
    }

    #[test]
    fn removing_or_renaming_also_drops_shadowed_duplicates() {
        let stored = launch(
            None,
            None,
            vec![
                var("A", "active", false),
                var("A", "ignored", false),
                var("B", "kept", false),
            ],
        );
        for (edit, expected) in [
            (json!({"remove": ["A"]}), vec![var("B", "kept", false)]),
            (
                json!({"put": [{"name": "C", "was": "A", "secret": false}]}),
                vec![var("C", "active", false), var("B", "kept", false)],
            ),
        ] {
            let next = apply_raw(stored.clone(), &patch(json!({"env": edit}))).unwrap();
            assert_eq!(next.env, expected);
        }
    }

    #[test]
    fn env_remove_uses_the_same_name_rule_as_renames() {
        let stored = launch(None, None, vec![var("Token", "1", false)]);
        let rename =
            patch(json!({"env": {"put": [{"name": "TOKEN", "was": "Token", "secret": false}]}}));
        let renamed = apply_raw(stored, &rename).unwrap();
        let result = apply_raw(renamed, &patch(json!({"env": {"remove": ["Token"]}})));
        #[cfg(windows)]
        assert!(result.unwrap().env.is_empty());
        #[cfg(not(windows))]
        assert_eq!(result, Err(PatchError::Changed("Token".into())));
    }

    #[test]
    fn env_renames_keep_their_place_and_can_keep_secret_values() {
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        update(
            &mut store,
            id,
            json!({"env": {"put": [
                {"name": "X", "value": "x", "secret": false},
                {"name": "A", "value": "1", "secret": false},
                {"name": "Y", "value": "y", "secret": false}
            ]}}),
        );
        update(
            &mut store,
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
            &mut store,
            id,
            json!({"env": {
                "remove": ["X", "B", "Y"],
                "put": [{"name": "TOKEN", "value": "secret", "secret": true}]
            }}),
        );
        update(
            &mut store,
            id,
            json!({"env": {"put": [
                {"name": "NEW_TOKEN", "was": "TOKEN", "secret": true}
            ]}}),
        );
        assert_eq!(store.get(id).env, vec![var("NEW_TOKEN", "secret", true)]);
    }

    #[test]
    fn stale_renames_duplicate_names_and_missing_values_are_refused() {
        use PatchError::*;
        let stored = launch(
            None,
            None,
            vec![
                var("TOKEN", "secret", true),
                var("A", "1", false),
                var("B", "2", false),
            ],
        );
        for (put, error) in [
            (
                json!({"name": "TOKEN", "secret": false}),
                ValueNeeded("TOKEN".into()),
            ),
            (
                json!({"name": "NEW", "secret": true}),
                ValueNeeded("NEW".into()),
            ),
            (
                json!({"name": "B", "was": "A", "secret": false}),
                Duplicate("B".into()),
            ),
            (
                json!({"name": "B", "was": "gone", "value": "stale", "secret": false}),
                Changed("B".into()),
            ),
            (
                json!({"name": "TOKEN", "value": "stale", "secret": true, "add": true}),
                Duplicate("TOKEN".into()),
            ),
        ] {
            let change = patch(json!({"env": {"put": [put]}}));
            assert_eq!(apply_raw(stored.clone(), &change), Err(error));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_write_leaves_memory_and_disk_as_they_were() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        update(&mut store, id, json!({"binary": "/bin/old"}));
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let outcome = store.save(id, launch(Some("/bin/new"), None, vec![]));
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
