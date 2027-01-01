use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::stream::BoxStream;
use futures::StreamExt;
use serde_json::{Value, json};
use tokio::sync::{Mutex as AsyncMutex, MutexGuard};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode};
use zeron_rpc::{RpcError, RpcService, methods};

#[path = "support/device_relay.rs"]
mod device_relay;

static TABLE_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());

struct TableGuard {
    _guard: MutexGuard<'static, ()>,
    env: Vec<(&'static str, Option<OsString>)>,
}

impl Drop for TableGuard {
    fn drop(&mut self) {
        reset_table();
        for (name, value) in &self.env {
            unsafe {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }
}

fn reset_table() {
    for id in HarnessId::ALL {
        if zeron_harness::agent_launch::supports(id) {
            zeron_harness::agent_launch::set(id, Default::default());
        }
    }
}

async fn table_guard() -> TableGuard {
    let guard = TABLE_LOCK.lock().await;
    reset_table();
    let env = [
        "CLAUDE_CODE_EXECUTABLE",
        "CODEX_EXECUTABLE",
        "PI_EXECUTABLE",
        "ZERON_AGENTS_DIR",
    ]
    .into_iter()
    .map(|name| {
        let value = std::env::var_os(name);
        unsafe { std::env::remove_var(name) };
        (name, value)
    })
    .collect();
    TableGuard { _guard: guard, env }
}

struct LaunchHarness {
    path: PathBuf,
}

#[async_trait::async_trait]
impl Harness for LaunchHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Pi
    }

    fn display_name(&self) -> &str {
        "Pi"
    }

    fn supports_steering(&self) -> bool {
        false
    }

    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }

    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }

    fn executable_path(&self) -> Option<PathBuf> {
        Some(self.path.clone())
    }

    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }

    async fn run(
        &self,
        _request: RunRequest,
        _controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        Ok(futures::stream::empty().boxed())
    }
}

fn executable(dir: &Path, name: &str) -> PathBuf {
    let name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let path = dir.join(name);
    std::fs::write(&path, "#!/bin/sh\necho 1.2.3\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

fn assemble(dir: &Path, found: PathBuf, device: &str) -> EngineCore {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("device-id"), device).unwrap();
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(LaunchHarness { path: found }));
    EngineCore::assemble(dir, Arc::new(registry), HarnessId::Mock, None).unwrap()
}

async fn shutdown(core: EngineCore) {
    core.shutdown().await;
    drop(core);
}

async fn peer_call(
    core: &EngineCore,
    device: &str,
    method: &str,
    params: Value,
) -> Result<zeron_rpc::RpcReply, RpcError> {
    let service = core.rpc_service();
    zeron_rpc::with_caller(
        zeron_rpc::Caller::Peer {
            device: Some(device.into()),
        },
        service.handle(method, params),
    )
    .await
}

struct RecordingService {
    inner: Arc<dyn RpcService>,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
}

#[async_trait::async_trait]
impl RpcService for RecordingService {
    async fn handle(&self, method: &str, params: Value) -> Result<zeron_rpc::RpcReply, RpcError> {
        if matches!(
            method,
            methods::GET_AGENT_LAUNCH
                | methods::SET_AGENT_LAUNCH
                | methods::SET_ACP_AGENT_KEY
                | methods::ADD_OWN_AGENT
                | methods::RENAME_OWN_AGENT
                | methods::START_AGENT_LOGIN
                | methods::REMOVE_ACP_AGENT
        ) {
            self.calls
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push((method.to_owned(), params.clone()));
        }
        self.inner.handle(method, params).await
    }
}

#[tokio::test]
async fn local_get_and_set_are_forwarded_with_their_params() {
    let _test = table_guard().await;
    let dirs = tempfile::tempdir().unwrap();
    let host_dir = dirs.path().join("host");
    let viewer_dir = dirs.path().join("viewer");
    std::fs::create_dir_all(&host_dir).unwrap();
    let host_found = executable(&host_dir, "host-pi");
    let custom = executable(&host_dir, "custom-pi");
    let host = assemble(&host_dir, host_found.clone(), "device-b");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let host_service: Arc<dyn RpcService> = Arc::new(RecordingService {
        inner: host.rpc_service(),
        calls: calls.clone(),
    });
    let (url, room) = device_relay::fake_device_room().await;
    let connected = Arc::new(tokio::sync::Notify::new());
    let notify = connected.clone();
    let mut config = zeron_rpc::HostRelayConfig::new(
        &url,
        "device-b",
        Arc::new(zeron_rpc::StaticToken("test".into())),
    );
    config.on_connected = Some(Arc::new(move || notify.notify_one()));
    let relay = zeron_rpc::HostRelay::spawn(config, host_service, Arc::new(|_| true));
    tokio::time::timeout(Duration::from_secs(5), connected.notified())
        .await
        .unwrap();

    std::fs::create_dir_all(&viewer_dir).unwrap();
    let viewer_found = executable(&viewer_dir, "viewer-pi");
    let viewer = assemble(&viewer_dir, viewer_found, "device-a");
    let mut links = zeron_rpc::LinkCacheConfig::new(
        url,
        Arc::new(zeron_rpc::StaticToken("test".into())),
    );
    links.probe_timeout = Duration::from_secs(3);
    viewer.set_links(zeron_rpc::LinkCache::new(links));
    let rpc = viewer.rpc_service();
    let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(rpc.clone(), "chat-1".into()));
    let client = zeron_rpc::memory_client(rpc);

    let get_params = json!({"targetDeviceId": "device-b", "harness": "pi"});
    let got = client
        .call(methods::GET_AGENT_LAUNCH, get_params.clone())
        .await
        .unwrap();
    assert_eq!(got["resolved"]["path"], json!(host_found.to_string_lossy()));

    let set_params = json!({
        "targetDeviceId": "device-b",
        "harness": "pi",
        "patch": {
            "binary": custom.to_string_lossy(),
            "args": "--extension remote",
            "env": {"put": [{"name": "PLAIN", "value": "remote", "secret": false}]}
        }
    });
    let set = client
        .call(methods::SET_AGENT_LAUNCH, set_params.clone())
        .await
        .unwrap();
    assert_eq!(set["ok"], json!(true), "{set}");
    assert_eq!(set["view"]["binary"], json!(custom.to_string_lossy()));

    let saved: Value = serde_json::from_slice(
        &std::fs::read(host_dir.join("agent-launch.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["agents"]["pi"]["binary"], json!(custom.to_string_lossy()));
    assert_eq!(saved["agents"]["pi"]["args"], json!("--extension remote"));
    assert!(!viewer_dir.join("agent-launch.json").exists());

    let denied = agent.call(methods::CHANGE_PROVIDER, json!({"provider":"pi", "targetDeviceId":"device-b",
        "change":{"args":"must-not-be-forwarded"}})).await.unwrap_err();
    assert!(denied.to_string().contains("only a chat with full access"));
    assert_eq!(host.agent_launches.stored(HarnessId::Pi).args.as_deref(), Some("--extension remote"));
    client.call(methods::MUTATE, json!({"op":"createChat", "chatId":"chat-1", "deviceId":"device-a",
        "config":{"harness":"pi", "sandbox":"workspace-write", "access":"full-access"}})).await.unwrap();

    let mut watch = client
        .subscribe(methods::WATCH_HARNESS_UPDATES, json!({"targetDeviceId": "device-b"}))
        .await
        .unwrap();
    let revision = |frame: &Value| frame[0]["launchRevision"].as_u64().unwrap();
    let mut heard = revision(&watch.recv().await.unwrap());
    for (caller, after) in [(&client, None), (&agent, Some("--extension changed"))] {
        let request = json!({"provider":"pi", "targetDeviceId":"device-b", "change":{"args":after}});
        assert_eq!(caller.call(methods::CHANGE_PROVIDER, request).await.unwrap()["ok"], true);
        assert_eq!(host.agent_launches.stored(HarnessId::Pi).args.as_deref(), after);
        heard += 1;
        let told = async { while revision(&watch.recv().await.unwrap()) < heard {} };
        tokio::time::timeout(Duration::from_secs(5), told).await.expect("the app is told of the change");
    }
    assert!(!viewer_dir.join("agent-launch.json").exists());

    let rows = agent.call(methods::LIST_PROVIDERS, json!({"targetDeviceId":"device-b", "provider":"pi"})).await.unwrap();
    assert_eq!(rows[0]["args"], "--extension changed");
    assert_eq!(rows[0]["env"][0]["value"], "remote");

    let agents = dirs.path().join("agents");
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", &agents) };
    let own = zeron_harness::acp_registry::add_own(
        "Remote env",
        &format!("\"{}\"", custom.display()),
    )
    .unwrap();
    let key_params = json!({"targetDeviceId": "device-b", "id": own.id, "var": "REMOTE_KEY", "value": "remote-test-value"});
    let set_key = client.call(methods::SET_ACP_AGENT_KEY, key_params.clone()).await;
    let add_own_params = json!({
        "targetDeviceId": "device-b",
        "name": "Remote added",
        "command": format!("\"{}\"", custom.display()),
        "env": "MODE=added"
    });
    let added = client.call(methods::ADD_OWN_AGENT, add_own_params.clone()).await;
    let rename_params = json!({"targetDeviceId": "device-b", "id": own.id, "name": "Remote renamed"});
    let renamed = client.call(methods::RENAME_OWN_AGENT, rename_params.clone()).await;
    let login_params = json!({"targetDeviceId": "device-b", "harness": format!("acp.{}", own.id)});
    let _ = peer_call(&viewer, "device-c", methods::START_AGENT_LOGIN, login_params.clone()).await;
    let _ = client.call(methods::START_AGENT_LOGIN, login_params.clone()).await;
    let remove_params = json!({"targetDeviceId": "device-b", "id": own.id});
    let removed = client.call(methods::REMOVE_ACP_AGENT, remove_params.clone()).await;
    assert_eq!(set_key.unwrap()["ok"], json!(true));
    assert_eq!(added.unwrap()["agent"]["name"], json!("Remote added"));
    assert_eq!(renamed.unwrap()["agent"]["name"], json!("Remote renamed"));
    assert!(removed.is_ok(), "{removed:?}");
    let mut relayed_login = login_params.clone();
    relayed_login["requesterDeviceId"] = json!("device-a");
    let mut peer_login = relayed_login.clone();
    peer_login["keepSignInMethod"] = json!(false);
    assert_eq!(
        calls.lock().unwrap_or_else(|error| error.into_inner()).as_slice(),
        &[
            (methods::GET_AGENT_LAUNCH.to_owned(), get_params),
            (methods::SET_AGENT_LAUNCH.to_owned(), set_params),
            (methods::SET_AGENT_LAUNCH.to_owned(), json!({"targetDeviceId":"device-b","harness":"pi","patch":{"args":null}})),
            (methods::SET_AGENT_LAUNCH.to_owned(), json!({"targetDeviceId":"device-b","harness":"pi","patch":{"args":"--extension changed"}})),
            (methods::SET_ACP_AGENT_KEY.to_owned(), key_params),
            (methods::ADD_OWN_AGENT.to_owned(), add_own_params),
            (methods::RENAME_OWN_AGENT.to_owned(), rename_params),
            (methods::START_AGENT_LOGIN.to_owned(), peer_login),
            (methods::START_AGENT_LOGIN.to_owned(), relayed_login),
            (methods::REMOVE_ACP_AGENT.to_owned(), remove_params),
        ]
    );

    drop(relay);
    room.abort();
    shutdown(host).await;
    shutdown(viewer).await;
}

#[tokio::test]
async fn launch_settings_survive_restart_without_exposing_secrets_in_any_reply() {
    let _test = table_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let custom = executable(dir.path(), "custom-pi");
    let core = assemble(dir.path(), found.clone(), "device-a");
    let client = zeron_rpc::memory_client(core.rpc_service());
    let secret = "agent-launch-test-secret";
    let plain = "agent-launch-test-plain";

    let set = client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({
                "harness": "pi",
                "patch": {
                    "binary": custom.to_string_lossy(),
                    "args": "--extension test",
                    "env": {"put": [
                        {"name": "PLAIN", "value": plain, "secret": false},
                        {"name": "TOKEN", "value": secret, "secret": true}
                    ]}
                }
            }),
        )
        .await
        .unwrap();

    assert_eq!(set["ok"], json!(true), "{set}");
    assert_eq!(set["view"]["binary"], json!(custom.to_string_lossy()));
    assert_eq!(set["view"]["args"], json!("--extension test"));
    assert_eq!(set["view"]["resolved"]["source"], json!("custom"));
    assert_eq!(
        set["view"]["env"],
        json!([
            {"name": "PLAIN", "secret": false, "value": plain},
            {"name": "TOKEN", "secret": true}
        ])
    );
    #[cfg(unix)]
    assert_eq!(set["warnings"], json!([]), "{set}");
    let check_table = || {
        let table = zeron_harness::agent_launch::get(HarnessId::Pi);
        assert_eq!(table.binary.as_deref(), Some(custom.as_path()));
        assert_eq!(table.args, ["--extension", "test"]);
        assert_eq!(table.env.get("TOKEN").map(String::as_str), Some(secret));
        assert_eq!(table.env.get("PLAIN").map(String::as_str), Some(plain));
    };
    check_table();
    let get = || json!({"harness": "pi"});
    let got = client.call(methods::GET_AGENT_LAUNCH, get()).await.unwrap();
    assert_eq!(got, set["view"]);
    drop(client);
    shutdown(core).await;

    reset_table();
    assert!(zeron_harness::agent_launch::get(HarnessId::Pi).is_empty());
    let reopened = assemble(dir.path(), found, "device-a");
    check_table();
    let restored = zeron_rpc::memory_client(reopened.rpc_service())
        .call(methods::GET_AGENT_LAUNCH, get())
        .await
        .unwrap();
    assert_eq!(restored, got);
    for reply in [set, got, restored] {
        let text = reply.to_string();
        assert!(text.contains(plain), "{text}");
        assert!(!text.contains(secret), "{text}");
    }
    shutdown(reopened).await;
}

#[tokio::test]
async fn agent_settings_are_closed_to_agents_cloud_and_forwarding_peers() {
    let _test = table_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let core = assemble(dir.path(), found, "device-a");
    let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(core.rpc_service(), "chat-1".into()));
    let local = zeron_rpc::memory_client(core.rpc_service());
    let cloud = "Cloud machines have no agent settings.";
    for method in [
        methods::GET_AGENT_LAUNCH,
        methods::SET_AGENT_LAUNCH,
        methods::GET_AGENT_MODELS,
        methods::SET_AGENT_MODELS,
        methods::GET_USAGE_FALLBACK,
        methods::SET_USAGE_FALLBACK,
        methods::SET_ACP_AGENT_KEY,
        methods::ADD_OWN_AGENT,
        methods::RENAME_OWN_AGENT,
        methods::ADD_ACP_AGENT,
        methods::REMOVE_ACP_AGENT,
    ] {
        let error = agent.call(method, json!({})).await.unwrap_err();
        assert!(error.to_string().contains("isn't open to agents"), "{method}: {error}");
        for (sender, target, refusal) in [
            ("cloud-runner-1", None, cloud),
            (
                "device-b",
                Some("device-c"),
                "Another device's agent settings are changed only from this computer's own Zeron.",
            ),
        ] {
            let params = match target {
                Some(target) => json!({"targetDeviceId": target}),
                None => json!({}),
            };
            let error = peer_call(&core, sender, method, params)
                .await
                .err()
                .unwrap();
            assert_eq!(error.to_string(), refusal, "{sender} {method}");
        }
        let error = local.call(method, json!({"targetDeviceId": "cloud"})).await.unwrap_err();
        assert_eq!(error.to_string(), cloud, "{method}");
    }
    // Another of the owner's devices may read them.
    peer_call(&core, "device-b", methods::GET_AGENT_LAUNCH, json!({"harness": "pi"}))
        .await
        .unwrap();
    shutdown(core).await;
}
