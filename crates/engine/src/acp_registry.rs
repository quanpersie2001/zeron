use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeron_harness::acp_registry::{self as reg, Entry, Readiness};
use zeron_harness::agent_launch::SIGN_IN_METHOD;
use zeron_proto::{HarnessId, RegistryAgent};
use zeron_rpc::{RpcError, RpcReply, methods};

use crate::agent_launch::{AgentLaunches, EnvPatch, FieldError, LaunchPatch, VarPatch, Warning};
use crate::registry::HarnessRegistry;

const FRESH: Duration = Duration::from_secs(5 * 60);
const ICON_FETCHES: usize = 8;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    pub id: String,
    pub harness: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub authors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<reg::Kind>,
    pub readiness: Readiness,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checksum: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub built_in: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    pub adding: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub delisted: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    fetched_at: Option<u64>,
}

#[derive(Default)]
struct Cache {
    entries: Vec<Entry>,
    icons: HashMap<String, String>,
    etag: Option<String>,
    fetched_at: Option<u64>,
    loaded: bool,
}

pub struct AcpRegistry {
    dir: PathBuf,
    cache: Mutex<Cache>,
    refreshing: tokio::sync::Mutex<()>,
    adding: Mutex<HashSet<String>>,
}

static SERVICE: OnceLock<Arc<AcpRegistry>> = OnceLock::new();

pub fn start(data_dir: &Path, registry: &HarnessRegistry) {
    reg::set_agents_root(data_dir.join("agents"));
    reg::sweep_removed();
    let _ = SERVICE.set(Arc::new(AcpRegistry::new(data_dir.join("acp-registry"))));
    if crate::runner::is_cloud_platform() {
        return;
    }
    for record in reg::records() {
        registry.register_registry_agent(&record);
    }
}

pub(crate) fn adopt_env(launches: &AgentLaunches) {
    if crate::runner::is_cloud_platform() {
        return;
    }
    for record in reg::records() {
        let Some(agent) = RegistryAgent::new(&record.id) else {
            continue;
        };
        let id = HarnessId::Registry(agent);
        if launches.legacy_env_imported(id) && !reg::legacy_env_waiting(agent) {
            if let Err(error) = reg::remove_legacy_env(agent) {
                tracing::warn!(agent = agent.registry_id(), %error, "a registry agent's old variables file stayed");
            }
            continue;
        }
        let legacy = match reg::legacy_env(agent) {
            Ok(Some(legacy)) => legacy,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(agent = agent.registry_id(), %error, "a registry agent's variables file wasn't moved");
                continue;
            }
        };
        let put = legacy
            .env
            .iter()
            .filter(|(name, value)| {
                let usable = zeron_harness::agent_launch::check_env_name(id, name).is_ok()
                    && zeron_harness::agent_launch::check_env_value(value).is_ok();
                if !usable {
                    tracing::warn!(agent = agent.registry_id(), name = name.as_str(), "a stored agent variable was left out");
                }
                usable
            })
            .map(|(name, value)| VarPatch {
                name: name.clone(),
                was: None,
                value: Some(value.clone()),
                secret: legacy.secrets.contains(name),
                add: false,
            })
            .collect();
        let patch = env_patch(Vec::new(), put);
        if let Err(errors) = launches.import_legacy_env(id, &patch) {
            let codes: Vec<&str> = errors.iter().map(FieldError::code).collect();
            tracing::warn!(agent = agent.registry_id(), ?codes, "a registry agent's variables weren't moved");
            continue;
        }
        if let Err(error) = reg::remove_legacy_env(agent) {
            tracing::warn!(agent = agent.registry_id(), %error, "a registry agent's old variables file stayed");
        }
    }
}

fn env_patch(remove: Vec<String>, put: Vec<VarPatch>) -> LaunchPatch {
    LaunchPatch {
        binary: None,
        args: None,
        env: Some(EnvPatch { put, remove }),
        options: None,
    }
}

fn clear_leftover(launches: &AgentLaunches, harness: HarnessId) -> Result<(), RpcError> {
    launches.forget(harness).map_err(|error| {
        RpcError::Failed(format!("old settings under this id couldn't be cleared ({error})"))
    })
}

fn read_record(agent: RegistryAgent) -> Result<Option<reg::Record>, RpcError> {
    reg::read_record(agent)
        .map_err(|error| RpcError::Failed(format!("its saved agent.json can't be read ({error})")))
}

fn not_saved(errors: Vec<FieldError>) -> RpcError {
    let Some(error) = errors.first() else {
        return RpcError::Failed("The variables weren't saved".into());
    };
    let name = error.name().unwrap_or("a variable");
    RpcError::Failed(match error.code() {
        "secret_store_locked" => {
            "The variables weren't saved because the Keychain is locked or doesn't let Zeron in".into()
        }
        "secret_not_stored" => format!("The variables weren't saved because Zeron couldn't store {name} securely"),
        "stored_not_saved" => format!("The new value of {name} was stored, but the settings file couldn't be written"),
        "changed" | "not_added" => "The variables weren't saved because the agent changed meanwhile. Try again".into(),
        "newer_file" => "The variables weren't saved because a newer Zeron saved these settings".into(),
        "couldnt_save" => "The variables weren't saved because the settings file couldn't be written".into(),
        _ if error.name().is_some() => format!("The variables weren't saved because {name} can't be used here"),
        _ => "The variables weren't saved".into(),
    })
}

fn added(agent: RegistryAgent) -> Result<(), RpcError> {
    reg::record(agent)
        .map(drop)
        .ok_or_else(|| RpcError::Failed(format!("{} isn't added on this device", agent.registry_id())))
}

fn set_env_text(
    launches: &AgentLaunches,
    agent: RegistryAgent,
    generation: u64,
    text: &str,
) -> Result<String, RpcError> {
    let id = HarnessId::Registry(agent);
    let saved = zeron_harness::agent_launch::get(id);
    let launch = reg::parse_user_env(text, &saved).map_err(|e| RpcError::Failed(e.to_string()))?;
    added(agent)?;
    let mut remove: Vec<String> = launches
        .stored(id)
        .env
        .into_iter()
        .map(|var| var.name)
        .filter(|name| !saved.unreadable.contains(name) || launch.env.contains_key(name))
        .collect();
    remove.sort();
    remove.dedup();
    let put = launch
        .env
        .iter()
        .map(|(name, value)| VarPatch {
            name: name.clone(),
            was: None,
            value: Some(value.clone()),
            secret: launch.secrets.contains(name),
            add: false,
        })
        .collect();
    launches
        .set_if_same_agent(id, &env_patch(remove, put), generation)
        .map_err(not_saved)?;
    Ok(reg::masked_env(&launch))
}

fn set_key(
    launches: &AgentLaunches,
    agent: RegistryAgent,
    generation: u64,
    name: &str,
    value: &str,
) -> Result<(), RpcError> {
    reg::check_user_key(name, value).map_err(|e| RpcError::Failed(e.to_string()))?;
    added(agent)?;
    let id = HarnessId::Registry(agent);
    let patch = if value.is_empty() {
        if !launches.stored(id).env.iter().any(|var| var.name == name) {
            return Ok(());
        }
        env_patch(vec![name.to_owned()], Vec::new())
    } else {
        env_patch(
            Vec::new(),
            vec![VarPatch {
                name: name.to_owned(),
                was: None,
                value: Some(value.to_owned()),
                secret: true,
                add: false,
            }],
        )
    };
    save_launch(launches, id, &patch, Some(generation)).map(drop).map_err(not_saved)
}

pub fn save_launch(
    launches: &AgentLaunches,
    id: HarnessId,
    patch: &LaunchPatch,
    generation: Option<u64>,
) -> Result<Vec<Warning>, Vec<FieldError>> {
    match generation {
        Some(generation) => launches.set_if_same_agent(id, patch, generation),
        None => launches.set(id, patch),
    }
}

pub fn undo_own_add(launches: &AgentLaunches, agent: RegistryAgent, generation: u64) {
    if reg::generation(agent) != generation {
        return;
    }
    if let Err(error) = reg::remove_with(agent, || launches.forget(HarnessId::Registry(agent))) {
        tracing::warn!(agent = agent.registry_id(), %error, "an agent that wasn't added stayed");
    }
}

pub(crate) fn from_registry(agent: RegistryAgent) -> bool {
    reg::record(agent).is_some_and(|r| r.kind != reg::Kind::Own)
}

pub(crate) fn cached_no_build(id: &str) -> bool {
    let Some(service) = SERVICE.get() else {
        return false;
    };
    let cache = service.cache();
    cache
        .entries
        .iter()
        .find(|entry| entry.id == id)
        .is_some_and(|entry| reg::readiness(entry) == Readiness::NoBuild)
}

#[cfg(test)]
pub(crate) fn seed_no_build_for_test(id: &str) {
    let service = SERVICE.get_or_init(|| {
        Arc::new(AcpRegistry::new(
            std::env::temp_dir().join(format!("zeron-acp-registry-test-{}", std::process::id())),
        ))
    });
    let mut cache = service.cache();
    cache.loaded = true;
    if cache.entries.iter().any(|entry| entry.id == id) {
        return;
    }
    cache.entries.push(Entry {
        id: id.into(),
        name: id.into(),
        version: "1".into(),
        description: String::new(),
        authors: Vec::new(),
        license: None,
        repository: None,
        website: None,
        icon: None,
        distribution: Default::default(),
    });
}

pub(crate) async fn latest_version(harness: HarnessId) -> Result<String, String> {
    let agent = harness.registry().ok_or("not an agent from the registry")?;
    let service = service().map_err(|e| e.to_string())?;
    let _ = service.refresh(false).await;
    let cache = service.cache();
    cache
        .entries
        .iter()
        .find(|e| e.id == agent.registry_id())
        .map(|e| e.version.clone())
        .ok_or_else(|| "it's no longer in the ACP registry".into())
}

pub(crate) async fn install_latest(agent: RegistryAgent, expected: Option<&str>) -> Result<(), String> {
    let service = service().map_err(|e| e.to_string())?;
    let current = service.cache().entries.iter().find(|e| e.id == agent.registry_id()).map(|e| e.version.clone());
    if let (Some(expected), Some(current)) = (expected, current.as_deref())
        && expected != current
    {
        return Err("the registry has another version now; check again".into());
    }
    service.add(agent.registry_id(), || Ok(())).await.map(drop).map_err(|e| e.to_string())
}

fn service() -> Result<Arc<AcpRegistry>, RpcError> {
    SERVICE
        .get()
        .cloned()
        .ok_or_else(|| RpcError::Failed("The agent registry isn't available here".into()))
}

pub(crate) fn handles(method: &str) -> bool {
    matches!(
        method,
        methods::LIST_ACP_REGISTRY
            | methods::ADD_ACP_AGENT
            | methods::REMOVE_ACP_AGENT
            | methods::GET_ACP_AGENT_ENV
            | methods::SET_ACP_AGENT_ENV
            | methods::GET_ACP_AGENT_SIGN_IN
            | methods::SIGN_OUT_ACP_AGENT
            | methods::SET_ACP_AGENT_KEY
            | methods::ADD_OWN_AGENT
            | methods::RENAME_OWN_AGENT
    )
}

const SIGN_IN_FRESH: std::time::Duration = std::time::Duration::from_secs(5 * 60);

type Launched = [u8; 32];

fn sign_ins()
-> &'static Mutex<HashMap<RegistryAgent, (std::time::Instant, Launched, zeron_harness::acp::RegistrySignIn)>> {
    static SIGN_INS: OnceLock<
        Mutex<HashMap<RegistryAgent, (std::time::Instant, Launched, zeron_harness::acp::RegistrySignIn)>>,
    > = OnceLock::new();
    SIGN_INS.get_or_init(Default::default)
}

pub(crate) fn forget_sign_in(agent: RegistryAgent) {
    sign_ins().lock().unwrap_or_else(PoisonError::into_inner).remove(&agent);
}

fn kept_sign_in(
    agent: RegistryAgent,
    launched: Launched,
) -> Option<(std::time::Instant, zeron_harness::acp::RegistrySignIn)> {
    sign_ins()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&agent)
        .filter(|(_, kept, _)| *kept == launched)
        .map(|(at, _, state)| (*at, state.clone()))
}

fn keep_sign_in(agent: RegistryAgent, launched: Launched, state: zeron_harness::acp::RegistrySignIn) {
    sign_ins()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(agent, (std::time::Instant::now(), launched, state));
}

fn offered_by(state: &zeron_harness::acp::RegistrySignIn) -> Option<Vec<(String, String)>> {
    let methods = state.methods.as_ref()?;
    Some(
        methods
            .iter()
            .filter(|method| matches!(method.kind.as_str(), "agent" | "terminal"))
            .map(|method| (method.id.clone(), method.name.clone()))
            .collect(),
    )
}

pub(crate) fn offered_sign_in_methods(agent: RegistryAgent) -> Option<Vec<(String, String)>> {
    let launched = harness_of(agent).ok()?.launch_identity();
    fresh_offer(agent, launched)
}

fn fresh_offer(agent: RegistryAgent, launched: Launched) -> Option<Vec<(String, String)>> {
    kept_sign_in(agent, launched)
        .filter(|(at, _)| at.elapsed() < SIGN_IN_FRESH)
        .and_then(|(_, state)| offered_by(&state))
}

pub fn remember_sign_in_method(launches: &AgentLaunches, agent: RegistryAgent, generation: u64, method: &str) {
    let patch = LaunchPatch {
        binary: None,
        args: None,
        env: None,
        options: Some([(SIGN_IN_METHOD.key.to_owned(), method.into())].into()),
    };
    if let Err(errors) = launches.set_if_same_agent(HarnessId::Registry(agent), &patch, generation) {
        let codes: Vec<&str> = errors.iter().map(FieldError::code).collect();
        tracing::warn!(agent = agent.registry_id(), ?codes, "the sign-in method wasn't remembered");
    }
}

fn harness_of(agent: RegistryAgent) -> Result<zeron_harness::AcpHarness, RpcError> {
    let record = reg::record(agent).ok_or_else(|| RpcError::Failed(format!("{} isn't added here", agent.registry_id())))?;
    Ok(zeron_harness::AcpHarness::registry(agent, &record.name))
}

#[derive(Deserialize)]
struct IdParams {
    id: String,
}

#[derive(Deserialize)]
struct EnvParams {
    id: String,
    #[serde(default)]
    env: String,
}

#[derive(Deserialize)]
struct KeyParams {
    id: String,
    var: String,
    #[serde(default)]
    value: String,
}

#[derive(Deserialize)]
struct SignInParams {
    id: String,
    #[serde(default)]
    refresh: bool,
}

#[derive(Deserialize)]
struct OwnParams {
    name: String,
    command: String,
    #[serde(default)]
    env: String,
}

#[derive(Deserialize)]
struct RenameOwnParams {
    id: String,
    name: String,
}

fn agent_of(id: &str) -> Result<RegistryAgent, RpcError> {
    RegistryAgent::new(id).ok_or_else(|| RpcError::BadParams(format!("{id:?} isn't an agent id")))
}

#[derive(Deserialize, Default)]
struct ListParams {
    #[serde(default)]
    refresh: bool,
}

pub(crate) async fn dispatch(
    registry: &HarnessRegistry,
    launches: &AgentLaunches,
    updates: Option<&crate::harness_updates::HarnessUpdateCoordinator>,
    method: &str,
    params: Value,
) -> Result<RpcReply, RpcError> {
    if crate::runner::is_cloud_platform() {
        return Err(RpcError::Failed("Cloud runs only the agents it's provisioned with".into()));
    }
    let service = service()?;
    match method {
        methods::LIST_ACP_REGISTRY => {
            let p: ListParams = serde_json::from_value(params).unwrap_or_default();
            let offline = service.refresh(p.refresh).await.is_err();
            let cache = service.cache();
            RpcReply::value(&json!({
                "agents": service.listings(&cache),
                "fetchedAt": cache.fetched_at,
                "offline": offline,
                "platform": reg::platform(),
            }))
        }
        methods::ADD_ACP_AGENT => {
            let p: IdParams = parse(params)?;
            let agent = agent_of(&p.id)?;
            let harness = HarnessId::Registry(agent);
            let saved = read_record(agent)?;
            let custom_binary = zeron_harness::agent_launch::get(harness).binary.is_some();
            let repair = saved.as_ref().is_some_and(|record| {
                record.kind != reg::Kind::Own && !custom_binary && !record.program.is_file()
            });
            let record = match (saved, updates) {
                (Some(_), _) if repair => service.add(&p.id, || Ok(())).await?,
                (Some(_), Some(updates)) => {
                    updates.check_one(harness).await.map_err(RpcError::Failed)?;
                    updates.apply(harness).await.map_err(RpcError::Failed)?;
                    reg::record(agent).ok_or_else(|| RpcError::Failed("the update didn't land".into()))?
                }
                (Some(_), None) => service.add(&p.id, || Ok(())).await?,
                (None, _) => service.add(&p.id, || clear_leftover(launches, harness)).await?,
            };
            registry.register_registry_agent(&record);
            if let Some(updates) = updates {
                updates.track(harness);
            }
            let agent = {
                let cache = service.cache();
                service.listings(&cache).into_iter().find(|l| l.id == p.id)
            };
            RpcReply::value(&json!({ "agent": agent, "harnesses": registry.descriptors_for(true) }))
        }
        methods::REMOVE_ACP_AGENT => {
            let p: IdParams = parse(params)?;
            let agent = RegistryAgent::new(&p.id)
                .ok_or_else(|| RpcError::BadParams(format!("{:?} isn't a registry id", p.id)))?;
            let harness = HarnessId::Registry(agent);
            registry.unregister(harness);
            if let Some(updates) = updates {
                updates.untrack(harness);
            }
            let removed = reg::remove_with(agent, || launches.forget(harness));
            forget_sign_in(agent);
            if let Err(error) = removed {
                tracing::warn!(agent = agent.registry_id(), %error, "an agent wasn't removed");
                if let Some(record) = reg::record(agent) {
                    registry.register_registry_agent(&record);
                    if let Some(updates) = updates {
                        updates.track(harness);
                    }
                }
                return Err(RpcError::Failed(format!("it wasn't removed ({error})")));
            }
            registry.forget_preferences(harness);
            RpcReply::value(&json!({ "harnesses": registry.descriptors_for(true) }))
        }
        methods::GET_ACP_AGENT_ENV => {
            let p: EnvParams = parse(params)?;
            let launch = zeron_harness::agent_launch::get(HarnessId::Registry(agent_of(&p.id)?));
            RpcReply::value(&json!({ "env": reg::masked_env(&launch) }))
        }
        methods::SET_ACP_AGENT_ENV => {
            let p: EnvParams = parse(params)?;
            let agent = agent_of(&p.id)?;
            let env = set_env_text(launches, agent, reg::generation(agent), &p.env)?;
            RpcReply::value(&json!({ "env": env }))
        }
        methods::GET_ACP_AGENT_SIGN_IN => {
            let p: SignInParams = parse(params)?;
            let agent = agent_of(&p.id)?;
            let harness = harness_of(agent)?;
            let launched = harness.launch_identity();
            if let Some((_, state)) =
                kept_sign_in(agent, launched).filter(|(at, _)| !p.refresh && at.elapsed() < SIGN_IN_FRESH)
            {
                return RpcReply::value(&state);
            }
            let state = harness
                .registry_sign_in_state()
                .await
                .map_err(|e| RpcError::Failed(e.to_string()))?;
            keep_sign_in(agent, launched, state.clone());
            RpcReply::value(&state)
        }
        methods::SIGN_OUT_ACP_AGENT => {
            let p: IdParams = parse(params)?;
            let agent = agent_of(&p.id)?;
            let outcome = harness_of(agent)?.sign_out_registry().await;
            forget_sign_in(agent);
            outcome.map_err(|e| RpcError::Failed(e.to_string()))?;
            tracing::info!(agent = agent.registry_id(), "registry agent signed out");
            RpcReply::value(&json!({ "ok": true }))
        }
        methods::SET_ACP_AGENT_KEY => {
            let p: KeyParams = parse(params)?;
            let agent = agent_of(&p.id)?;
            let generation = reg::generation(agent);
            let valid = !p.var.is_empty()
                && p.var.len() <= 64
                && p.var.starts_with(|c: char| c.is_ascii_uppercase())
                && p.var.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            let value = p.value.trim();
            if !valid || value.chars().any(char::is_control) || value.len() > 4096 {
                return Err(RpcError::BadParams("not a key".into()));
            }
            set_key(launches, agent, generation, &p.var, value)?;
            forget_sign_in(agent);
            tracing::info!(agent = agent.registry_id(), var = %p.var, set = !value.is_empty(), "registry agent key set");
            RpcReply::value(&json!({ "ok": true }))
        }
        methods::RENAME_OWN_AGENT => {
            let p: RenameOwnParams = parse(params)?;
            let agent = agent_of(&p.id)?;
            let generation = reg::generation(agent);
            let record = reg::rename_own(agent, &p.name, generation)
                .map_err(|e| RpcError::Failed(e.to_string()))?;
            registry.register_registry_agent(&record);
            let agent = {
                let cache = service.cache();
                service.listings(&cache).into_iter().find(|l| l.id == record.id)
            };
            RpcReply::value(&json!({ "agent": agent, "harnesses": registry.descriptors_for(true) }))
        }
        methods::ADD_OWN_AGENT => {
            let p: OwnParams = parse(params)?;
            let env = reg::parse_user_env(&p.env, &Default::default()).map_err(|e| RpcError::Failed(e.to_string()))?;
            if let Some(agent) = reg::own_id(&p.name).as_deref().and_then(RegistryAgent::new)
                && read_record(agent)?.is_none()
            {
                clear_leftover(launches, HarnessId::Registry(agent))?;
            }
            let record = reg::add_own(&p.name, &p.command).map_err(|e| RpcError::Failed(e.to_string()))?;
            let agent = agent_of(&record.id)?;
            let created = reg::generation(agent);
            if !env.env.is_empty()
                && let Err(error) = set_env_text(launches, agent, created, &p.env)
            {
                undo_own_add(launches, agent, created);
                return Err(error);
            }
            registry.register_registry_agent(&record);
            let agent = {
                let cache = service.cache();
                service.listings(&cache).into_iter().find(|l| l.id == record.id)
            };
            RpcReply::value(&json!({ "agent": agent, "harnesses": registry.descriptors_for(true) }))
        }
        other => Err(RpcError::UnknownMethod(other.to_owned())),
    }
}

fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|e| RpcError::BadParams(e.to_string()))
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

impl AcpRegistry {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            cache: Mutex::new(Cache::default()),
            refreshing: tokio::sync::Mutex::new(()),
            adding: Mutex::new(HashSet::new()),
        }
    }

    fn cache(&self) -> std::sync::MutexGuard<'_, Cache> {
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if !cache.loaded {
            cache.loaded = true;
            self.load_saved(&mut cache);
        }
        cache
    }

    fn load_saved(&self, cache: &mut Cache) {
        if let Some(entries) = std::fs::read(self.dir.join("registry.json"))
            .ok()
            .and_then(|bytes| reg::parse_index(&bytes).ok())
        {
            cache.entries = entries;
        }
        let saved: Saved = std::fs::read(self.dir.join("state.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        cache.etag = saved.etag;
        cache.fetched_at = saved.fetched_at;
        if let Ok(icons) = std::fs::read_dir(self.dir.join("icons")) {
            for icon in icons.filter_map(Result::ok) {
                let name = icon.file_name().to_string_lossy().to_string();
                if let Some(id) = name.strip_suffix(".svg")
                    && let Some(svg) = std::fs::read_to_string(icon.path()).ok().and_then(|t| reg::clean_svg(&t))
                {
                    cache.icons.insert(id.to_owned(), svg);
                }
            }
        }
    }

    async fn refresh(&self, force: bool) -> Result<(), String> {
        let _one = self.refreshing.lock().await;
        let (etag, fresh, empty) = {
            let cache = self.cache();
            let fresh = cache
                .fetched_at
                .is_some_and(|at| now().saturating_sub(at) < FRESH.as_secs());
            (cache.etag.clone(), fresh, cache.entries.is_empty())
        };
        if fresh && !force && !empty {
            return Ok(());
        }
        let url = reg::index_url();
        let (bytes, etag) = reg::fetch_index(&url, if empty { None } else { etag.as_deref() }).await?;
        if let Some(bytes) = &bytes {
            let entries = reg::parse_index(bytes)?;
            let _ = std::fs::create_dir_all(&self.dir);
            let tmp = self.dir.join(".registry.json.tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, self.dir.join("registry.json"));
            }
            self.cache().entries = entries;
        }
        {
            let mut cache = self.cache();
            cache.etag = etag.clone();
            cache.fetched_at = Some(now());
            let saved = Saved { etag, fetched_at: cache.fetched_at };
            let _ = std::fs::create_dir_all(&self.dir);
            let _ = std::fs::write(self.dir.join("state.json"), serde_json::to_vec(&saved).unwrap_or_default());
        }
        self.fetch_icons().await;
        Ok(())
    }

    async fn fetch_icons(&self) {
        use futures::StreamExt;
        let wanted: Vec<(String, String)> = {
            let cache = self.cache();
            cache
                .entries
                .iter()
                .filter(|e| !cache.icons.contains_key(&e.id))
                .filter_map(|e| Some((e.id.clone(), e.icon.clone()?)))
                .collect()
        };
        let fetched: Vec<(String, Option<String>)> = futures::stream::iter(wanted)
            .map(|(id, url)| async move { (id, reg::fetch_icon(&url).await) })
            .buffer_unordered(ICON_FETCHES)
            .collect()
            .await;
        let dir = self.dir.join("icons");
        let _ = std::fs::create_dir_all(&dir);
        let mut cache = self.cache();
        for (id, svg) in fetched {
            if let Some(svg) = svg {
                let _ = std::fs::write(dir.join(format!("{id}.svg")), &svg);
                cache.icons.insert(id, svg);
            }
        }
    }

    fn listings(&self, cache: &Cache) -> Vec<Listing> {
        let records: BTreeMap<String, reg::Record> =
            reg::records().into_iter().map(|r| (r.id.clone(), r)).collect();
        let adding = self.adding.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut out: Vec<Listing> = cache
            .entries
            .iter()
            .filter_map(|e| {
                let explicit_executable_override = RegistryAgent::new(&e.id).is_some_and(|agent| {
                    zeron_harness::agent_launch::get(HarnessId::Registry(agent))
                        .binary
                        .as_ref()
                        .is_some_and(|path| !path.as_os_str().is_empty())
                });
                let choice = reg::choose_with_override(e, explicit_executable_override);
                (records.contains_key(&e.id)
                    || (reg::built_in(&e.id).is_none() && choice.is_some()))
                .then_some((e, explicit_executable_override, choice))
            })
            .map(|(e, explicit_executable_override, choice)| {
                let host = match &choice {
                    Some(reg::Choice::Binary(t)) => reqwest::Url::parse(&t.archive)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_owned)),
                    Some(reg::Choice::Npx(_)) => Some("npmjs.com".into()),
                    Some(reg::Choice::Uvx(_)) => Some("pypi.org".into()),
                    None => None,
                };
                Listing {
                    id: e.id.clone(),
                    harness: format!("{}{}", zeron_proto::REGISTRY_SLUG_PREFIX, e.id),
                    name: e.name.clone(),
                    version: e.version.clone(),
                    description: e.description.clone(),
                    authors: e.authors.clone(),
                    license: e.license.clone(),
                    repository: e.repository.clone(),
                    website: e.website.clone(),
                    kind: choice.as_ref().map(reg::Choice::kind),
                    readiness: reg::readiness_with_override(e, explicit_executable_override),
                    host,
                    checksum: reg::checksum_with_override(e, explicit_executable_override),
                    built_in: reg::built_in(&e.id).map(str::to_owned),
                    added: records.get(&e.id).map(|r| r.version.clone()),
                    adding: adding.contains(&e.id),
                    delisted: false,
                    own: false,
                    icon: cache.icons.get(&e.id).cloned(),
                }
            })
            .collect();
        for record in records.values() {
            if out.iter().any(|l| l.id == record.id) {
                continue;
            }
            out.push(Listing {
                id: record.id.clone(),
                harness: format!("{}{}", zeron_proto::REGISTRY_SLUG_PREFIX, record.id),
                name: record.name.clone(),
                version: record.version.clone(),
                description: record.description.clone(),
                authors: record.authors.clone(),
                license: None,
                repository: None,
                website: None,
                kind: Some(record.kind),
                readiness: Readiness::Ready,
                host: None,
                checksum: None,
                built_in: None,
                added: Some(record.version.clone()),
                adding: adding.contains(&record.id),
                delisted: record.kind != reg::Kind::Own,
                own: record.kind == reg::Kind::Own,
                icon: record.icon_svg.clone(),
            });
        }
        out.sort_by_key(|l| l.name.to_lowercase());
        out
    }

    async fn add(&self, id: &str, go_ahead: impl FnOnce() -> Result<(), RpcError>) -> Result<reg::Record, RpcError> {
        if reg::built_in(id).is_some() && RegistryAgent::new(id).and_then(reg::record).is_none() {
            return Err(RpcError::Failed("Zeron drives this agent itself".into()));
        }
        let mut entry = self.cache().entries.iter().find(|e| e.id == id).cloned();
        if entry.is_none() {
            let _ = self.refresh(true).await;
            entry = self.cache().entries.iter().find(|e| e.id == id).cloned();
        }
        let entry = entry.ok_or_else(|| RpcError::Failed(format!("{id} isn't in the registry")))?;
        {
            let mut adding = self.adding.lock().unwrap_or_else(PoisonError::into_inner);
            if !adding.insert(id.to_owned()) {
                return Err(RpcError::Failed("already adding".into()));
            }
        }
        struct Done<'a>(&'a AcpRegistry, String);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                self.0.adding.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.1);
            }
        }
        let _done = Done(self, id.to_owned());
        reg::installable(&entry).map_err(|e| RpcError::Failed(e.to_string()))?;
        go_ahead()?;
        let kept = self.cache().icons.get(id).cloned();
        let icon = match kept {
            Some(icon) => Some(icon),
            None => match &entry.icon {
                Some(url) => reg::fetch_icon(url).await,
                None => None,
            },
        };
        reg::install(&entry, icon).await.map_err(|e| RpcError::Failed(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsaved_variables_are_explained_in_words() {
        let reason = |code: &'static str| match not_saved(vec![FieldError::new("env", code)]) {
            RpcError::Failed(reason) => reason,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            reason("secret_store_locked"),
            "The variables weren't saved because the Keychain is locked or doesn't let Zeron in"
        );
        assert_eq!(
            reason("changed"),
            "The variables weren't saved because the agent changed meanwhile. Try again"
        );
        assert_eq!(reason("secret_not_stored"), "The variables weren't saved because Zeron couldn't store a variable securely");
        assert_eq!(reason("too_many"), "The variables weren't saved");
    }

    #[test]
    fn registry_methods_are_handled_here() {
        assert!(handles(methods::LIST_ACP_REGISTRY));
        assert!(handles(methods::ADD_ACP_AGENT));
        assert!(handles(methods::REMOVE_ACP_AGENT));
        assert!(handles(methods::ADD_OWN_AGENT));
        assert!(handles(methods::RENAME_OWN_AGENT));
        assert!(!handles(methods::LIST_HARNESSES));
    }

    #[test]
    fn the_sign_in_methods_an_agent_can_use_are_offered() {
        let agent = RegistryAgent::new("remembered-method").unwrap();
        let method = |id: &str, kind: &str| zeron_harness::acp::AuthMethodInfo {
            id: id.into(),
            name: format!("{id} name"),
            description: None,
            kind: kind.into(),
            vars: Vec::new(),
            link: None,
        };
        let launched = [1; 32];
        assert!(kept_sign_in(agent, launched).is_none());
        keep_sign_in(
            agent,
            launched,
            zeron_harness::acp::RegistrySignIn {
                signed_in: false,
                account: None,
                can_sign_out: false,
                methods: Some(vec![method("browser", "agent"), method("key", "env_var"), method("cli", "terminal")]),
            },
        );
        let (_, state) = kept_sign_in(agent, launched).unwrap();
        assert_eq!(
            offered_by(&state),
            Some(vec![("browser".to_string(), "browser name".to_string()), ("cli".to_string(), "cli name".to_string())])
        );
        assert_eq!(fresh_offer(agent, launched), offered_by(&state));
        assert!(kept_sign_in(agent, [2; 32]).is_none());
        assert!(offered_sign_in_methods(agent).is_none());
        forget_sign_in(agent);
        assert!(kept_sign_in(agent, launched).is_none());

        let none_named = zeron_harness::acp::RegistrySignIn {
            signed_in: true,
            account: None,
            can_sign_out: false,
            methods: None,
        };
        keep_sign_in(agent, launched, none_named);
        assert_eq!(fresh_offer(agent, launched), None);
        let old = std::time::Instant::now().checked_sub(SIGN_IN_FRESH * 2).unwrap();
        sign_ins().lock().unwrap().insert(agent, (old, launched, state));
        assert_eq!(fresh_offer(agent, launched), None, "an old probe offers nothing");
        forget_sign_in(agent);
    }
}
