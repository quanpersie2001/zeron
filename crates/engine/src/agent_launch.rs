use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use zeron_proto::HarnessId;

mod secrets;
mod service;

pub use secrets::{SecretStore, use_platform_store};
pub use service::{AgentLaunches, FieldError, LaunchView, Warning};

const FILE_NAME: &str = "agent-launch.json";
const VERSION: u32 = 2;

type Extra = serde_json::Map<String, serde_json::Value>;
type Leftovers = BTreeMap<String, BTreeSet<String>>;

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
    #[serde(flatten)]
    pub extra: Extra,
}

impl StoredLaunch {
    fn is_empty(&self) -> bool {
        self.binary.is_none()
            && self.args.is_none()
            && self.env.is_empty()
            && self.options.is_empty()
            && self.extra.is_empty()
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
            .field("extra_keys", &self.extra.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "WireVar", into = "WireVar")]
pub struct StoredVar {
    pub name: String,
    pub value: String,
    pub secret: bool,
    pub extra: Extra,
    pub(crate) kept: Kept,
}

impl PartialEq for StoredVar {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.value == other.value
            && self.secret == other.secret
            && self.extra == other.extra
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kept {
    #[default]
    File,
    Store,
    NotRead,
    Unreadable,
}

impl Kept {
    fn maybe_in_store(self) -> bool {
        self != Kept::File
    }
}

#[derive(Serialize, Deserialize)]
struct WireVar {
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<String>,
    #[serde(default = "default_secret")]
    secret: bool,
    #[serde(flatten)]
    extra: Extra,
}

impl TryFrom<WireVar> for StoredVar {
    type Error = &'static str;

    fn try_from(wire: WireVar) -> Result<Self, Self::Error> {
        let (value, kept) = match wire.value {
            Some(value) => (value, Kept::File),
            None if wire.secret => (String::new(), Kept::NotRead),
            None => return Err("missing field `value`"),
        };
        Ok(StoredVar {
            name: wire.name,
            value,
            secret: wire.secret,
            extra: wire.extra,
            kept,
        })
    }
}

impl From<StoredVar> for WireVar {
    fn from(var: StoredVar) -> Self {
        WireVar {
            value: (!var.secret || !var.kept.maybe_in_store()).then_some(var.value),
            name: var.name,
            secret: var.secret,
            extra: var.extra,
        }
    }
}

fn default_secret() -> bool {
    true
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
    #[error("the secret store couldn't keep {0}")]
    Store(String, #[source] std::io::Error),
    #[error("the new value of {0} was stored, but the launch settings file couldn't be saved")]
    StoredNotSaved(String, #[source] std::io::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LaunchFileState {
    Newer,
    Unreadable,
    Reset,
}

#[derive(Default)]
struct LaunchState {
    agents: BTreeMap<String, StoredLaunch>,
    leftovers: Leftovers,
    extra: Extra,
    write_blocked: bool,
    file: Option<LaunchFileState>,
    bad_entries: BTreeSet<String>,
    reset_agents: BTreeSet<String>,
    bad_entries_kept: bool,
    secrets_read: bool,
}

#[derive(Deserialize)]
struct LaunchEnvelope {
    version: u32,
}

#[derive(Deserialize)]
struct LaunchFile {
    #[serde(default)]
    agents: BTreeMap<String, serde_json::Value>,
    #[serde(default, rename = "leftoverSecrets")]
    leftovers: Leftovers,
    #[serde(flatten)]
    extra: Extra,
}

struct ParsedLaunchFile {
    agents: BTreeMap<String, StoredLaunch>,
    leftovers: Leftovers,
    extra: Extra,
    bad_entries: BTreeSet<String>,
}

enum LaunchFileParse {
    Current(ParsedLaunchFile),
    Newer,
    Corrupt,
}

#[derive(Serialize)]
struct LaunchFileRef<'a> {
    version: u32,
    agents: &'a BTreeMap<String, StoredLaunch>,
    #[serde(rename = "leftoverSecrets", skip_serializing_if = "BTreeMap::is_empty")]
    leftovers: &'a Leftovers,
    #[serde(flatten)]
    extra: &'a Extra,
}

pub struct LaunchStore {
    path: PathBuf,
    state: Mutex<LaunchState>,
    secrets: Arc<dyn SecretStore>,
}

#[cfg(not(test))]
fn default_secrets(device_root: &Path, device_id: Option<&str>) -> Arc<dyn SecretStore> {
    match device_id {
        Some(device_id) => secrets::for_device(device_root, device_id),
        None => Arc::new(secrets::FileStore::new(device_root)),
    }
}

#[cfg(test)]
fn default_secrets(device_root: &Path, _: Option<&str>) -> Arc<dyn SecretStore> {
    secrets::memory_for(device_root)
}

impl LaunchStore {
    pub fn open(device_root: &Path) -> LaunchStore {
        Self::open_with(device_root, default_secrets(device_root, None))
    }

    pub fn open_with(device_root: &Path, secrets: Arc<dyn SecretStore>) -> LaunchStore {
        let path = device_root.join(FILE_NAME);
        let state = match std::fs::read(&path) {
            Ok(bytes) => match parse_launch_bytes(&bytes) {
                LaunchFileParse::Current(file) => LaunchState {
                    agents: file.agents,
                    leftovers: file.leftovers,
                    extra: file.extra,
                    write_blocked: false,
                    file: None,
                    bad_entries: file.bad_entries,
                    reset_agents: BTreeSet::new(),
                    bad_entries_kept: false,
                    secrets_read: false,
                },
                LaunchFileParse::Newer => {
                    tracing::warn!("agent launch settings were saved by a newer Zeron");
                    LaunchState {
                        write_blocked: true,
                        file: Some(LaunchFileState::Newer),
                        ..Default::default()
                    }
                }
                LaunchFileParse::Corrupt => {
                    let bad = bad_path(&path);
                    let (write_blocked, file) = match move_bad_file(&path, &bad) {
                        Ok(()) => {
                            tracing::warn!(
                                "agent launch settings did not parse and were moved aside"
                            );
                            (false, None)
                        }
                        Err(error) => {
                            tracing::warn!(
                                %error,
                                "agent launch settings did not parse and could not be moved aside"
                            );
                            (true, Some(LaunchFileState::Unreadable))
                        }
                    };
                    let reset_agents = if write_blocked {
                        BTreeSet::new()
                    } else {
                        HarnessId::ALL
                            .into_iter()
                            .filter(|id| zeron_harness::agent_launch::supports(*id))
                            .map(|id| id.as_str().to_string())
                            .collect()
                    };
                    LaunchState {
                        write_blocked,
                        file,
                        reset_agents,
                        ..Default::default()
                    }
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => LaunchState::default(),
            Err(error) => {
                tracing::warn!(%error, "agent launch settings could not be read");
                LaunchState {
                    write_blocked: true,
                    file: Some(LaunchFileState::Unreadable),
                    ..Default::default()
                }
            }
        };
        LaunchStore {
            path,
            state: Mutex::new(state),
            secrets,
        }
    }

    fn read_state(&self) -> MutexGuard<'_, LaunchState> {
        let mut state = lock(&self.state);
        self.read_secrets(&mut state);
        state
    }

    pub(crate) fn unread(&self) -> BTreeMap<String, StoredLaunch> {
        lock(&self.state).agents.clone()
    }

    fn read_secrets(&self, state: &mut LaunchState) {
        if state.secrets_read {
            return;
        }
        state.secrets_read = true;
        let mut moved = false;
        for (agent, launch) in &mut state.agents {
            let mut seen = HashSet::new();
            for var in &mut launch.env {
                if !seen.insert(var.name.clone()) || !var.secret {
                    continue;
                }
                let name = var.name.as_str();
                match var.kept {
                    Kept::NotRead => match self.secrets.get(agent, name) {
                        Ok(Some(value)) => {
                            var.value = value;
                            var.kept = Kept::Store;
                        }
                        Ok(None) => {
                            tracing::warn!(agent, name, "a secret agent variable is missing from the secret store");
                            var.kept = Kept::Unreadable;
                        }
                        Err(error) => {
                            tracing::warn!(agent, name, %error, "a secret agent variable couldn't be read");
                            var.kept = Kept::Unreadable;
                        }
                    },
                    Kept::File => match self.secrets.set(agent, name, &var.value) {
                        Ok(()) => {
                            var.kept = Kept::Store;
                            moved = true;
                        }
                        Err(error) => {
                            tracing::warn!(agent, name, %error, "a secret agent variable stays in the launch settings file because the secret store couldn't take it");
                        }
                    },
                    Kept::Store | Kept::Unreadable => {}
                }
            }
        }
        let cleaned = self.delete_leftovers(&mut state.leftovers, &state.agents);
        if (moved || cleaned) && !state.write_blocked {
            match preserve_bad_entries(&self.path, state).and_then(|()| {
                write_file(&self.path, &state.agents, &state.leftovers, &state.extra)
            })
            {
                Ok(()) => state.bad_entries_kept = true,
                Err(error) => {
                    tracing::warn!(%error, "secret agent variables were copied to the secret store but stay in the launch settings file");
                }
            }
        }
    }

    fn store_secrets(
        &self,
        id: HarnessId,
        before: &StoredLaunch,
        env: &mut [StoredVar],
    ) -> Result<Vec<String>, (String, std::io::Error)> {
        let mut seen = HashSet::new();
        let mut written = Vec::new();
        for var in env {
            if !seen.insert(var.name.clone()) || !var.secret || var.kept != Kept::File {
                continue;
            }
            match self.secrets.set(id.as_str(), &var.name, &var.value) {
                Ok(()) => {
                    var.kept = Kept::Store;
                    written.push(var.name.clone());
                }
                Err(error)
                    if before.env.iter().any(|old| {
                        old.name == var.name
                            && old.secret
                            && old.kept == Kept::File
                            && old.value == var.value
                    }) =>
                {
                    tracing::warn!(agent = id.as_str(), name = var.name.as_str(), %error, "a secret agent variable stays in the launch settings file because the secret store couldn't take it");
                }
                Err(error) => {
                    tracing::warn!(agent = id.as_str(), name = var.name.as_str(), %error, "a secret agent variable wasn't saved because the secret store couldn't take it");
                    self.restore_secrets(id, before, &written);
                    return Err((var.name.clone(), error));
                }
            }
        }
        Ok(written)
    }

    fn restore_secrets(
        &self,
        id: HarnessId,
        before: &StoredLaunch,
        written: &[String],
    ) -> Vec<String> {
        let mut left = Vec::new();
        for name in written {
            let old = before
                .env
                .iter()
                .find(|var| &var.name == name)
                .filter(|var| var.secret);
            let result = match old {
                Some(var) if var.kept == Kept::Store => {
                    self.secrets.set(id.as_str(), name, &var.value)
                }
                Some(var) if var.kept.maybe_in_store() => {
                    left.push(name.clone());
                    continue;
                }
                _ => self.secrets.delete(id.as_str(), name),
            };
            if let Err(error) = result {
                tracing::warn!(agent = id.as_str(), name = name.as_str(), %error, "a secret agent variable couldn't be put back after a failed save");
                if old.is_some_and(|var| var.kept == Kept::Store) {
                    left.push(name.clone());
                }
            }
        }
        left
    }

    fn delete_leftovers(
        &self,
        leftovers: &mut Leftovers,
        agents: &BTreeMap<String, StoredLaunch>,
    ) -> bool {
        let mut changed = false;
        for (agent, names) in leftovers.iter_mut() {
            names.retain(|name| {
                if in_store(agents.get(agent), name) {
                    changed = true;
                    return false;
                }
                match self.secrets.delete(agent, name) {
                    Ok(()) => {
                        changed = true;
                        false
                    }
                    Err(error) => {
                        tracing::warn!(agent = agent.as_str(), name = name.as_str(), %error, "a removed secret agent variable couldn't be deleted from the secret store");
                        true
                    }
                }
            });
        }
        leftovers.retain(|_, names| !names.is_empty());
        changed
    }

    pub fn get(&self, id: HarnessId) -> StoredLaunch {
        self.read_state()
            .agents
            .get(id.as_str())
            .cloned()
            .unwrap_or_default()
    }

    pub fn ids(&self) -> Vec<HarnessId> {
        self.read_state()
            .agents
            .keys()
            .filter_map(|key| HarnessId::from_slug(key))
            .collect()
    }

    pub fn file(&self, id: HarnessId) -> Option<LaunchFileState> {
        let state = lock(&self.state);
        if state.write_blocked {
            state.file
        } else if state.bad_entries.contains(id.as_str())
            || state.reset_agents.contains(id.as_str())
        {
            Some(LaunchFileState::Reset)
        } else {
            None
        }
    }

    pub fn update<E>(
        &self,
        id: HarnessId,
        patch: &LaunchPatch,
        check: impl FnOnce(&mut StoredLaunch) -> Result<(), E>,
    ) -> UpdateOutcome<E> {
        let mut state = lock(&self.state);
        let recovered = match self.retry_read(&mut state) {
            Ok(recovered) => recovered,
            Err(error) => {
                return UpdateOutcome {
                    result: Err(UpdateError::Io(error)),
                    recovered: None,
                };
            }
        };
        let result = (|| -> Result<(), UpdateError<E>> {
            let current = state.agents.get(id.as_str()).cloned().unwrap_or_default();
            let mut next = apply_patch(current.clone(), patch).map_err(UpdateError::Patch)?;
            check(&mut next).map_err(UpdateError::Check)?;
            let written = self
                .store_secrets(id, &current, &mut next.env)
                .map_err(|(name, error)| UpdateError::Store(name, error))?;
            let dropped: Vec<String> = current
                .env
                .iter()
                .filter(|var| var.secret && var.kept.maybe_in_store())
                .filter(|var| !in_store(Some(&next), &var.name))
                .map(|var| var.name.clone())
                .collect();
            let mut agents = state.agents.clone();
            insert_or_remove(&mut agents, id, next);
            let mut leftovers = state.leftovers.clone();
            if !dropped.is_empty() {
                leftovers
                    .entry(id.as_str().to_string())
                    .or_default()
                    .extend(dropped);
            }
            if let Err(error) = preserve_bad_entries(&self.path, &state)
                .and_then(|()| write_file(&self.path, &agents, &leftovers, &state.extra))
            {
                if let Some(name) = self
                    .restore_secrets(id, &current, &written)
                    .into_iter()
                    .next()
                {
                    return Err(UpdateError::StoredNotSaved(name, error));
                }
                return Err(error.into());
            }
            state.agents = agents;
            state.leftovers = leftovers;
            state.file = None;
            state.bad_entries.remove(id.as_str());
            state.reset_agents.remove(id.as_str());
            state.bad_entries_kept = true;
            let state = &mut *state;
            if self.delete_leftovers(&mut state.leftovers, &state.agents)
                && let Err(error) =
                    write_file(&self.path, &state.agents, &state.leftovers, &state.extra)
            {
                tracing::warn!(%error, "deleted secret agent variables are still listed in the launch settings file");
            }
            Ok(())
        })();
        UpdateOutcome { result, recovered }
    }

    pub fn remove(&self, id: HarnessId) -> UpdateOutcome<std::convert::Infallible> {
        let mut state = lock(&self.state);
        let recovered = match self.retry_read(&mut state) {
            Ok(recovered) => recovered,
            Err(error) => {
                return UpdateOutcome {
                    result: Err(UpdateError::Io(error)),
                    recovered: None,
                };
            }
        };
        let result = (|| -> Result<(), UpdateError<std::convert::Infallible>> {
            let mut agents = state.agents.clone();
            let mut leftovers = state.leftovers.clone();
            let stale = leftovers.remove(id.as_str()).unwrap_or_default();
            let current = match agents.remove(id.as_str()) {
                Some(current) => current,
                None if stale.is_empty() => return Ok(()),
                None => StoredLaunch::default(),
            };
            for name in &stale {
                if !in_store(Some(&current), name) {
                    self.secrets.delete(id.as_str(), name)?;
                }
            }
            let mut deleted = Vec::new();
            for restorable in [true, false] {
                for var in &current.env {
                    if !var.secret
                        || !var.kept.maybe_in_store()
                        || (var.kept == Kept::Store) != restorable
                        || deleted.contains(&var.name)
                    {
                        continue;
                    }
                    if let Err(error) = self.secrets.delete(id.as_str(), &var.name) {
                        self.restore_secrets(id, &current, &deleted);
                        return Err(error.into());
                    }
                    deleted.push(var.name.clone());
                }
            }
            if let Err(error) = preserve_bad_entries(&self.path, &state)
                .and_then(|()| write_file(&self.path, &agents, &leftovers, &state.extra))
            {
                self.restore_secrets(id, &current, &deleted);
                return Err(error.into());
            }
            state.agents = agents;
            state.leftovers = leftovers;
            state.bad_entries_kept = true;
            Ok(())
        })();
        UpdateOutcome { result, recovered }
    }

    fn retry_read(
        &self,
        state: &mut LaunchState,
    ) -> std::io::Result<Option<BTreeMap<String, StoredLaunch>>> {
        let recovered = retry_read(&self.path, state)?;
        self.read_secrets(state);
        Ok(recovered.then(|| state.agents.clone()))
    }
}

pub struct UpdateOutcome<E> {
    pub result: Result<(), UpdateError<E>>,
    pub recovered: Option<BTreeMap<String, StoredLaunch>>,
}

fn parse_launch_bytes(bytes: &[u8]) -> LaunchFileParse {
    let Ok(envelope) = serde_json::from_slice::<LaunchEnvelope>(bytes) else {
        return LaunchFileParse::Corrupt;
    };
    if envelope.version > VERSION {
        return LaunchFileParse::Newer;
    }
    let Ok(file) = serde_json::from_slice::<LaunchFile>(bytes) else {
        return LaunchFileParse::Corrupt;
    };
    let LaunchFile {
        agents: raw_agents,
        leftovers,
        mut extra,
    } = file;
    extra.remove("version");
    let mut agents = BTreeMap::new();
    let mut bad_entries = BTreeSet::new();
    for (agent, raw) in raw_agents {
        match serde_json::from_value::<StoredLaunch>(raw) {
            Ok(launch) => {
                agents.insert(agent, launch);
            }
            Err(error) => {
                tracing::warn!(
                    agent,
                    class = ?error.classify(),
                    line = error.line(),
                    "an agent launch settings entry was left out"
                );
                bad_entries.insert(agent);
            }
        }
    }
    LaunchFileParse::Current(ParsedLaunchFile {
        agents,
        leftovers,
        extra,
        bad_entries,
    })
}

fn retry_read(path: &Path, state: &mut LaunchState) -> std::io::Result<bool> {
    if !state.write_blocked {
        return Ok(false);
    }
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            state.agents.clear();
            state.leftovers.clear();
            state.extra.clear();
            state.bad_entries.clear();
            state.reset_agents.clear();
            state.write_blocked = false;
            state.file = None;
            return Ok(false);
        }
        Err(error) => {
            state.file = Some(LaunchFileState::Unreadable);
            return Err(error);
        }
    };
    let file = match parse_launch_bytes(&bytes) {
        LaunchFileParse::Current(file) => file,
        LaunchFileParse::Newer => {
            state.file = Some(LaunchFileState::Newer);
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "agent launch settings were saved by a newer Zeron",
            ));
        }
        LaunchFileParse::Corrupt => {
            state.file = Some(LaunchFileState::Unreadable);
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "agent launch settings could not be parsed",
            ));
        }
    };
    state.agents = file.agents;
    state.leftovers = file.leftovers;
    state.extra = file.extra;
    state.bad_entries = file.bad_entries;
    state.reset_agents.clear();
    state.bad_entries_kept = false;
    state.write_blocked = false;
    state.file = None;
    state.secrets_read = false;
    Ok(true)
}

fn bad_path(path: &Path) -> PathBuf {
    for index in 0usize.. {
        let name = if index == 0 {
            format!("{FILE_NAME}.bad")
        } else {
            format!("{FILE_NAME}.bad.{index}")
        };
        let candidate = path.with_file_name(name);
        if !candidate.exists() {
            return candidate;
        }
    }
    unreachable!()
}

fn move_bad_file(path: &Path, bad: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(path, bad)
}

fn copy_bad_file(path: &Path, bad: &Path) -> std::io::Result<()> {
    std::fs::copy(path, bad)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(bad, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn preserve_bad_entries(path: &Path, state: &LaunchState) -> std::io::Result<()> {
    if state.bad_entries.is_empty() || state.bad_entries_kept {
        return Ok(());
    }
    let bad = bad_path(path);
    match copy_bad_file(path, &bad) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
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

fn in_store(launch: Option<&StoredLaunch>, name: &str) -> bool {
    launch.is_some_and(|launch| {
        launch
            .env
            .iter()
            .any(|var| var.secret && var.kept.maybe_in_store() && var.name == name)
    })
}

fn write_file(
    path: &Path,
    agents: &BTreeMap<String, StoredLaunch>,
    leftovers: &Leftovers,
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
        leftovers,
        extra,
    })
    .map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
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
        let unread = matches!(var.kept, Kept::NotRead | Kept::Unreadable);
        if let Some(value) = &patch.value {
            var.value = value.clone();
            var.kept = Kept::File;
        } else if var.secret && (!patch.secret || (unread && var.name != patch.name)) {
            return Err(PatchError::ValueNeeded(patch.name.clone()));
        } else if var.name != patch.name || var.secret != patch.secret {
            var.kept = Kept::File;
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
            extra: Extra::new(),
            kept: Kept::File,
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
            extra: Extra::new(),
            kept: Kept::File,
        }
    }

    fn launch(binary: Option<&str>, args: Option<&str>, env: Vec<StoredVar>) -> StoredLaunch {
        StoredLaunch {
            binary: binary.map(str::to_string),
            args: args.map(str::to_string),
            env,
            options: BTreeMap::new(),
            extra: Extra::new(),
        }
    }

    fn patch(value: serde_json::Value) -> LaunchPatch {
        serde_json::from_value(value).unwrap()
    }

    fn update(store: &LaunchStore, id: HarnessId, value: serde_json::Value) {
        let change = patch(value);
        store
            .update(id, &change, |_| Ok::<(), &'static str>(()))
            .result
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
    fn a_bad_agent_entry_log_omits_the_deserialize_message() {
        let secret_pin = 90210;
        let bytes = serde_json::to_vec(&json!({
            "version": 1,
            "agents": {"claude-code": {"binary": secret_pin}}
        }))
        .unwrap();
        let (parsed, log) = logged(|| parse_launch_bytes(&bytes));
        assert!(matches!(
            parsed,
            LaunchFileParse::Current(file) if file.bad_entries.contains("claude-code")
        ));
        assert!(log.contains("claude-code"), "{log}");
        assert!(log.contains("an agent launch settings entry was left out"), "{log}");
        assert!(!log.contains("invalid type"), "{log}");
        assert!(!log.contains(&secret_pin.to_string()), "{log}");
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
        update(&store, id, json!({}));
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
    fn corrupt_file_moved_aside_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        std::fs::write(&path, b"not json").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _store = LaunchStore::open(tmp.path());
        let mode = std::fs::metadata(tmp.path().join(format!("{FILE_NAME}.bad")))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_newer_file_with_the_same_shape_is_kept_and_blocks_saving() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 3,
                "agents": {"pi": {"binary": "/bin/newer"}}
            }),
        );
        let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let store = LaunchStore::open(tmp.path());
        assert_eq!(store.get(HarnessId::Pi), StoredLaunch::default());
        let change = patch(json!({}));
        let outcome = store.update(HarnessId::Pi, &change, |_| Ok::<(), &'static str>(()));
        assert!(matches!(outcome.result, Err(UpdateError::Io(_))));
        if let Err(UpdateError::Io(error)) = outcome.result {
            assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
            assert!(
                error
                    .to_string()
                    .contains("agent launch settings were saved by a newer Zeron"),
                "{error}"
            );
        }
        assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
        assert!(!tmp.path().join(format!("{FILE_NAME}.bad")).exists());
    }

    #[test]
    fn a_newer_file_with_a_changed_shape_is_newer_not_corrupt() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 3,
                "futureSettings": {"pi": {"binary": "/bin/newer"}}
            }),
        );
        let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let store = LaunchStore::open(tmp.path());
        assert_eq!(store.get(HarnessId::Pi), StoredLaunch::default());
        let change = patch(json!({}));
        let outcome = store.update(HarnessId::Pi, &change, |_| Ok::<(), &'static str>(()));
        assert!(matches!(outcome.result, Err(UpdateError::Io(_))));
        assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
        assert!(!tmp.path().join(format!("{FILE_NAME}.bad")).exists());
    }

    #[test]
    fn one_bad_agent_entry_is_left_out_and_the_original_file_survives_a_write() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {
                    "pi": {
                        "args": "--safe",
                        "env": [{"name": "TOKEN", "value": "secret"}]
                    },
                    "claude-code": {"binary": 7},
                    "codex": {"args": "--codex"}
                }
            }),
        );
        let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let store = LaunchStore::open(tmp.path());
        let pi = store.get(HarnessId::Pi);
        assert_eq!(pi.args.as_deref(), Some("--safe"));
        assert_eq!(pi.env.len(), 1);
        assert!(pi.env[0].secret);
        assert_eq!(store.get(HarnessId::Codex).args.as_deref(), Some("--codex"));
        assert_eq!(store.get(HarnessId::ClaudeCode), StoredLaunch::default());

        let change = patch(json!({}));
        store
            .update(HarnessId::Pi, &change, |_| Ok::<(), &'static str>(()))
            .result
            .unwrap();
        let disk = file_json(tmp.path());
        assert_eq!(disk["agents"]["pi"]["args"], json!("--safe"));
        assert_eq!(disk["agents"]["codex"]["args"], json!("--codex"));
        assert!(
            !disk["agents"]
                .as_object()
                .unwrap()
                .contains_key("claude-code")
        );
        assert_eq!(
            std::fs::read(tmp.path().join(format!("{FILE_NAME}.bad"))).unwrap(),
            before
        );
    }

    #[cfg(unix)]
    #[test]
    fn bad_entries_copy_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {
                    "pi": {"args": "--safe"},
                    "claude-code": {"binary": 7}
                }
            }),
        );
        let path = tmp.path().join(FILE_NAME);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let store = LaunchStore::open(tmp.path());
        let change = patch(json!({}));
        store
            .update(HarnessId::Pi, &change, |_| Ok::<(), &'static str>(()))
            .result
            .unwrap();
        let mode = std::fs::metadata(tmp.path().join(format!("{FILE_NAME}.bad")))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn repeated_corrupt_files_use_numbered_bad_names() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        std::fs::write(&path, b"first bad").unwrap();
        let _first = LaunchStore::open(tmp.path());
        std::fs::write(&path, b"second bad").unwrap();
        let _second = LaunchStore::open(tmp.path());
        assert_eq!(
            std::fs::read(tmp.path().join(format!("{FILE_NAME}.bad"))).unwrap(),
            b"first bad"
        );
        assert_eq!(
            std::fs::read(tmp.path().join(format!("{FILE_NAME}.bad.1"))).unwrap(),
            b"second bad"
        );
    }

    #[cfg(unix)]
    #[test]
    fn deleting_an_unreadable_file_allows_saving_again() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        std::fs::write(&path, br#"{"version": 1, "agents": {}}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        let store = LaunchStore::open(tmp.path());
        std::fs::remove_file(&path).unwrap();
        let change = patch(json!({"args": "--new"}));
        store
            .update(HarnessId::Pi, &change, |_| Ok::<(), &'static str>(()))
            .result
            .unwrap();
        assert_eq!(
            file_json(tmp.path())["agents"]["pi"]["args"],
            json!("--new")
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
        let codex = patch(json!({"binary": "/bin/codex"}));
        let saved = store
            .update(HarnessId::Codex, &codex, |_| Ok::<(), &'static str>(()))
            .result;
        let change = patch(json!({"binary": "/bin/new"}));
        let updated = store
            .update(HarnessId::Codex, &change, |_| Ok::<(), &'static str>(()))
            .result;

        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(saved.is_err());
        assert!(matches!(updated, Err(UpdateError::Io(_))));
        assert_eq!(store.get(HarnessId::Codex), StoredLaunch::default());
        assert_eq!(std::fs::read(&path).unwrap(), original.to_vec());

        store
            .update(HarnessId::Codex, &codex, |_| Ok::<(), &'static str>(()))
            .result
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
        let codex = patch(json!({"binary": "/bin/codex"}));
        let saved = store
            .update(HarnessId::Codex, &codex, |_| Ok::<(), &'static str>(()))
            .result;
        let change = patch(json!({"binary": "/bin/new"}));
        let updated = store
            .update(HarnessId::Codex, &change, |_| Ok::<(), &'static str>(()))
            .result;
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
            matches!(outcome.result, Err(UpdateError::Patch(PatchError::Changed(name))) if name == "Token")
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
                outcome.result,
                Err(UpdateError::Patch(PatchError::ValueNeeded(ref needed))) if needed == name
            ));
        }
        let change = patch(
            json!({"env": {"put": [{"name": "B", "was": "A", "secret": false}]}}),
        );
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        assert!(matches!(
            outcome.result,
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
            matches!(outcome.result, Err(UpdateError::Patch(PatchError::Changed(name))) if name == "B")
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
            matches!(outcome.result, Err(UpdateError::Patch(PatchError::Duplicate(name))) if name == "TOKEN")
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
        assert!(matches!(outcome.result, Err(UpdateError::Check("stop"))));
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );

        store
            .update(id, &change, |_| Ok::<(), &'static str>(()))
            .result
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
        assert!(outcome.result.is_err());
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );
    }

    struct FailingStore;

    impl SecretStore for FailingStore {
        fn get(&self, _: &str, _: &str) -> std::io::Result<Option<String>> {
            Err(std::io::Error::other("the secret store is locked"))
        }

        fn set(&self, _: &str, _: &str, _: &str) -> std::io::Result<()> {
            Err(std::io::Error::other("the secret store is locked"))
        }

        fn delete(&self, _: &str, _: &str) -> std::io::Result<()> {
            Err(std::io::Error::other("the secret store is locked"))
        }
    }

    fn raw_file(root: &Path) -> String {
        std::fs::read_to_string(root.join(FILE_NAME)).unwrap()
    }

    #[test]
    fn secret_values_move_out_of_the_file_and_come_back_from_the_store() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"env": [
                    {"name": "PLAIN", "value": "plain-value-1234", "secret": false},
                    {"name": "TOKEN", "value": "moved-secret-1234", "secret": true},
                    {"name": "TOKEN", "value": "duplicate-secret-1234", "secret": true}
                ]}}
            }),
        );
        let secrets = Arc::new(secrets::MemoryStore::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        assert_eq!(
            store.get(HarnessId::Pi).env,
            vec![
                var("PLAIN", "plain-value-1234", false),
                var("TOKEN", "moved-secret-1234", true),
                var("TOKEN", "duplicate-secret-1234", true)
            ]
        );
        assert_eq!(
            secrets.value("pi", "TOKEN").as_deref(),
            Some("moved-secret-1234")
        );
        assert!(!raw_file(tmp.path()).contains("moved-secret-1234"));
        let disk = file_json(tmp.path());
        assert_eq!(disk["agents"]["pi"]["env"][0]["value"], json!("plain-value-1234"));
        assert_eq!(
            disk["agents"]["pi"]["env"][1],
            json!({"name": "TOKEN", "secret": true})
        );
        assert_eq!(
            disk["agents"]["pi"]["env"][2]["value"],
            json!("duplicate-secret-1234")
        );
        let reopened = LaunchStore::open_with(tmp.path(), secrets);
        assert_eq!(reopened.get(HarnessId::Pi), store.get(HarnessId::Pi));
    }

    #[test]
    fn a_secret_stays_in_the_file_when_the_store_cant_take_it() {
        let tmp = tempfile::tempdir().unwrap();
        let secret = "kept-in-file-secret-1234";
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"env": [{"name": "TOKEN", "value": secret, "secret": true}]}}
            }),
        );
        let before = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        let (store, log) = logged(|| {
            let store = LaunchStore::open_with(tmp.path(), Arc::new(FailingStore));
            store.get(HarnessId::Pi);
            store
        });
        assert_eq!(store.get(HarnessId::Pi).env, vec![var("TOKEN", secret, true)]);
        assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
        assert!(log.contains("stays in the launch settings file"), "{log}");
        assert!(!log.contains(secret), "{log}");

        let change = patch(
            json!({"env": {"put": [{"name": "OTHER", "value": "new-secret-1234", "secret": true}]}}),
        );
        let outcome = store.update(HarnessId::Pi, &change, |_| Ok::<(), &'static str>(()));
        assert!(matches!(
            outcome.result,
            Err(UpdateError::Store(ref name, _)) if name == "OTHER"
        ));
        assert_eq!(std::fs::read(tmp.path().join(FILE_NAME)).unwrap(), before);
        assert_eq!(store.get(HarnessId::Pi).env, vec![var("TOKEN", secret, true)]);

        update(&store, HarnessId::Pi, json!({"args": "--other"}));
        let disk = file_json(tmp.path());
        assert_eq!(disk["agents"]["pi"]["env"][0]["value"], json!(secret));
        assert!(!raw_file(tmp.path()).contains("new-secret-1234"));
    }

    #[derive(Default)]
    struct Refusing {
        inner: secrets::MemoryStore,
        get: Mutex<BTreeSet<String>>,
        set: Mutex<BTreeSet<String>>,
        delete: Mutex<BTreeSet<String>>,
    }

    impl Refusing {
        fn refuse(list: &Mutex<BTreeSet<String>>, names: &[&str]) {
            *lock(list) = names.iter().map(|name| name.to_string()).collect();
        }

        fn check(list: &Mutex<BTreeSet<String>>, name: &str) -> std::io::Result<()> {
            if lock(list).contains(name) {
                return Err(std::io::Error::other("the secret store is locked"));
            }
            Ok(())
        }
    }

    impl SecretStore for Refusing {
        fn get(&self, agent: &str, name: &str) -> std::io::Result<Option<String>> {
            Self::check(&self.get, name)?;
            self.inner.get(agent, name)
        }

        fn set(&self, agent: &str, name: &str, value: &str) -> std::io::Result<()> {
            Self::check(&self.set, name)?;
            self.inner.set(agent, name, value)
        }

        fn delete(&self, agent: &str, name: &str) -> std::io::Result<()> {
            Self::check(&self.delete, name)?;
            self.inner.delete(agent, name)
        }
    }

    #[test]
    fn a_refused_secret_fails_the_save_and_takes_back_what_it_wrote() {
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(Refusing::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "OLD", "value": "old-secret-1234", "secret": true}]}}),
        );
        let before_memory = store.get(id);
        let before_disk = std::fs::read(tmp.path().join(FILE_NAME)).unwrap();
        Refusing::refuse(&secrets.set, &["REFUSED"]);
        let change = patch(json!({"env": {"put": [
            {"name": "OLD", "value": "changed-secret-1234", "secret": true},
            {"name": "ADDED", "value": "added-secret-1234", "secret": true},
            {"name": "REFUSED", "value": "refused-secret-1234", "secret": true}
        ]}}));
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        assert!(matches!(
            outcome.result,
            Err(UpdateError::Store(ref name, _)) if name == "REFUSED"
        ));
        assert_eq!(
            secrets.inner.value("pi", "OLD").as_deref(),
            Some("old-secret-1234")
        );
        assert_eq!(secrets.inner.value("pi", "ADDED"), None);
        assert_eq!(secrets.inner.value("pi", "REFUSED"), None);
        assert_eq!(store.get(id), before_memory);
        assert_eq!(
            std::fs::read(tmp.path().join(FILE_NAME)).unwrap(),
            before_disk
        );
    }

    #[test]
    fn files_are_saved_as_version_2_and_version_1_files_still_read() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"args": "--v1", "env": [
                    {"name": "TOKEN", "value": "version-one-secret", "secret": true}
                ]}}
            }),
        );
        let secrets = Arc::new(secrets::MemoryStore::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        assert_eq!(store.get(HarnessId::Pi).args.as_deref(), Some("--v1"));
        let disk = file_json(tmp.path());
        assert_eq!(disk["version"], json!(2));
        assert_eq!(
            disk["agents"]["pi"]["env"][0],
            json!({"name": "TOKEN", "secret": true})
        );
        let reopened = LaunchStore::open_with(tmp.path(), secrets);
        assert_eq!(reopened.get(HarnessId::Pi), store.get(HarnessId::Pi));
        assert_eq!(reopened.file(HarnessId::Pi), None);
    }

    #[test]
    fn a_secret_the_store_cant_give_back_is_marked_and_kept_until_entered_again() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"env": [{"name": "TOKEN", "secret": true}]}}
            }),
        );
        let secrets = Arc::new(secrets::MemoryStore::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        assert_eq!(store.get(id).env[0].kept, Kept::Unreadable);
        update(&store, id, json!({"args": "--other"}));
        assert_eq!(
            file_json(tmp.path())["agents"]["pi"]["env"],
            json!([{"name": "TOKEN", "secret": true}])
        );
        let rename = patch(json!({"env": {"put": [{"name": "NEW", "was": "TOKEN", "secret": true}]}}));
        let outcome = store.update(id, &rename, |_| Ok::<(), &'static str>(()));
        assert!(matches!(
            outcome.result,
            Err(UpdateError::Patch(PatchError::ValueNeeded(name))) if name == "NEW"
        ));
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "TOKEN", "value": "entered-again-1234", "secret": true}]}}),
        );
        assert_eq!(store.get(id).env[0].kept, Kept::Store);
        assert_eq!(
            secrets.value("pi", "TOKEN").as_deref(),
            Some("entered-again-1234")
        );
    }

    #[test]
    fn saving_renaming_and_removing_secrets_keep_the_store_in_step() {
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(secrets::MemoryStore::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        let secret = "saved-secret-1234";
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "TOKEN", "value": secret, "secret": true}]}}),
        );
        assert_eq!(secrets.value("pi", "TOKEN").as_deref(), Some(secret));
        assert!(!raw_file(tmp.path()).contains(secret));

        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "NEW_TOKEN", "was": "TOKEN", "secret": true}]}}),
        );
        assert_eq!(secrets.value("pi", "NEW_TOKEN").as_deref(), Some(secret));
        assert_eq!(secrets.value("pi", "TOKEN"), None);

        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "NEW_TOKEN", "value": "now-plain-1234", "secret": false}]}}),
        );
        assert_eq!(secrets.len(), 0);
        assert!(raw_file(tmp.path()).contains("now-plain-1234"));

        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "NEW_TOKEN", "secret": true}]}}),
        );
        assert_eq!(
            secrets.value("pi", "NEW_TOKEN").as_deref(),
            Some("now-plain-1234")
        );
        assert!(!raw_file(tmp.path()).contains("now-plain-1234"));

        store.remove(id).result.unwrap();
        assert_eq!(secrets.len(), 0);
    }

    #[derive(Default)]
    struct DeleteLocked {
        inner: secrets::MemoryStore,
        locked: std::sync::atomic::AtomicBool,
    }

    impl SecretStore for DeleteLocked {
        fn get(&self, agent: &str, name: &str) -> std::io::Result<Option<String>> {
            self.inner.get(agent, name)
        }

        fn set(&self, agent: &str, name: &str, value: &str) -> std::io::Result<()> {
            self.inner.set(agent, name, value)
        }

        fn delete(&self, agent: &str, name: &str) -> std::io::Result<()> {
            if self.locked.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(std::io::Error::other("the secret store is locked"));
            }
            self.inner.delete(agent, name)
        }
    }

    #[test]
    fn removing_an_agent_fails_while_its_secrets_cant_be_deleted() {
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(DeleteLocked::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        update(
            &store,
            id,
            json!({"env": {"put": [
                {"name": "TOKEN", "value": "kept-secret-1234", "secret": true},
                {"name": "OTHER", "value": "other-secret-1234", "secret": true}
            ]}}),
        );
        secrets.locked.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(store.remove(id).result.is_err());
        assert_eq!(
            secrets.inner.value("pi", "TOKEN").as_deref(),
            Some("kept-secret-1234")
        );
        assert!(file_json(tmp.path())["agents"]["pi"].is_object());
        assert_eq!(store.get(id).env.len(), 2);

        secrets.locked.store(false, std::sync::atomic::Ordering::Relaxed);
        store.remove(id).result.unwrap();
        assert_eq!(secrets.inner.len(), 0);
        assert!(file_json(tmp.path())["agents"].get("pi").is_none());
    }

    #[test]
    fn a_removed_secret_that_cant_be_deleted_is_remembered_until_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(DeleteLocked::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        update(
            &store,
            id,
            json!({"env": {"put": [
                {"name": "TOKEN", "value": "removed-secret-1234", "secret": true},
                {"name": "OLD", "value": "renamed-secret-1234", "secret": true}
            ]}}),
        );
        secrets.locked.store(true, std::sync::atomic::Ordering::Relaxed);
        update(&store, id, json!({"env": {"remove": ["TOKEN"]}}));
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "NEW", "was": "OLD", "secret": true}]}}),
        );
        assert_eq!(
            file_json(tmp.path())["leftoverSecrets"],
            json!({"pi": ["OLD", "TOKEN"]})
        );
        update(&store, id, json!({"env": {"remove": ["NEW"]}}));
        assert!(store.remove(id).result.is_err());
        assert_eq!(
            secrets.inner.value("pi", "TOKEN").as_deref(),
            Some("removed-secret-1234")
        );

        secrets.locked.store(false, std::sync::atomic::Ordering::Relaxed);
        let reopened = LaunchStore::open_with(tmp.path(), secrets.clone());
        reopened.get(id);
        assert_eq!(secrets.inner.len(), 0);
        assert!(file_json(tmp.path()).get("leftoverSecrets").is_none());
        reopened.remove(id).result.unwrap();
    }

    #[test]
    fn a_leftover_is_dropped_not_deleted_when_the_name_comes_back() {
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(DeleteLocked::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "TOKEN", "value": "first-secret-1234", "secret": true}]}}),
        );
        secrets.locked.store(true, std::sync::atomic::Ordering::Relaxed);
        update(&store, id, json!({"env": {"remove": ["TOKEN"]}}));
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "TOKEN", "value": "second-secret-1234", "secret": true}]}}),
        );
        secrets.locked.store(false, std::sync::atomic::Ordering::Relaxed);
        update(&store, id, json!({"args": "--other"}));
        assert_eq!(
            secrets.inner.value("pi", "TOKEN").as_deref(),
            Some("second-secret-1234")
        );
        assert!(file_json(tmp.path()).get("leftoverSecrets").is_none());
    }

    #[test]
    fn removing_an_agent_deletes_unreadable_secrets_only_after_the_others() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 1,
                "agents": {"pi": {"env": [
                    {"name": "UNREADABLE", "secret": true},
                    {"name": "TOKEN", "secret": true}
                ]}}
            }),
        );
        let secrets = Arc::new(Refusing::default());
        secrets.inner.set("pi", "UNREADABLE", "locked-away-1234").unwrap();
        secrets.inner.set("pi", "TOKEN", "readable-secret-1234").unwrap();
        Refusing::refuse(&secrets.get, &["UNREADABLE"]);
        Refusing::refuse(&secrets.delete, &["TOKEN"]);
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        assert_eq!(store.get(id).env[0].kept, Kept::Unreadable);
        assert!(store.remove(id).result.is_err());
        assert_eq!(
            secrets.inner.value("pi", "UNREADABLE").as_deref(),
            Some("locked-away-1234")
        );
        assert_eq!(
            secrets.inner.value("pi", "TOKEN").as_deref(),
            Some("readable-secret-1234")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_save_puts_the_previous_secret_back() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let secrets = Arc::new(secrets::MemoryStore::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        update(
            &store,
            id,
            json!({"env": {"put": [{"name": "TOKEN", "value": "old-secret-1234", "secret": true}]}}),
        );
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let change = patch(json!({"env": {"put": [
            {"name": "TOKEN", "value": "new-secret-1234", "secret": true},
            {"name": "ADDED", "value": "added-secret-1234", "secret": true}
        ]}}));
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(outcome.result.is_err());
        assert_eq!(
            secrets.value("pi", "TOKEN").as_deref(),
            Some("old-secret-1234")
        );
        assert_eq!(secrets.value("pi", "ADDED"), None);
        assert_eq!(store.get(id).env, vec![var("TOKEN", "old-secret-1234", true)]);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_save_says_when_a_new_value_replaced_an_unreadable_one() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 2,
                "agents": {"pi": {"env": [{"name": "TOKEN", "secret": true}]}}
            }),
        );
        let secrets = Arc::new(secrets::MemoryStore::default());
        let store = LaunchStore::open_with(tmp.path(), secrets.clone());
        let id = HarnessId::Pi;
        assert_eq!(store.get(id).env[0].kept, Kept::Unreadable);
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let change = patch(json!({"env": {"put": [
            {"name": "TOKEN", "value": "entered-again-1234", "secret": true}
        ]}}));
        let outcome = store.update(id, &change, |_| Ok::<(), &'static str>(()));
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(
            outcome.result,
            Err(UpdateError::StoredNotSaved(ref name, _)) if name == "TOKEN"
        ));
        assert_eq!(
            secrets.value("pi", "TOKEN").as_deref(),
            Some("entered-again-1234")
        );
    }

    #[test]
    fn a_secret_kept_elsewhere_can_still_be_removed_without_the_keychain() {
        let tmp = tempfile::tempdir().unwrap();
        write_launch_file(
            tmp.path(),
            json!({
                "version": 2,
                "agents": {"pi": {"env": [
                    {"name": "TOKEN", "secret": true},
                    {"name": "OTHER", "secret": true}
                ]}}
            }),
        );
        let store =
            LaunchStore::open_with(tmp.path(), Arc::new(secrets::FileStore::new(tmp.path())));
        let id = HarnessId::Pi;
        assert_eq!(store.get(id).env[0].kept, Kept::Unreadable);
        store
            .update(id, &patch(json!({"env": {"remove": ["TOKEN"]}})), |_| {
                Ok::<(), &'static str>(())
            })
            .result
            .unwrap();
        assert!(file_json(tmp.path()).get("leftoverSecrets").is_none());
        store.remove(id).result.unwrap();
        assert!(file_json(tmp.path())["agents"].get("pi").is_none());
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
