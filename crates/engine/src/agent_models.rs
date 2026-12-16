use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use zeron_proto::{HarnessId, Model};

use crate::model_presets;

const FILE_NAME: &str = "agent-models.json";
const VERSION: u32 = 1;
const MAX_ID: usize = 256;
const MAX_LABEL: usize = 64;
const MAX_CUSTOM: usize = 50;
const MAX_IDS: usize = 500;

type Extra = serde_json::Map<String, serde_json::Value>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn supports_custom(id: HarnessId) -> bool {
    matches!(id, HarnessId::ClaudeCode | HarnessId::Codex)
}

fn effort_preset_views(id: HarnessId) -> Vec<PresetView> {
    if !supports_custom(id) {
        return vec![];
    }
    model_presets::effort_presets()
        .iter()
        .map(|(id, label)| PresetView {
            id: *id,
            label: *label,
            option_id: None,
        })
        .collect()
}

fn option_preset_views(id: HarnessId) -> Vec<PresetView> {
    model_presets::option_presets(id)
        .iter()
        .map(|(id, label)| PresetView {
            id: *id,
            label: *label,
            option_id: model_presets::option(*id).map(|option| option.id),
        })
        .collect()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StoredModels {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<CustomModel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub order: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub favorites: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

impl StoredModels {
    fn is_empty(&self) -> bool {
        self.default.is_none()
            && self.custom.is_empty()
            && self.order.is_empty()
            && self.hidden.is_empty()
            && self.favorites.is_empty()
            && self.extra.is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UsageFallback {
    pub harness: String,
    pub model: String,
    #[serde(flatten)]
    pub extra: Extra,
}

impl UsageFallback {
    pub fn new(harness: String, model: String) -> Self {
        Self {
            harness,
            model,
            extra: Extra::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageFallbackView {
    pub usage_fallback: Option<UsageFallback>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<FileState>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct CustomModel {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(flatten)]
    pub extra: Extra,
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

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ModelsPatch {
    #[serde(default, deserialize_with = "absent_null_or_string")]
    pub default: Option<Option<String>>,
    #[serde(default)]
    pub custom: Option<CustomPatch>,
    #[serde(default)]
    pub order: Option<Vec<String>>,
    #[serde(default)]
    pub hidden: Option<HiddenPatch>,
    #[serde(default)]
    pub favorite: Option<Vec<FavoritePatch>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CustomPatch {
    #[serde(default)]
    pub put: Vec<CustomPut>,
    #[serde(default)]
    pub remove: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CustomPut {
    pub id: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub efforts: Option<Vec<String>>,
    #[serde(default)]
    pub options: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct HiddenPatch {
    #[serde(default)]
    pub add: Vec<String>,
    #[serde(default)]
    pub remove: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FavoritePatch {
    pub id: String,
    pub favorite: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct FieldError {
    field: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    code: &'static str,
}

impl FieldError {
    fn new(field: &'static str, id: Option<&str>, code: &'static str) -> Self {
        Self {
            field,
            id: id.map(str::to_string),
            code,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    Newer,
    Unreadable,
    Reset,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModelsView {
    custom_supported: bool,
    default: Option<String>,
    custom: Vec<CustomView>,
    order: Vec<String>,
    hidden: Vec<String>,
    favorites: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    custom_efforts: Vec<PresetView>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    custom_options: Vec<PresetView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<FileState>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
struct CustomView {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    efforts: Vec<String>,
    options: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct PresetView {
    id: &'static str,
    label: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    option_id: Option<String>,
}

#[derive(Default)]
struct State {
    agents: BTreeMap<String, StoredModels>,
    usage_fallback: Option<UsageFallback>,
    extra: Extra,
    write_blocked: bool,
    file: Option<FileState>,
    bad_entries: BTreeSet<String>,
    bad_entries_kept: bool,
    reset_all: bool,
    saved_since_reset: BTreeSet<String>,
    usage_fallback_saved_since_reset: bool,
}

#[derive(Deserialize)]
struct Envelope {
    version: u32,
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(default)]
    agents: BTreeMap<String, serde_json::Value>,
    #[serde(flatten)]
    extra: Extra,
}

#[derive(Serialize)]
struct FileRef<'a> {
    version: u32,
    agents: &'a BTreeMap<String, StoredModels>,
    #[serde(rename = "usageFallback", skip_serializing_if = "Option::is_none")]
    usage_fallback: Option<&'a UsageFallback>,
    #[serde(flatten)]
    extra: &'a Extra,
}

struct Parsed {
    agents: BTreeMap<String, StoredModels>,
    usage_fallback: Option<UsageFallback>,
    extra: Extra,
    bad_entries: BTreeSet<String>,
}

enum Parse {
    Current(Parsed),
    Newer,
    Corrupt,
}

pub struct AgentModels {
    path: PathBuf,
    state: Mutex<State>,
}

impl AgentModels {
    pub fn shared(data_dir: &Path) -> Arc<Self> {
        static SHARED: std::sync::OnceLock<Mutex<HashMap<PathBuf, Arc<AgentModels>>>> =
            std::sync::OnceLock::new();
        lock(SHARED.get_or_init(Default::default))
            .entry(data_dir.to_path_buf())
            .or_insert_with(|| Arc::new(Self::open(data_dir)))
            .clone()
    }

    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE_NAME);
        let state = match std::fs::read(&path) {
            Ok(bytes) => match parse(&bytes) {
                Parse::Current(parsed) => State {
                    agents: parsed.agents,
                    usage_fallback: parsed.usage_fallback,
                    extra: parsed.extra,
                    bad_entries: parsed.bad_entries,
                    ..Default::default()
                },
                Parse::Newer => {
                    tracing::warn!("agent model settings were saved by a newer Zeron");
                    State {
                        write_blocked: true,
                        file: Some(FileState::Newer),
                        ..Default::default()
                    }
                }
                Parse::Corrupt => match move_aside(&path, &bad_path(&path)) {
                    Ok(()) => {
                        tracing::warn!("agent model settings did not parse and were moved aside");
                        State {
                            reset_all: true,
                            ..Default::default()
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            "agent model settings did not parse and could not be moved aside"
                        );
                        State {
                            write_blocked: true,
                            file: Some(FileState::Unreadable),
                            ..Default::default()
                        }
                    }
                },
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(error) => {
                tracing::warn!(%error, "agent model settings could not be read");
                State {
                    write_blocked: true,
                    file: Some(FileState::Unreadable),
                    ..Default::default()
                }
            }
        };
        Self {
            path,
            state: Mutex::new(state),
        }
    }

    pub fn get(&self, id: HarnessId) -> StoredModels {
        lock(&self.state)
            .agents
            .get(id.as_str())
            .cloned()
            .unwrap_or_default()
    }

    pub fn view(&self, id: HarnessId) -> ModelsView {
        let state = lock(&self.state);
        let stored = state.agents.get(id.as_str()).cloned().unwrap_or_default();
        let file = if state.write_blocked {
            state.file
        } else if state.bad_entries.contains(id.as_str())
            || (state.reset_all && !state.saved_since_reset.contains(id.as_str()))
        {
            Some(FileState::Reset)
        } else {
            None
        };
        ModelsView {
            custom_supported: supports_custom(id),
            default: stored.default,
            custom: stored
                .custom
                .into_iter()
                .map(|custom| CustomView {
                    id: custom.id,
                    label: custom.label,
                    efforts: model_presets::canonical_efforts(&custom.efforts),
                    options: model_presets::canonical_options(id, &custom.options),
                })
                .collect(),
            order: stored.order,
            hidden: stored.hidden,
            favorites: stored.favorites,
            custom_efforts: effort_preset_views(id),
            custom_options: option_preset_views(id),
            file,
        }
    }

    pub fn set(&self, id: HarnessId, patch: &ModelsPatch) -> Result<(), Vec<FieldError>> {
        if patch.custom.is_some() && !supports_custom(id) {
            return Err(vec![FieldError::new("custom", None, "unsupported")]);
        }
        let mut state = lock(&self.state);
        retry_read(&self.path, &mut state).map_err(|error| vec![io_error(&error)])?;
        let current = state.agents.get(id.as_str()).cloned().unwrap_or_default();
        let next = apply_patch(id, current, patch)?;
        let mut agents = state.agents.clone();
        if next.is_empty() {
            agents.remove(id.as_str());
        } else {
            agents.insert(id.as_str().to_string(), next);
        }
        let written = (|| {
            if !state.bad_entries.is_empty() && !state.bad_entries_kept {
                match copy_aside(&self.path, &bad_path(&self.path)) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error);
                    }
                    _ => {}
                }
            }
            write_file(&self.path, &agents, state.usage_fallback.as_ref(), &state.extra)
        })();
        written.map_err(|error| vec![io_error(&error)])?;
        state.agents = agents;
        state.file = None;
        state.bad_entries.remove(id.as_str());
        state.bad_entries_kept = true;
        state.saved_since_reset.insert(id.as_str().to_string());
        Ok(())
    }

    pub fn usage_fallback(&self) -> Option<UsageFallback> {
        lock(&self.state).usage_fallback.clone()
    }

    pub fn usage_fallback_view(&self) -> UsageFallbackView {
        let state = lock(&self.state);
        UsageFallbackView {
            usage_fallback: state.usage_fallback.clone(),
            file: if state.write_blocked {
                state.file
            } else if state.reset_all && !state.usage_fallback_saved_since_reset {
                Some(FileState::Reset)
            } else {
                None
            },
        }
    }

    pub fn set_usage_fallback(
        &self,
        fallback: Option<UsageFallback>,
    ) -> Result<(), Vec<FieldError>> {
        if let Some(fallback) = &fallback {
            let mut errors = Vec::new();
            if let Err(code) = check_harness_key(&fallback.harness) {
                errors.push(FieldError::new("fallback", Some(&fallback.harness), code));
            }
            if let Err(code) = check_id(&fallback.model) {
                errors.push(FieldError::new("fallback", Some(&fallback.model), code));
            }
            if !errors.is_empty() {
                return Err(errors);
            }
        }
        let mut state = lock(&self.state);
        retry_read(&self.path, &mut state).map_err(|error| vec![io_error(&error)])?;
        let mut extra = state.extra.clone();
        extra.remove("usageFallback");
        let written = (|| {
            if !state.bad_entries.is_empty() && !state.bad_entries_kept {
                match copy_aside(&self.path, &bad_path(&self.path)) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error);
                    }
                    _ => {}
                }
            }
            write_file(&self.path, &state.agents, fallback.as_ref(), &extra)
        })();
        written.map_err(|error| vec![io_error(&error)])?;
        state.usage_fallback = fallback;
        state.extra = extra;
        state.file = None;
        state.usage_fallback_saved_since_reset = true;
        state.bad_entries_kept = true;
        Ok(())
    }

    pub fn apply(&self, id: HarnessId, models: Vec<Model>) -> Vec<Model> {
        apply(id, models, &self.get(id))
    }
}

fn io_error(error: &std::io::Error) -> FieldError {
    let code = if error.kind() == std::io::ErrorKind::Unsupported {
        "newer_file"
    } else {
        "couldnt_save"
    };
    FieldError::new("file", None, code)
}

pub fn apply(id: HarnessId, mut models: Vec<Model>, stored: &StoredModels) -> Vec<Model> {
    if supports_custom(id) {
        let first = models
            .first()
            .map(|model| (model.reasoning_levels.clone(), model.options.clone()));
        for custom in &stored.custom {
            if check_custom_id(&custom.id).is_err()
                || models.iter().any(|model| model.id == custom.id)
            {
                continue;
            }
            let label = custom
                .label
                .as_deref()
                .filter(|label| check_label(label).is_ok())
                .unwrap_or(&custom.id);
            let reasoning_levels = if custom.efforts.is_empty() {
                first.as_ref().map(|(levels, _)| levels.clone()).unwrap_or_default()
            } else {
                model_presets::canonical_efforts(&custom.efforts)
                    .iter()
                    .filter_map(|name| model_presets::effort(name))
                    .collect()
            };
            let options = if custom.options.is_empty() {
                first.as_ref().map(|(_, options)| options.clone()).unwrap_or_default()
            } else {
                model_presets::canonical_options(id, &custom.options)
                    .iter()
                    .filter_map(|name| model_presets::option(name))
                    .collect()
            };
            models.push(Model {
                id: custom.id.clone(),
                label: label.to_string(),
                description: None,
                provider: None,
                reasoning_levels,
                options,
                default: false,
            });
        }
    }
    if !stored.order.is_empty() {
        let rank = |model: &Model| {
            stored
                .order
                .iter()
                .position(|id| *id == model.id)
                .unwrap_or(usize::MAX)
        };
        models.sort_by_key(rank);
    }
    models
}

pub fn listed_default(stored: &StoredModels, models: &[Model]) -> Option<String> {
    stored
        .default
        .clone()
        .filter(|default| models.iter().any(|model| model.id == *default))
}

pub fn listed_custom(id: HarnessId, stored: &StoredModels, models: &[Model]) -> Vec<String> {
    if !supports_custom(id) {
        return vec![];
    }
    stored
        .custom
        .iter()
        .filter(|custom| models.iter().any(|model| model.id == custom.id))
        .map(|custom| custom.id.clone())
        .collect()
}

pub fn listed_hidden(id: HarnessId, stored: &StoredModels, models: &[Model]) -> Vec<String> {
    let custom = listed_custom(id, stored, models);
    stored
        .hidden
        .iter()
        .filter(|hidden| !custom.contains(hidden) && models.iter().any(|model| model.id == **hidden))
        .cloned()
        .collect()
}

pub fn listed_favorites(stored: &StoredModels, models: &[Model]) -> Vec<String> {
    stored
        .favorites
        .iter()
        .filter(|favorite| models.iter().any(|model| model.id == **favorite))
        .cloned()
        .collect()
}

fn check_id(id: &str) -> Result<(), &'static str> {
    if id.trim().is_empty() {
        Err("empty")
    } else if id.len() > MAX_ID {
        Err("too_long")
    } else if id.chars().any(char::is_control) {
        Err("control")
    } else {
        Ok(())
    }
}

fn check_harness_key(id: &str) -> Result<(), &'static str> {
    check_id(id)?;
    if id.contains('/') {
        Err("slash")
    } else {
        Ok(())
    }
}

fn check_custom_id(id: &str) -> Result<(), &'static str> {
    check_id(id)?;
    if id != id.trim() {
        Err("spaces")
    } else if id.starts_with('-') {
        Err("dash")
    } else {
        Ok(())
    }
}

fn check_label(label: &str) -> Result<(), &'static str> {
    if label.chars().any(char::is_control) {
        Err("label_control")
    } else if label.trim().chars().count() > MAX_LABEL {
        Err("label_too_long")
    } else {
        Ok(())
    }
}

fn check_efforts(names: &[String]) -> Result<Vec<String>, &'static str> {
    if names.len() > model_presets::MAX_EFFORTS {
        return Err("too_many_efforts");
    }
    let mut seen = HashSet::new();
    for name in names {
        if model_presets::effort(name).is_none() {
            return Err("unknown_effort");
        }
        if !seen.insert(name.as_str()) {
            return Err("duplicate_effort");
        }
    }
    Ok(model_presets::canonical_efforts(names))
}

fn check_options(id: HarnessId, names: &[String]) -> Result<Vec<String>, &'static str> {
    if names.len() > model_presets::MAX_OPTIONS {
        return Err("too_many_options");
    }
    let mut seen = HashSet::new();
    let mut option_ids = HashSet::new();
    for name in names {
        let Some(option) = model_presets::option(name) else {
            return Err("unknown_option");
        };
        if !model_presets::supports_option(id, name) {
            return Err("unsupported_option");
        }
        if !seen.insert(name.as_str()) || !option_ids.insert(option.id) {
            return Err("duplicate_option");
        }
    }
    Ok(model_presets::canonical_options(id, names))
}

fn apply_patch(
    harness: HarnessId,
    mut stored: StoredModels,
    patch: &ModelsPatch,
) -> Result<StoredModels, Vec<FieldError>> {
    let mut errors = Vec::new();
    if let Some(custom) = &patch.custom {
        for id in &custom.remove {
            let id = id.trim();
            let before = stored.custom.len();
            stored.custom.retain(|entry| entry.id != id);
            if stored.custom.len() == before {
                continue;
            }
            stored.order.retain(|entry| entry != id);
            stored.hidden.retain(|entry| entry != id);
            stored.favorites.retain(|entry| entry != id);
            if stored.default.as_deref() == Some(id) {
                stored.default = None;
            }
        }
        let mut seen = HashSet::new();
        for put in &custom.put {
            let id = put.id.trim();
            if let Err(code) = check_custom_id(id) {
                errors.push(FieldError::new("custom", Some(id), code));
                continue;
            }
            if !seen.insert(id) {
                errors.push(FieldError::new("custom", Some(id), "duplicate"));
                continue;
            }
            let label = put.label.as_deref().map(str::trim).filter(|label| !label.is_empty());
            if let Some(label) = label
                && let Err(code) = check_label(label)
            {
                errors.push(FieldError::new("custom", Some(id), code));
                continue;
            }
            let efforts = match &put.efforts {
                Some(names) => match check_efforts(names) {
                    Ok(names) => Some(names),
                    Err(code) => {
                        errors.push(FieldError::new("custom", Some(id), code));
                        continue;
                    }
                },
                None => None,
            };
            let options = match &put.options {
                Some(names) => match check_options(harness, names) {
                    Ok(names) => Some(names),
                    Err(code) => {
                        errors.push(FieldError::new("custom", Some(id), code));
                        continue;
                    }
                },
                None => None,
            };
            match stored.custom.iter_mut().find(|entry| entry.id == id) {
                Some(entry) => {
                    entry.label = label.map(str::to_string);
                    if let Some(efforts) = efforts {
                        entry.efforts = efforts;
                    }
                    if let Some(options) = options {
                        entry.options = options;
                    }
                }
                None => stored.custom.push(CustomModel {
                    id: id.to_string(),
                    label: label.map(str::to_string),
                    efforts: efforts.unwrap_or_default(),
                    options: options.unwrap_or_default(),
                    extra: Extra::new(),
                }),
            }
        }
        if stored.custom.len() > MAX_CUSTOM {
            errors.push(FieldError::new("custom", None, "too_many"));
        }
    }
    if let Some(order) = &patch.order {
        let mut seen = HashSet::new();
        for id in order {
            if let Err(code) = check_id(id) {
                errors.push(FieldError::new("order", Some(id), code));
            } else if !seen.insert(id.as_str()) {
                errors.push(FieldError::new("order", Some(id), "duplicate"));
            }
        }
        if order.len() > MAX_IDS {
            errors.push(FieldError::new("order", None, "too_many"));
        }
        stored.order = order.clone();
    }
    if let Some(hidden) = &patch.hidden {
        for id in &hidden.remove {
            stored.hidden.retain(|entry| entry != id);
        }
        for id in &hidden.add {
            if let Err(code) = check_id(id) {
                errors.push(FieldError::new("hidden", Some(id), code));
            } else if !stored.hidden.contains(id) {
                stored.hidden.push(id.clone());
            }
        }
        if stored.hidden.len() > MAX_IDS {
            errors.push(FieldError::new("hidden", None, "too_many"));
        }
    }
    if let Some(favorites) = &patch.favorite {
        for change in favorites {
            if let Err(code) = check_id(&change.id) {
                errors.push(FieldError::new("favorite", Some(&change.id), code));
                continue;
            }
            let at = stored.favorites.iter().position(|id| id == &change.id);
            match (change.favorite, at) {
                (true, None) => stored.favorites.push(change.id.clone()),
                (false, Some(index)) => {
                    stored.favorites.remove(index);
                }
                _ => {}
            }
        }
        if stored.favorites.len() > MAX_IDS {
            errors.push(FieldError::new("favorite", None, "too_many"));
        }
    }
    if let Some(default) = &patch.default {
        match default {
            Some(id) if id.is_empty() => stored.default = None,
            Some(id) => match check_id(id) {
                Ok(()) => stored.default = Some(id.clone()),
                Err(code) => errors.push(FieldError::new("default", Some(id), code)),
            },
            None => stored.default = None,
        }
    }
    if let Some(default) = &stored.default
        && stored.hidden.contains(default)
    {
        errors.push(FieldError::new("default", Some(default), "hidden"));
    }
    if errors.is_empty() {
        Ok(stored)
    } else {
        Err(errors)
    }
}

fn parse(bytes: &[u8]) -> Parse {
    let Ok(envelope) = serde_json::from_slice::<Envelope>(bytes) else {
        return Parse::Corrupt;
    };
    if envelope.version > VERSION {
        return Parse::Newer;
    }
    let Ok(RawFile { agents: raw, mut extra }) = serde_json::from_slice::<RawFile>(bytes) else {
        return Parse::Corrupt;
    };
    extra.remove("version");
    let raw_fallback = extra.remove("usageFallback");
    let mut usage_fallback = None;
    if let Some(raw) = raw_fallback {
        match serde_json::from_value::<UsageFallback>(raw.clone()) {
            Ok(fallback)
                if check_harness_key(&fallback.harness).is_ok() && check_id(&fallback.model).is_ok() =>
            {
                usage_fallback = Some(fallback);
            }
            _ => {
                extra.insert("usageFallback".into(), raw);
            }
        }
    }
    let mut agents = BTreeMap::new();
    let mut bad_entries = BTreeSet::new();
    for (agent, value) in raw {
        match serde_json::from_value::<StoredModels>(value) {
            Ok(stored) => {
                agents.insert(agent, stored);
            }
            Err(error) => {
                tracing::warn!(
                    agent,
                    class = ?error.classify(),
                    "an agent model settings entry was left out"
                );
                bad_entries.insert(agent);
            }
        }
    }
    Parse::Current(Parsed {
        agents,
        usage_fallback,
        extra,
        bad_entries,
    })
}

fn retry_read(path: &Path, state: &mut State) -> std::io::Result<()> {
    if !state.write_blocked {
        return Ok(());
    }
    let parsed = match std::fs::read(path) {
        Ok(bytes) => parse(&bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            *state = State::default();
            return Ok(());
        }
        Err(error) => {
            state.file = Some(FileState::Unreadable);
            return Err(error);
        }
    };
    match parsed {
        Parse::Current(parsed) => {
            *state = State {
                agents: parsed.agents,
                usage_fallback: parsed.usage_fallback,
                extra: parsed.extra,
                bad_entries: parsed.bad_entries,
                ..Default::default()
            };
            Ok(())
        }
        Parse::Newer => {
            state.file = Some(FileState::Newer);
            Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "agent model settings were saved by a newer Zeron",
            ))
        }
        Parse::Corrupt => {
            state.file = Some(FileState::Unreadable);
            Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "agent model settings could not be parsed",
            ))
        }
    }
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

fn owner_only(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn move_aside(path: &Path, bad: &Path) -> std::io::Result<()> {
    owner_only(path)?;
    std::fs::rename(path, bad)
}

fn copy_aside(path: &Path, bad: &Path) -> std::io::Result<()> {
    std::fs::copy(path, bad)?;
    owner_only(bad)
}

fn write_file(
    path: &Path,
    agents: &BTreeMap<String, StoredModels>,
    usage_fallback: Option<&UsageFallback>,
    extra: &Extra,
) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("agent models path has no parent"))?;
    std::fs::create_dir_all(parent)?;
    let mut builder = tempfile::Builder::new();
    builder.prefix(".agent-models-").suffix(".tmp");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o600));
    }
    let mut temp = builder.tempfile_in(parent)?;
    let mut bytes = serde_json::to_vec_pretty(&FileRef {
        version: VERSION,
        agents,
        usage_fallback,
        extra,
    })
    .map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
#[path = "agent_models_tests.rs"]
mod tests;
