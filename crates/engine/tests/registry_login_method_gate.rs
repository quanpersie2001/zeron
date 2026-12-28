#![cfg(unix)]

use std::{path::PathBuf, sync::Arc, time::Duration};

use serde_json::{Value, json};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::agent_launch;
use zeron_proto::{HarnessId, RegistryAgent};
use zeron_rpc::{RpcReply, RpcService, methods};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-registry-two-methods.py")
}

fn added(id: &str) -> RegistryAgent {
    static AGENTS: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let dir = AGENTS.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var("ZERON_AGENTS_DIR", dir.path()) };
        dir
    });
    std::fs::create_dir_all(dir.path().join(id)).unwrap();
    let record = json!({
        "id": id, "name": id, "version": "1.0.0", "kind": "binary",
        "program": fixture(), "args": [], "env": {}, "verified": true
    });
    std::fs::write(dir.path().join(id).join("agent.json"), record.to_string()).unwrap();
    let agent = RegistryAgent::new(id).unwrap();
    assert!(zeron_harness::acp_registry::installed(agent));
    agent
}

fn has_python() -> bool {
    std::process::Command::new("python3")
        .args(["-c", "pass"])
        .status()
        .is_ok_and(|s| s.success())
}

async fn signed_in_with_second(id: &str, caller: zeron_rpc::Caller, extra: Value) -> Option<Value> {
    let agent = added(id);
    let harness = HarnessId::Registry(agent);
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("device-id"), "device-a").unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(HarnessRegistry::new()), HarnessId::Mock, None).unwrap();
    let service = core.rpc_service();
    let mut params = json!({"harness": harness.as_str(), "provider": "second"});
    params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    let started = zeron_rpc::with_caller(caller.clone(), service.handle(methods::START_AGENT_LOGIN, params)).await;
    let start = match started {
        Ok(RpcReply::Value(start)) => start,
        Ok(_) => panic!("{caller:?}: the sign-in replied with a stream"),
        Err(error) => panic!("{caller:?} couldn't sign in: {error}"),
    };
    let client = zeron_rpc::memory_client(core.rpc_service());
    let mut status = Value::Null;
    for _ in 0..300 {
        let poll = client
            .call(methods::POLL_AGENT_LOGIN, json!({"loginId": start["loginId"]}))
            .await
            .unwrap();
        status = poll["status"].clone();
        if status != json!("pending") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(status, json!("done"), "{caller:?}");
    let kept = agent_launch::get(harness).option(&agent_launch::SIGN_IN_METHOD).cloned();
    core.shutdown().await;
    kept
}

#[tokio::test]
async fn a_registry_sign_in_remembers_its_method_only_for_callers_that_may_change_settings() {
    if !has_python() {
        return;
    }
    let device = zeron_rpc::Caller::Peer { device: Some("device-b".into()) };
    let cloud = zeron_rpc::Caller::Peer { device: Some("cloud-runner-1".into()) };
    assert_eq!(
        signed_in_with_second("gate-local", zeron_rpc::Caller::Local, json!({})).await,
        Some(json!("second"))
    );
    assert_eq!(signed_in_with_second("gate-device", device.clone(), json!({})).await, Some(json!("second")));
    assert_eq!(signed_in_with_second("gate-cloud", cloud, json!({})).await, None);
    assert_eq!(
        signed_in_with_second("gate-relayed", device, json!({"keepSignInMethod": false})).await,
        None
    );
}
