use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use zeron_proto::{HarnessId, Model};

use crate::hosted_models::AppliedModels;
use crate::model_presets;
use crate::settings_file::{lock, text_patch};

pub(crate) const FILE_NAME: &str = "agent-models.json";
const VERSION: u32 = 1;
const MAX_ID: usize = 256;
const MAX_LABEL: usize = 64;
const MAX_CUSTOM: usize = 50;
const MAX_IDS: usize = 500;

fn supports_custom(id: HarnessId) -> bool {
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
    default: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    custom: Vec<CustomModel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    order: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hidden: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    favorites: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct UsageFallback {
    harness: String,
    model: String,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UsageFallbackView {
    usage_fallback: Option<UsageFallback>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct CustomModel {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    efforts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    options: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ModelsPatch {
    #[serde(default, deserialize_with = "text_patch")]
    default: Option<Option<String>>,
    #[serde(default)]
    custom: Option<CustomPatch>,
    #[serde(default)]
    order: Option<Vec<String>>,
    #[serde(default)]
    hidden: Option<HiddenPatch>,
    #[serde(default)]
    favorite: Option<Vec<FavoritePatch>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct CustomPatch {
    #[serde(default)]
    put: Vec<CustomPut>,
    #[serde(default)]
    remove: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct CustomPut {
    id: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    efforts: Option<Vec<String>>,
    #[serde(default)]
    options: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct HiddenPatch {
    #[serde(default)]
    add: Vec<String>,
    #[serde(default)]
    remove: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct FavoritePatch {
    id: String,
    favorite: bool,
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

#[derive(Clone, Default, Serialize, Deserialize)]
struct ModelsFile {
    version: u32,
    #[serde(default)]
    agents: BTreeMap<String, StoredModels>,
    #[serde(
        default,
        rename = "usageFallback",
        skip_serializing_if = "Option::is_none"
    )]
    usage_fallback: Option<UsageFallback>,
}

fn parse(bytes: &[u8]) -> Option<ModelsFile> {
    let mut file: ModelsFile = serde_json::from_slice(bytes).ok()?;
    file.usage_fallback = file.usage_fallback.filter(|fallback| {
        check_harness_key(&fallback.harness).is_ok() && check_id(&fallback.model).is_ok()
    });
    (file.version <= VERSION).then_some(file)
}

pub struct AgentModels {
    path: PathBuf,
    state: Mutex<ModelsFile>,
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

    fn open(data_dir: &Path) -> Self {
        let path = data_dir.join(FILE_NAME);
        let state = crate::settings_file::load(&path, parse);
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
        let stored = self.get(id);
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
        }
    }

    pub fn set(&self, id: HarnessId, patch: &ModelsPatch) -> Result<(), Vec<FieldError>> {
        if patch.custom.is_some() && !supports_custom(id) {
            return Err(vec![FieldError::new("custom", None, "unsupported")]);
        }
        let mut state = lock(&self.state);
        let mut file = state.clone();
        let next = file.agents.entry(id.as_str().to_owned()).or_default();
        apply_patch(id, next, patch)?;
        if next == &StoredModels::default() {
            file.agents.remove(id.as_str());
        }
        self.write(&mut state, file)
    }

    /// Memory changes only once the file has.
    fn write(&self, state: &mut ModelsFile, mut file: ModelsFile) -> Result<(), Vec<FieldError>> {
        file.version = VERSION;
        crate::settings_file::save(&self.path, &file)
            .map_err(|_| vec![FieldError::new("file", None, "couldnt_save")])?;
        *state = file;
        Ok(())
    }

    pub fn usage_fallback(&self) -> Option<UsageFallback> {
        lock(&self.state).usage_fallback.clone()
    }

    pub fn usage_fallback_view(&self) -> UsageFallbackView {
        UsageFallbackView {
            usage_fallback: self.usage_fallback(),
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
        let mut file = state.clone();
        file.usage_fallback = fallback;
        self.write(&mut state, file)
    }

    pub fn apply(&self, id: HarnessId, models: Vec<Model>) -> Vec<Model> {
        apply(id, models, &self.get(id))
    }
}

fn apply(id: HarnessId, mut models: Vec<Model>, stored: &StoredModels) -> Vec<Model> {
    if supports_custom(id) && !stored.custom.is_empty() {
        // An initially empty catalog must not let one custom model supply
        // another custom model's defaults.
        let catalog_len = models.len();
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
            let first = models[..catalog_len].first();
            let reasoning_levels = if custom.efforts.is_empty() {
                first
                    .map(|m| m.reasoning_levels.clone())
                    .unwrap_or_default()
            } else {
                model_presets::canonical_efforts(&custom.efforts)
                    .iter()
                    .filter_map(|name| model_presets::effort(name))
                    .collect()
            };
            let options = if custom.options.is_empty() {
                first.map(|m| m.options.clone()).unwrap_or_default()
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
        // First occurrence wins even in a manually edited settings file.
        let rank: HashMap<_, _> = stored
            .order
            .iter()
            .enumerate()
            .rev()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        models.sort_by_key(|model| rank.get(model.id.as_str()).copied().unwrap_or(usize::MAX));
    }
    models
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelList<'a> {
    #[serde(flatten)]
    catalog: &'a AppliedModels,
    default: Option<&'a str>,
    custom: Vec<&'a str>,
    hidden: Vec<&'a str>,
    favorites: Vec<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage_fallback: Option<UsageFallback>,
}

impl StoredModels {
    pub fn listed<'a>(
        &'a self,
        harness: HarnessId,
        catalog: &'a AppliedModels,
        usage_fallback: Option<UsageFallback>,
    ) -> ModelList<'a> {
        let ids: HashSet<_> = catalog.models.iter().map(|m| m.id.as_str()).collect();
        let listed = |id: &&str| ids.contains(*id);
        let custom: Vec<_> = if supports_custom(harness) {
            self.custom
                .iter()
                .map(|m| m.id.as_str())
                .filter(listed)
                .collect()
        } else {
            Vec::new()
        };
        let hidden = self
            .hidden
            .iter()
            .map(String::as_str)
            .filter(listed)
            .filter(|id| !custom.contains(id))
            .collect();
        ModelList {
            catalog,
            default: self.default.as_deref().filter(listed),
            custom,
            hidden,
            favorites: self
                .favorites
                .iter()
                .map(String::as_str)
                .filter(listed)
                .collect(),
            usage_fallback,
        }
    }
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
    let mut option_ids = HashSet::new();
    for name in names {
        let Some(option) = model_presets::option(name) else {
            return Err("unknown_option");
        };
        if !model_presets::supports_option(id, name) {
            return Err("unsupported_option");
        }
        if !option_ids.insert(option.id) {
            return Err("duplicate_option");
        }
    }
    Ok(model_presets::canonical_options(id, names))
}

fn put_custom<'a>(
    harness: HarnessId,
    models: &mut Vec<CustomModel>,
    put: &'a CustomPut,
    seen: &mut HashSet<&'a str>,
) -> Result<(), &'static str> {
    let id = put.id.trim();
    check_custom_id(id)?;
    if !seen.insert(id) {
        return Err("duplicate");
    }
    let label = put
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(label) = label {
        check_label(label)?;
    }
    let efforts = put.efforts.as_deref().map(check_efforts).transpose()?;
    let options = put
        .options
        .as_deref()
        .map(|names| check_options(harness, names))
        .transpose()?;
    if let Some(model) = models.iter_mut().find(|m| m.id == id) {
        model.label = label.map(str::to_owned);
        if let Some(efforts) = efforts {
            model.efforts = efforts;
        }
        if let Some(options) = options {
            model.options = options;
        }
    } else {
        models.push(CustomModel {
            id: id.to_owned(),
            label: label.map(str::to_owned),
            efforts: efforts.unwrap_or_default(),
            options: options.unwrap_or_default(),
        });
    }
    Ok(())
}

fn apply_patch(
    harness: HarnessId,
    stored: &mut StoredModels,
    patch: &ModelsPatch,
) -> Result<(), Vec<FieldError>> {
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
            if let Err(code) = put_custom(harness, &mut stored.custom, put, &mut seen) {
                errors.push(FieldError::new("custom", Some(put.id.trim()), code));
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
        Ok(())
    } else {
        Err(errors)
    }
}

#[cfg(test)]
#[path = "agent_models_tests.rs"]
mod tests;
