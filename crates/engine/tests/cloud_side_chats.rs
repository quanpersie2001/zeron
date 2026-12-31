use std::sync::Arc;

use zeron_engine::{EngineCore, HarnessId, default_registry};
use zeron_rpc::{memory_client, methods};

#[tokio::test]
async fn a_side_chat_of_a_cloud_chat_runs_on_its_machine_without_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let core =
        EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock, None)
            .unwrap();
    core.workspace
        .create_chat_hosted(
            "main",
            None,
            Some("cloud-main"),
            Some("cloud-main"),
            None,
            Some("/home/user/app".into()),
            None,
            None,
        )
        .unwrap();
    let client = memory_client(core.rpc_service());
    let created: serde_json::Value = client
        .call_as(
            methods::MUTATE,
            serde_json::json!({
                "op": "createChat", "chatId": "side", "parentChatId": "main",
                "deviceId": core.workspace.device_id(),
            }),
        )
        .await
        .unwrap();
    assert_eq!(created["deviceId"], "cloud-main");
    let side = core.workspace.chat("side").unwrap().unwrap();
    assert_eq!(side.device_id, "cloud-main", "the side chat runs on its parent's machine");
    assert_eq!(side.parent_chat_id.as_deref(), Some("main"));
    assert_eq!(side.cwd.as_deref(), Some("/home/user/app"));
}

#[tokio::test]
async fn an_explicit_side_of_a_cloud_chat_honors_the_chosen_desktop_and_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let core =
        EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock, None)
            .unwrap();
    core.workspace.create_chat_hosted(
        "main", None, Some("cloud-main"), Some("cloud-main"), None,
        Some("/home/user/app".into()), None, None,
    ).unwrap();
    core.workspace.create_space("desktop-project", &core.device_id, "/desktop/repo", None, false).unwrap();
    let client = memory_client(core.rpc_service());
    for (id, device, project) in [
        ("local-side", core.device_id.as_str(), None),
        ("project-side", core.device_id.as_str(), Some("desktop-project")),
        ("remote-side", "another-desktop", None),
    ] {
        let created: serde_json::Value = client.call_as(methods::MUTATE, serde_json::json!({
            "op": "createChat", "chatId": id, "parentChatId": "main", "childKind": "side",
            "deviceId": device, "spaceId": project, "cwd": "/desktop/repo/worktree", "branch": "feature",
        })).await.unwrap();
        assert_eq!(created["deviceId"], device);
        assert_eq!(created["cwd"], "/desktop/repo/worktree");
        let side = core.workspace.chat(id).unwrap().unwrap();
        assert_eq!(side.device_id, device);
        assert_eq!(side.cwd.as_deref(), Some("/desktop/repo/worktree"));
        assert_eq!(side.branch.as_deref(), Some("feature"));
        assert_eq!(side.space_id.as_deref(), project);
        assert_eq!(side.parent_chat_id.as_deref(), Some("main"));
        assert_eq!(side.child_kind, Some(zeron_proto::ChildKind::Side));
    }
    core.shutdown().await;
}

#[tokio::test]
async fn an_explicit_side_without_a_chosen_host_still_inherits_the_cloud_parent() {
    let dir = tempfile::tempdir().unwrap();
    let core =
        EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock, None)
            .unwrap();
    core.workspace.create_chat_hosted(
        "main", None, Some("cloud-main"), Some("cloud-main"), None,
        Some("/home/user/app".into()), None, None,
    ).unwrap();
    let client = memory_client(core.rpc_service());
    let created: serde_json::Value = client.call_as(methods::MUTATE, serde_json::json!({
        "op": "createChat", "chatId": "side", "parentChatId": "main", "childKind": "side",
    })).await.unwrap();
    assert_eq!(created["deviceId"], "cloud-main");
    assert_eq!(created["cwd"], "/home/user/app");
    core.shutdown().await;
}

#[tokio::test]
async fn a_cloud_side_retry_reports_the_existing_host_and_checkout() {
    let dir = tempfile::tempdir().unwrap();
    let core =
        EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock, None)
            .unwrap();
    core.workspace.create_chat_hosted(
        "main", None, Some("cloud-main"), Some("cloud-main"), None,
        Some("/home/user/app".into()), None, None,
    ).unwrap();
    let client = memory_client(core.rpc_service());
    for (id, host) in [("cloud-side", "cloud-main"), ("desktop-side", "desktop")] {
        core.workspace.create_chat_hosted(
            id, None, Some(host), None, None, Some("/existing/checkout".into()),
            Some("main".into()), Some(zeron_proto::ChildKind::Side),
        ).unwrap();
        let created: serde_json::Value = client.call_as(methods::MUTATE, serde_json::json!({
            "op": "createChat", "chatId": id, "parentChatId": "main", "childKind": "side",
            "deviceId": "cloud-main", "cwd": "/home/user/app",
        })).await.unwrap();
        assert_eq!(created["deviceId"], host);
        assert_eq!(created["cwd"], "/existing/checkout");
        assert_eq!(core.workspace.chat(id).unwrap().unwrap().cwd.as_deref(), Some("/existing/checkout"));
    }
    core.shutdown().await;
}

#[tokio::test]
async fn deleting_a_cloud_chat_deletes_its_cloud_children() {
    let dir = tempfile::tempdir().unwrap();
    let core =
        EngineCore::assemble(dir.path(), Arc::new(default_registry()), HarnessId::Mock, None)
            .unwrap();
    let chat = |id: &str, host: &str, parent: Option<&str>| {
        core.workspace
            .create_chat_hosted(
                id,
                None,
                Some(host),
                Some(host),
                None,
                Some("/home/user/app".into()),
                parent.map(str::to_owned),
                None,
            )
            .unwrap();
    };
    chat("main", "cloud-main", None);
    chat("delegate", "cloud-delegate", Some("main"));
    chat("side", "cloud-main", Some("main"));
    chat("other", "cloud-other", None);
    let client = memory_client(core.rpc_service());
    let _: serde_json::Value = client
        .call_as(
            methods::MUTATE,
            serde_json::json!({ "op": "deleteChat", "chatId": "main" }),
        )
        .await
        .unwrap();
    for gone in ["main", "delegate", "side"] {
        assert!(core.workspace.chat(gone).unwrap().is_none(), "{gone} survived");
    }
    assert!(core.workspace.chat("other").unwrap().is_some(), "another main chat is untouched");
}
