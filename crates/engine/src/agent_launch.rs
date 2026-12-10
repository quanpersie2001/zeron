#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use zeron_proto::HarnessId;

mod service;

pub use service::{AgentLaunches, FieldError, LaunchView, Warning};

const FILE_NAME: &str = "agent-launch.json";
const VERSION: u32 = 1;

type Extra = serde_json::Map<String, serde_json::Value>;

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
    #[serde(flatten)]
    pub extra: Extra,
}

impl StoredLaunch {
    fn is_empty(&self) -> bool {
        self.binary.is_none() && self.args.is_none() && self.env.is_empty() && self.extra.is_empty()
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
            .field("extra_keys", &self.extra.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct StoredVar {
    pub name: String,
    pub value: String,
    pub secret: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl std::fmt::Debug for StoredVar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredVar")
            .field("name", &self.name)
            .field("secret", &self.secret)
            .field("extra_keys", &self.extra.keys().collect::<Vec<_>>())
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

#[derive(Default)]
struct LaunchState {
    agents: BTreeMap<String, StoredLaunch>,
    extra: Extra,
    write_blocked: bool,
}

#[derive(Deserialize)]
struct LaunchFile {
    version: u32,
    #[serde(default)]
    agents: BTreeMap<String, StoredLaunch>,
    #[serde(flatten)]
    extra: Extra,
}

#[derive(Serialize)]
struct LaunchFileRef<'a> {
    version: u32,
    agents: &'a BTreeMap<String, StoredLaunch>,
    #[serde(flatten)]
    extra: &'a Extra,
}

pub struct LaunchStore {
    path: PathBuf,
    state: Mutex<LaunchState>,
}

impl LaunchStore {
    pub fn open(device_root: &Path) -> LaunchStore {
        let path = device_root.join(FILE_NAME);
        let state = match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<LaunchFile>(&bytes) {
                Ok(file) => LaunchState {
                    agents: file.agents,
                    extra: file.extra,
                    write_blocked: false,
                },
                Err(_) => {
                    let bad = path.with_file_name(format!("{FILE_NAME}.bad"));
                    let write_blocked = match std::fs::rename(&path, &bad) {
                        Ok(()) => {
                            tracing::warn!(
                                "agent launch settings did not parse and were moved aside"
                            );
                            false
                        }
                        Err(error) => {
                            tracing::warn!(
                                %error,
                                "agent launch settings did not parse and could not be moved aside"
                            );
                            true
                        }
                    };
                    LaunchState {
                        write_blocked,
                        ..Default::default()
                    }
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => LaunchState::default(),
            Err(error) => {
                tracing::warn!(%error, "agent launch settings could not be read");
                LaunchState {
                    write_blocked: true,
                    ..Default::default()
                }
            }
        };
        LaunchStore {
            path,
            state: Mutex::new(state),
        }
    }

    pub fn get(&self, id: HarnessId) -> StoredLaunch {
        lock(&self.state)
            .agents
            .get(id.as_str())
            .cloned()
            .unwrap_or_default()
    }

    pub fn preview(&self, id: HarnessId, patch: &LaunchPatch) -> Result<StoredLaunch, PatchError> {
        let current = self.get(id);
        apply_patch(current, patch)
    }

    pub fn save(&self, id: HarnessId, launch: StoredLaunch) -> std::io::Result<()> {
        let mut state = lock(&self.state);
        retry_read(&self.path, &mut state)?;
        let mut agents = state.agents.clone();
        insert_or_remove(&mut agents, id, launch);
        write_file(&self.path, &agents, &state.extra)?;
        state.agents = agents;
        Ok(())
    }

    pub fn update<E>(
        &self,
        id: HarnessId,
        patch: &LaunchPatch,
        check: impl FnOnce(&StoredLaunch) -> Result<(), E>,
    ) -> Result<(), UpdateError<E>> {
        let mut state = lock(&self.state);
        retry_read(&self.path, &mut state)?;
        let current = state.agents.get(id.as_str()).cloned().unwrap_or_default();
        let next = apply_patch(current, patch).map_err(UpdateError::Patch)?;
        check(&next).map_err(UpdateError::Check)?;
        let mut agents = state.agents.clone();
        insert_or_remove(&mut agents, id, next);
        write_file(&self.path, &agents, &state.extra)?;
        state.agents = agents;
        Ok(())
    }
}

fn retry_read(path: &Path, state: &mut LaunchState) -> std::io::Result<()> {
    if !state.write_blocked {
        return Ok(());
    }
    let bytes = std::fs::read(path)?;
    let file = serde_json::from_slice::<LaunchFile>(&bytes).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "agent launch settings could not be parsed",
        )
    })?;
    state.agents = file.agents;
    state.extra = file.extra;
    state.write_blocked = false;
    Ok(())
}

fn insert_or_remove(
    agents: &mut BTreeMap<String, StoredLaunch>,
    id: HarnessId,
    launch: StoredLaunch,
) {
    if launch.is_empty() {
        agents.remove(id.as_str());
    } else {
        agents.insert(id.as_str().to_string(), launch);
    }
}

fn write_file(
    path: &Path,
    agents: &BTreeMap<String, StoredLaunch>,
    extra: &Extra,
) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("agent launch path has no parent"))?;
    std::fs::create_dir_all(parent)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".agent-launch-").suffix(".tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o600));
    }
    let mut temp = builder.tempfile_in(parent)?;
    let mut bytes = serde_json::to_vec_pretty(&LaunchFileRef {
        version: VERSION,
        agents,
        extra,
    })
    .map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

fn apply_patch(mut launch: StoredLaunch, patch: &LaunchPatch) -> Result<StoredLaunch, PatchError> {
    apply_text(&mut launch.binary, &patch.binary);
    apply_text(&mut launch.args, &patch.args);
    if let Some(env_patch) = &patch.env {
        for name in &env_patch.remove {
            if let Some(position) = launch.env.iter().position(|var| var.name == *name) {
                launch.env.remove(position);
            }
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
            return Err(PatchError::ValueNeeded(patch.name.clone()));
        }
        var.name = patch.name.clone();
        var.secret = patch.secret;
        env[position] = var;
    } else {
        let Some(value) = patch.value.clone() else {
            return Err(PatchError::ValueNeeded(patch.name.clone()));
        };
        env.push(StoredVar {
            name: patch.name.clone(),
            value,
            secret: patch.secret,
            extra: Extra::new(),
        });
    }
    Ok(())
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
            extra: Extra::new(),
        }
    }

    fn launch(binary: Option<&str>, args: Option<&str>, env: Vec<StoredVar>) -> StoredLaunch {
        StoredLaunch {
            binary: binary.map(str::to_string),
            args: args.map(str::to_string),
            env,
            extra: Extra::new(),
        }
    }

    fn patch(value: serde_json::Value) -> LaunchPatch {
        serde_json::from_value(value).unwrap()
    }

    fn file_json(root: &Path) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(root.join(FILE_NAME)).unwrap()).unwrap()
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
        LaunchStore::open(tmp.path())
            .save(id, stored.clone())
            .unwrap();
        let reloaded = LaunchStore::open(tmp.path());
        assert_eq!(reloaded.get(id), stored);
        assert_eq!(reloaded.get(HarnessId::Codex), StoredLaunch::default());
        reloaded.save(id, StoredLaunch::default()).unwrap();
        assert!(!file_json(tmp.path())["agents"]
            .as_object()
            .unwrap()
            .contains_key("claude-code"));
    }

    #[cfg(unix)]
    #[test]
    fn written_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        LaunchStore::open(tmp.path())
            .save(HarnessId::Codex, launch(None, Some("--x"), vec![]))
            .unwrap();
        let mode = std::fs::metadata(tmp.path().join(FILE_NAME))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn unknown_fields_at_every_level_survive_a_save() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(
            tmp.path().join(FILE_NAME),
            r#"{
              "version": 1,
              "futureRoot": {"keep": true},
              "agents": {
                "claude-code": {
                  "binary": "~/bin/claude",
                  "futureAgent": [1, 2],
                  "env": [
                    {"name": "A", "value": "1", "secret": false, "futureVar": "keep"}
                  ]
                }
              }
            }"#,
        )
        .unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        let stored = store.get(id);
        store.save(id, stored).unwrap();
        let raw = file_json(tmp.path());
        assert_eq!(raw["futureRoot"], json!({"keep": true}));
        assert_eq!(raw["agents"]["claude-code"]["futureAgent"], json!([1, 2]));
        assert_eq!(
            raw["agents"]["claude-code"]["env"][0]["futureVar"],
            json!("keep")
        );
    }

    #[test]
    fn corrupt_file_is_kept_as_bad_and_the_store_starts_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        std::fs::write(&path, b"not json").unwrap();
        let store = LaunchStore::open(tmp.path());
        assert_eq!(store.get(HarnessId::ClaudeCode), StoredLaunch::default());
        assert!(!path.exists());
        assert_eq!(
            std::fs::read(tmp.path().join(format!("{FILE_NAME}.bad"))).unwrap(),
            b"not json"
        );
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_is_not_replaced_and_a_retry_keeps_it() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        let original = br#"{
  "version": 1,
  "agents": {
    "claude-code": {"binary": "/bin/claude"}
  }
}
"#;
        std::fs::write(&path, original).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();

        let store = LaunchStore::open(tmp.path());
        assert_eq!(store.get(HarnessId::ClaudeCode), StoredLaunch::default());
        let saved = store.save(
            HarnessId::Codex,
            launch(Some("/bin/codex"), None, vec![]),
        );
        let change = patch(json!({"binary": "/bin/new"}));
        let updated = store.update(HarnessId::Codex, &change, |_| Ok::<(), &'static str>(()));

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(saved.is_err());
        assert!(matches!(updated, Err(UpdateError::Io(_))));
        assert_eq!(store.get(HarnessId::Codex), StoredLaunch::default());
        assert_eq!(std::fs::read(&path).unwrap(), original.to_vec());

        store
            .save(
                HarnessId::Codex,
                launch(Some("/bin/codex"), None, vec![]),
            )
            .unwrap();
        let raw = file_json(tmp.path());
        assert_eq!(raw["agents"]["claude-code"]["binary"], json!("/bin/claude"));
        assert_eq!(raw["agents"]["codex"]["binary"], json!("/bin/codex"));
    }

    #[cfg(unix)]
    #[test]
    fn corrupt_file_that_cannot_move_aside_is_not_replaced() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        std::fs::write(&path, b"not json").unwrap();
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let store = LaunchStore::open(tmp.path());
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(store.get(HarnessId::ClaudeCode), StoredLaunch::default());
        let saved = store.save(
            HarnessId::Codex,
            launch(Some("/bin/codex"), None, vec![]),
        );
        let change = patch(json!({"binary": "/bin/new"}));
        let updated = store.update(HarnessId::Codex, &change, |_| Ok::<(), &'static str>(()));
        assert!(saved.is_err());
        assert!(matches!(updated, Err(UpdateError::Io(_))));
        assert_eq!(std::fs::read(&path).unwrap(), b"not json");
        assert!(!tmp.path().join(format!("{FILE_NAME}.bad")).exists());
    }

    #[test]
    fn absent_null_string_and_blank_text_patch_fields_are_distinct() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        store
            .save(id, launch(Some("/bin/old"), Some("--old"), vec![]))
            .unwrap();

        let unchanged = store.preview(id, &patch(json!({}))).unwrap();
        assert_eq!(unchanged.binary.as_deref(), Some("/bin/old"));
        assert_eq!(unchanged.args.as_deref(), Some("--old"));

        let cleared = store
            .preview(id, &patch(json!({"binary": null, "args": null})))
            .unwrap();
        assert_eq!(cleared.binary, None);
        assert_eq!(cleared.args, None);

        let strings = store
            .preview(
                id,
                &patch(json!({"binary": " /bin/new ", "args": " --new "})),
            )
            .unwrap();
        assert_eq!(strings.binary.as_deref(), Some(" /bin/new "));
        assert_eq!(strings.args.as_deref(), Some(" --new "));

        let blank = store
            .preview(id, &patch(json!({"binary": " \t", "args": ""})))
            .unwrap();
        assert_eq!(blank.binary, None);
        assert_eq!(blank.args, None);
    }

    #[test]
    fn env_puts_add_change_and_remove_variables() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Codex;
        store
            .save(id, launch(None, None, vec![var("A", "1", false)]))
            .unwrap();
        let changed = store
            .preview(
                id,
                &patch(json!({"env": {"put": [
                    {"name": "A", "value": "2", "secret": false},
                    {"name": "B", "value": "3", "secret": true}
                ]}})),
            )
            .unwrap();
        assert_eq!(changed.env, vec![var("A", "2", false), var("B", "3", true)]);
        store.save(id, changed).unwrap();
        let removed = store
            .preview(id, &patch(json!({"env": {"remove": ["A", "UNKNOWN"]}})))
            .unwrap();
        assert_eq!(removed.env, vec![var("B", "3", true)]);
    }

    #[test]
    fn env_renames_keep_their_place_and_can_keep_secret_values() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        store
            .save(
                id,
                launch(
                    None,
                    None,
                    vec![
                        var("X", "x", false),
                        var("A", "1", false),
                        var("Y", "y", false),
                    ],
                ),
            )
            .unwrap();
        let renamed = store
            .preview(
                id,
                &patch(json!({"env": {"put": [
                    {"name": "B", "was": "A", "secret": false}
                ]}})),
            )
            .unwrap();
        assert_eq!(
            renamed.env,
            vec![
                var("X", "x", false),
                var("B", "1", false),
                var("Y", "y", false)
            ]
        );

        store
            .save(id, launch(None, None, vec![var("TOKEN", "secret", true)]))
            .unwrap();
        let secret_renamed = store
            .preview(
                id,
                &patch(json!({"env": {"put": [
                    {"name": "NEW_TOKEN", "was": "TOKEN", "secret": true}
                ]}})),
            )
            .unwrap();
        assert_eq!(secret_renamed.env, vec![var("NEW_TOKEN", "secret", true)]);
    }

    #[test]
    fn env_patch_errors_when_a_value_is_needed_or_names_collide() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::ClaudeCode;
        store
            .save(
                id,
                launch(
                    None,
                    None,
                    vec![
                        var("TOKEN", "secret", true),
                        var("A", "1", false),
                        var("B", "2", false),
                    ],
                ),
            )
            .unwrap();
        let secret_off = store.preview(
            id,
            &patch(json!({"env": {"put": [{"name": "TOKEN", "secret": false}]}})),
        );
        assert_eq!(secret_off, Err(PatchError::ValueNeeded("TOKEN".into())));
        let missing = store.preview(
            id,
            &patch(json!({"env": {"put": [{"name": "NEW", "secret": true}]}})),
        );
        assert_eq!(missing, Err(PatchError::ValueNeeded("NEW".into())));
        let duplicate = store.preview(
            id,
            &patch(json!({"env": {"put": [{"name": "B", "was": "A", "secret": false}]}})),
        );
        assert_eq!(duplicate, Err(PatchError::Duplicate("B".into())));
    }

    #[test]
    fn env_rename_refuses_when_the_old_row_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Codex;
        store
            .save(id, launch(None, None, vec![var("B", "other", false)]))
            .unwrap();
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let change = patch(json!({"env": {"put": [
            {"name": "B", "was": "A", "value": "stale", "secret": false}
        ]}}));
        let result = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        assert!(
            matches!(result, Err(UpdateError::Patch(PatchError::Changed(name))) if name == "B")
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
        store
            .save(id, launch(None, None, vec![var("TOKEN", "current", true)]))
            .unwrap();
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let change = patch(json!({"env": {"put": [
            {"name": "TOKEN", "value": "stale", "secret": true, "add": true}
        ]}}));
        let result = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        assert!(
            matches!(result, Err(UpdateError::Patch(PatchError::Duplicate(name))) if name == "TOKEN")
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
        store
            .save(id, launch(Some("/bin/old"), None, vec![]))
            .unwrap();
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let change = patch(json!({"binary": "/bin/new"}));
        let result = store.update(id, &change, |next| {
            assert_eq!(next.binary.as_deref(), Some("/bin/new"));
            Err("stop")
        });
        assert!(matches!(result, Err(UpdateError::Check("stop"))));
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
        let tmp = tempfile::tempdir().unwrap();
        let store = LaunchStore::open(tmp.path());
        let id = HarnessId::Pi;
        store
            .save(id, launch(Some("/bin/old"), None, vec![]))
            .unwrap();
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let result = store.save(id, launch(Some("/bin/new"), None, vec![]));
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(result.is_err());
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );
    }

    #[test]
    fn debug_names_variables_without_values() {
        let mut stored = launch(
            Some("/binary/value"),
            Some("--arg=value"),
            vec![var("TOKEN", "env-secret", true)],
        );
        stored.extra.insert("future".into(), json!("extra-secret"));
        let stored_debug = format!("{stored:?} {:?}", stored.env[0]);
        assert!(stored_debug.contains("TOKEN"));
        for value in ["/binary/value", "--arg=value", "env-secret", "extra-secret"] {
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
