use std::sync::Arc;

use zeron_engine::{EngineCore, HarnessId, default_registry};
use zeron_rpc::{memory_client, methods};

#[tokio::test]
async fn personal_engine_exposes_no_hosted_services() {
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        None,
    )
    .unwrap();
    let client = memory_client(core.rpc_service());

    for method in [
        "CloudStatus",
        "CloudEnable",
        "CloudSessionWake",
        "ListCloudBranches",
        "BillingStatus",
        "BillingCheckout",
        "BillingPortal",
        "VaultStatus",
    ] {
        let error = client.call(method, serde_json::json!({})).await.unwrap_err();
        assert!(matches!(error, zeron_rpc::RpcError::UnknownMethod(_)), "{method}: {error}");
    }
    let error = client.call(methods::MUTATE, serde_json::json!({
        "op": "createChat", "chatId": "no-host", "cloud": true,
    })).await.unwrap_err();
    assert!(error.to_string().contains("unavailable"), "{error}");
    assert!(core.workspace.chat("no-host").unwrap().is_none());
    core.shutdown().await;
}

#[tokio::test]
async fn provider_switch_is_refused_for_a_host_that_cannot_switch() {
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(
        dir.path(),
        Arc::new(default_registry()),
        HarnessId::Mock,
        None,
    )
    .unwrap();
    let client = memory_client(core.rpc_service());
    let config =
        |harness: &str| serde_json::json!({ "harness": harness, "sandbox": "workspace-write" });
    let cwd = dir.path().display().to_string();
    for (chat, device) in [
        ("old-host-chat", "cloud-old-machine".to_string()),
        ("own-chat", core.workspace.device_id().to_string()),
    ] {
        core.workspace
            .create_chat(
                chat,
                None,
                Some(&device),
                Some(serde_json::from_value(config("claude-code")).unwrap()),
                Some(cwd.clone()),
            )
            .unwrap();
    }
    let switch = |chat: &str, harness: &str| {
        client.call_as::<serde_json::Value>(
            methods::MUTATE,
            serde_json::json!({ "op": "setChatConfig", "chatId": chat, "config": config(harness) }),
        )
    };
    let refused = switch("old-host-chat", "codex")
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("newer Zeron"), "{refused}");
    switch("old-host-chat", "claude-code").await.unwrap();
    switch("own-chat", "codex").await.unwrap();
    core.shutdown().await;
}
