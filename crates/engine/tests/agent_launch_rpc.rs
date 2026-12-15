use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures::stream::BoxStream;
use futures::StreamExt;
use serde_json::{Value, json};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode};
use zeron_rpc::{RpcError, RpcService, methods};

#[path = "support/voice_relay.rs"]
mod voice_relay;

static TABLE_LOCK: Mutex<()> = Mutex::new(());

struct TableGuard<'a> {
    _guard: MutexGuard<'a, ()>,
    env: Vec<(&'static str, Option<OsString>)>,
}

impl Drop for TableGuard<'_> {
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

fn table_guard() -> TableGuard<'static> {
    let guard = TABLE_LOCK.lock().unwrap_or_else(|error| error.into_inner());
    reset_table();
    let env = [
        "CLAUDE_CODE_EXECUTABLE",
        "CODEX_EXECUTABLE",
        "PI_EXECUTABLE",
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

fn assemble(dir: &Path, found: PathBuf) -> EngineCore {
    assemble_on(dir, found, "device-a")
}

fn assemble_on(dir: &Path, found: PathBuf, device: &str) -> EngineCore {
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
    device: Option<&str>,
    method: &str,
    params: Value,
) -> Result<zeron_rpc::RpcReply, RpcError> {
    let service = core.rpc_service();
    zeron_rpc::with_caller(
        zeron_rpc::Caller::Peer { device: device.map(str::to_owned) },
        service.handle(method, params),
    )
    .await
}

fn patch_secret(secret: &str) -> Value {
    json!({
        "harness": "pi",
        "patch": {
            "env": {"put": [{"name": "TOKEN", "value": secret, "secret": true}]}
        }
    })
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
                | methods::GET_ACP_AGENT_ENV
                | methods::SET_ACP_AGENT_ENV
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
    let _test = table_guard();
    let dirs = tempfile::tempdir().unwrap();
    let host_dir = dirs.path().join("host");
    let viewer_dir = dirs.path().join("viewer");
    std::fs::create_dir_all(&host_dir).unwrap();
    let host_found = executable(&host_dir, "host-pi");
    let custom = executable(&host_dir, "custom-pi");
    let host = assemble_on(&host_dir, host_found.clone(), "device-b");
    let calls = Arc::new(Mutex::new(Vec::new()));
    let host_service: Arc<dyn RpcService> = Arc::new(RecordingService {
        inner: host.rpc_service(),
        calls: calls.clone(),
    });
    let (url, room) = voice_relay::fake_device_room().await;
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
    let viewer = assemble_on(&viewer_dir, viewer_found, "device-a");
    let mut links = zeron_rpc::LinkCacheConfig::new(
        url,
        Arc::new(zeron_rpc::StaticToken("test".into())),
    );
    links.probe_timeout = Duration::from_secs(3);
    viewer.set_links(zeron_rpc::LinkCache::new(links));
    let client = zeron_rpc::memory_client(viewer.rpc_service());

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

    let agents = dirs.path().join("agents");
    unsafe { std::env::set_var("ZERON_AGENTS_DIR", &agents) };
    let own = zeron_harness::acp_registry::add_own(
        "Remote env",
        &format!("\"{}\"", custom.display()),
    )
    .unwrap();
    let env_params = json!({"targetDeviceId": "device-b", "id": own.id, "env": "MODE=remote"});
    let key_params = json!({"targetDeviceId": "device-b", "id": own.id, "var": "REMOTE_KEY", "value": "remote-test-value"});
    let get_env_params = json!({"targetDeviceId": "device-b", "id": own.id});
    let set_env = client.call(methods::SET_ACP_AGENT_ENV, env_params.clone()).await;
    let set_key = client.call(methods::SET_ACP_AGENT_KEY, key_params.clone()).await;
    let got_env = client.call(methods::GET_ACP_AGENT_ENV, get_env_params.clone()).await;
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
    let viewer_service = viewer.rpc_service();
    let _ = zeron_rpc::with_caller(
        zeron_rpc::Caller::Peer { device: Some("device-c".into()) },
        viewer_service.handle(methods::START_AGENT_LOGIN, login_params.clone()),
    )
    .await;
    let _ = client.call(methods::START_AGENT_LOGIN, login_params.clone()).await;
    let remove_params = json!({"targetDeviceId": "device-b", "id": own.id});
    let removed = client.call(methods::REMOVE_ACP_AGENT, remove_params.clone()).await;
    unsafe { std::env::remove_var("ZERON_AGENTS_DIR") };
    assert_eq!(set_env.unwrap()["env"], json!("MODE=remote\n"));
    assert_eq!(set_key.unwrap()["ok"], json!(true));
    assert_eq!(got_env.unwrap()["env"], json!("MODE=remote\nsecret REMOTE_KEY\n"));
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
            (methods::SET_ACP_AGENT_ENV.to_owned(), env_params),
            (methods::SET_ACP_AGENT_KEY.to_owned(), key_params),
            (methods::GET_ACP_AGENT_ENV.to_owned(), get_env_params),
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
async fn get_on_an_empty_store_answers_with_the_registry_executable() {
    let _test = table_guard();
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let core = assemble(dir.path(), found.clone());
    let client = zeron_rpc::memory_client(core.rpc_service());

    let view = client
        .call(methods::GET_AGENT_LAUNCH, json!({"harness": "pi"}))
        .await
        .unwrap();

    assert_eq!(view["supported"], json!(true));
    assert_eq!(view["binary"], Value::Null);
    assert_eq!(view["args"], json!(""));
    assert_eq!(view["env"], json!([]));
    assert_eq!(view["resolved"]["path"], json!(found.to_string_lossy()));
    assert_eq!(view["resolved"]["source"], json!("found"));
    let unanswered = client
        .call(methods::GET_AGENT_LAUNCH, json!({"harness": "mock"}))
        .await
        .unwrap();
    assert_eq!(unanswered["supported"], json!(false));
    shutdown(core).await;
}

#[tokio::test]
async fn set_then_get_and_a_secrets_value_is_in_no_reply() {
    let _test = table_guard();
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let custom = executable(dir.path(), "custom-pi");
    let core = assemble(dir.path(), found);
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
    let table = zeron_harness::agent_launch::get(HarnessId::Pi);
    assert_eq!(table.binary.as_deref(), Some(custom.as_path()));
    assert_eq!(table.args, ["--extension", "test"]);
    assert_eq!(table.env.get("TOKEN").map(String::as_str), Some(secret));

    let got = client
        .call(methods::GET_AGENT_LAUNCH, json!({"harness": "pi"}))
        .await
        .unwrap();
    assert_eq!(got, set["view"]);
    for reply in [set, got] {
        let text = reply.to_string();
        assert!(text.contains(plain), "{text}");
        assert!(!text.contains(secret), "{text}");
    }
    shutdown(core).await;
}

#[tokio::test]
async fn errors_are_values_change_nothing_and_bad_params_echo_no_value() {
    let _test = table_guard();
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let core = assemble(dir.path(), found);
    let client = zeron_rpc::memory_client(core.rpc_service());
    client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({"harness": "pi", "patch": {"args": "--extension kept"}}),
        )
        .await
        .unwrap();
    let before = std::fs::read(dir.path().join("agent-launch.json")).unwrap();

    let refused = client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({"harness": "pi", "patch": {"binary": "relative-agent"}}),
        )
        .await
        .unwrap();

    assert_eq!(refused["ok"], json!(false), "{refused}");
    assert_eq!(refused["errors"][0]["field"], json!("binary"));
    assert_eq!(refused["errors"][0]["code"], json!("not_absolute"));
    assert_eq!(std::fs::read(dir.path().join("agent-launch.json")).unwrap(), before);
    let table = zeron_harness::agent_launch::get(HarnessId::Pi);
    assert_eq!(table.args, ["--extension", "kept"]);
    assert_eq!(table.binary, None);
    let got = client
        .call(methods::GET_AGENT_LAUNCH, json!({"harness": "pi"}))
        .await
        .unwrap();
    assert_eq!(got["args"], json!("--extension kept"));
    assert_eq!(got["binary"], Value::Null);

    let secret = "malformed-param-secret";
    let mut malformed = patch_secret(secret);
    malformed["patch"]["binary"] = json!(7);
    let error = match core
        .rpc_service()
        .handle(methods::SET_AGENT_LAUNCH, malformed)
        .await
    {
        Err(error) => error,
        Ok(_) => panic!("malformed launch settings were accepted"),
    };
    assert!(
        matches!(&error, RpcError::BadParams(message) if message == "expected {harness, patch}"),
        "{error}"
    );
    assert!(!error.to_string().contains(secret), "{error}");
    shutdown(core).await;
}

#[tokio::test]
async fn agents_peers_and_cloud_targets_may_not_change_launch_settings() {
    let _test = table_guard();
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let core = assemble(dir.path(), found);
    let patch = json!({"harness": "pi", "patch": {"args": "--extension test"}});
    let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(
        core.rpc_service(),
        "chat-1".into(),
    ));
    for (method, params) in [
        (methods::GET_AGENT_LAUNCH, json!({"harness": "pi"})),
        (methods::SET_AGENT_LAUNCH, patch.clone()),
        (methods::RENAME_OWN_AGENT, json!({"id": "own.remote", "name": "Renamed"})),
    ] {
        let error = agent.call(method, params).await.unwrap_err();
        assert!(error.to_string().contains("isn't open to agents"), "{method}: {error}");
    }

    let service = core.rpc_service();
    for (method, params) in [
        (methods::GET_AGENT_LAUNCH, json!({"targetDeviceId": "device-b", "harness": "pi"})),
        (
            methods::SET_AGENT_LAUNCH,
            json!({"targetDeviceId": "device-b", "harness": "pi", "patch": {"args": "--extension test"}}),
        ),
        (methods::GET_ACP_AGENT_ENV, json!({"targetDeviceId": "device-b", "id": "own.remote"})),
        (
            methods::SET_ACP_AGENT_ENV,
            json!({"targetDeviceId": "device-b", "id": "own.remote", "env": "PATH=/tmp/x"}),
        ),
        (
            methods::SET_ACP_AGENT_KEY,
            json!({"targetDeviceId": "device-b", "id": "own.remote", "var": "TOKEN", "value": "peer-test-value"}),
        ),
        (
            methods::ADD_OWN_AGENT,
            json!({"targetDeviceId": "device-b", "name": "Peer agent", "command": "/tmp/x", "env": "PATH=/tmp/x"}),
        ),
        (
            methods::RENAME_OWN_AGENT,
            json!({"targetDeviceId": "device-b", "id": "own.remote", "name": "Peer renamed"}),
        ),
        (methods::ADD_ACP_AGENT, json!({"targetDeviceId": "device-b", "id": "remote-agent"})),
        (methods::REMOVE_ACP_AGENT, json!({"targetDeviceId": "device-b", "id": "own.remote"})),
    ] {
        for caller in [
            zeron_rpc::Caller::Peer { device: Some("device-b".into()) },
            zeron_rpc::Caller::Peer { device: Some("cloud-runner-1".into()) },
            zeron_rpc::Caller::Agent { chat: Some("chat-1".into()) },
        ] {
            let forwarded = zeron_rpc::with_caller(caller.clone(), service.handle(method, params.clone())).await;
            let error = match forwarded {
                Err(error) => error,
                Ok(_) => panic!("{caller:?} forwarded launch settings with {method}"),
            };
            let refusal = match (&caller, method) {
                (zeron_rpc::Caller::Peer { device: Some(device) }, methods::REMOVE_ACP_AGENT)
                    if device.starts_with("cloud") =>
                {
                    "A Cloud machine can't remove agents."
                }
                (zeron_rpc::Caller::Peer { device: Some(device) }, methods::ADD_ACP_AGENT)
                    if device.starts_with("cloud") =>
                {
                    "A Cloud machine can't add agents."
                }
                (zeron_rpc::Caller::Peer { device: Some(device) }, _) if device.starts_with("cloud") =>
                {
                    "Agents on Cloud have no launch settings."
                }
                (_, methods::REMOVE_ACP_AGENT) => {
                    "An agent is removed from another device only from this computer's own Zeron."
                }
                (_, methods::ADD_ACP_AGENT) => {
                    "An agent is added to another device only from this computer's own Zeron."
                }
                _ => "An agent's launch settings are read or changed on another device only from this computer's own Zeron.",
            };
            assert_eq!(error.to_string(), refusal, "{caller:?} {method}");
        }
    }

    let client = zeron_rpc::memory_client(core.rpc_service());
    for target in ["cloud", "cloud-session-1"] {
        for (method, params) in [
            (methods::GET_AGENT_LAUNCH, json!({"targetDeviceId": target, "harness": "pi"})),
            (
                methods::SET_AGENT_LAUNCH,
                json!({"targetDeviceId": target, "harness": "pi", "patch": {"args": "--extension test"}}),
            ),
            (methods::GET_ACP_AGENT_ENV, json!({"targetDeviceId": target, "id": "own.remote"})),
            (
                methods::SET_ACP_AGENT_ENV,
                json!({"targetDeviceId": target, "id": "own.remote", "env": "TOKEN=cloud-env-value"}),
            ),
            (
                methods::SET_ACP_AGENT_KEY,
                json!({"targetDeviceId": target, "id": "own.remote", "var": "TOKEN", "value": "cloud-key-value"}),
            ),
            (
                methods::ADD_OWN_AGENT,
                json!({"targetDeviceId": target, "name": "Cloud agent", "command": "/tmp/x", "env": "TOKEN=x"}),
            ),
            (
                methods::RENAME_OWN_AGENT,
                json!({"targetDeviceId": target, "id": "own.remote", "name": "Cloud renamed"}),
            ),
            (methods::ADD_ACP_AGENT, json!({"targetDeviceId": target, "id": "remote-agent"})),
            (methods::REMOVE_ACP_AGENT, json!({"targetDeviceId": target, "id": "own.remote"})),
        ] {
            let error = client.call(method, params).await.unwrap_err();
            let refusal = match method {
                methods::ADD_ACP_AGENT => "A Cloud machine can't add agents.",
                methods::REMOVE_ACP_AGENT => "A Cloud machine can't remove agents.",
                _ => "Agents on Cloud have no launch settings.",
            };
            assert_eq!(error.to_string(), refusal, "{target} {method}");
        }
    }
    shutdown(core).await;
}

#[tokio::test]
async fn cloud_peers_may_not_use_launch_settings_but_other_peers_may() {
    let _test = table_guard();
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let core = assemble(dir.path(), found);

    for (method, params) in [
        (methods::GET_AGENT_LAUNCH, json!({"harness": "pi"})),
        (
            methods::SET_AGENT_LAUNCH,
            json!({"harness": "pi", "patch": {"args": "--extension test"}}),
        ),
        (methods::GET_ACP_AGENT_ENV, json!({"id": "own.remote"})),
        (methods::SET_ACP_AGENT_ENV, json!({"id": "own.remote", "env": "PATH=/tmp/x"})),
        (
            methods::SET_ACP_AGENT_KEY,
            json!({"id": "own.remote", "var": "TOKEN", "value": "peer-test-value"}),
        ),
        (
            methods::ADD_OWN_AGENT,
            json!({"name": "Peer agent", "command": "/tmp/x", "env": "PATH=/tmp/x"}),
        ),
        (methods::RENAME_OWN_AGENT, json!({"id": "own.remote", "name": "Peer renamed"})),
        (methods::ADD_ACP_AGENT, json!({"id": "remote-agent"})),
        (methods::REMOVE_ACP_AGENT, json!({"id": "own.remote"})),
    ] {
        let error = match peer_call(&core, Some("cloud-runner-1"), method, params).await {
            Err(error) => error,
            Ok(_) => panic!("a Cloud peer used {method}"),
        };
        let refusal = match method {
            methods::ADD_ACP_AGENT => "A Cloud machine can't add agents.",
            methods::REMOVE_ACP_AGENT => "A Cloud machine can't remove agents.",
            _ => "Agents on Cloud have no launch settings.",
        };
        assert_eq!(error.to_string(), refusal, "{method}");
    }

    for device in [Some("device-b"), None] {
        for (method, params) in [
            (methods::GET_AGENT_LAUNCH, json!({"harness": "pi"})),
            (
                methods::SET_AGENT_LAUNCH,
                json!({"harness": "pi", "patch": {"args": "--extension test"}}),
            ),
        ] {
            match peer_call(&core, device, method, params).await {
                Ok(zeron_rpc::RpcReply::Value(_)) => {}
                Ok(_) => panic!("{method} replied with a stream"),
                Err(error) => panic!("{method} refused peer {device:?}: {error}"),
            }
        }
    }
    shutdown(core).await;
}

#[tokio::test]
async fn non_string_targets_are_refused_and_empty_targets_are_absent() {
    let _test = table_guard();
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let core = assemble(dir.path(), found);
    let store = dir.path().join("agent-launch.json");
    let before = std::fs::read(&store).ok();
    let service = core.rpc_service();

    for (method, params) in [
        (methods::GET_AGENT_LAUNCH, json!({"targetDeviceId": 7, "harness": "pi"})),
        (
            methods::SET_AGENT_LAUNCH,
            json!({"targetDeviceId": 7, "harness": "pi", "patch": {"args": "--extension bad"}}),
        ),
    ] {
        let error = match service.handle(method, params).await {
            Err(error) => error,
            Ok(_) => panic!("a non-string target reached {method}"),
        };
        assert!(
            matches!(&error, RpcError::BadParams(message) if message == "targetDeviceId must be a device id"),
            "{method}: {error}"
        );
    }
    assert_eq!(std::fs::read(&store).ok(), before);
    assert!(zeron_harness::agent_launch::get(HarnessId::Pi).is_empty());

    for (method, params) in [
        (methods::GET_AGENT_LAUNCH, json!({"targetDeviceId": "", "harness": "pi"})),
        (
            methods::SET_AGENT_LAUNCH,
            json!({"targetDeviceId": "", "harness": "pi", "patch": {"args": "--extension local"}}),
        ),
    ] {
        service
            .handle(method, params)
            .await
            .unwrap_or_else(|error| panic!("{method} with an empty target did not apply here: {error}"));
    }
    assert_eq!(zeron_harness::agent_launch::get(HarnessId::Pi).args, ["--extension", "local"]);
    shutdown(core).await;
}

#[tokio::test]
async fn settings_are_in_force_again_after_a_second_engine_opens_the_folder() {
    let _test = table_guard();
    let dir = tempfile::tempdir().unwrap();
    let found = executable(dir.path(), "found-pi");
    let first = assemble(dir.path(), found.clone());
    let client = zeron_rpc::memory_client(first.rpc_service());
    client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({
                "harness": "pi",
                "patch": {
                    "args": "--extension persisted",
                    "env": {"put": [{"name": "PLAIN", "value": "persisted", "secret": false}]}
                }
            }),
        )
        .await
        .unwrap();
    shutdown(first).await;
    reset_table();
    assert!(zeron_harness::agent_launch::get(HarnessId::Pi).is_empty());

    let second = assemble(dir.path(), found);
    let table = zeron_harness::agent_launch::get(HarnessId::Pi);
    assert_eq!(table.args, ["--extension", "persisted"]);
    assert_eq!(table.env.get("PLAIN").map(String::as_str), Some("persisted"));
    let client = zeron_rpc::memory_client(second.rpc_service());
    let view = client
        .call(methods::GET_AGENT_LAUNCH, json!({"harness": "pi"}))
        .await
        .unwrap();
    assert_eq!(view["args"], json!("--extension persisted"));
    assert_eq!(
        view["env"],
        json!([{"name": "PLAIN", "secret": false, "value": "persisted"}])
    );
    shutdown(second).await;
}
