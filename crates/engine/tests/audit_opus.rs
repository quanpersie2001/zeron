use std::sync::Arc;
use serde_json::json;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_proto::HarnessId;
use zeron_rpc::methods;

#[tokio::test]
async fn legacy_home_parent_can_delegate() {
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(HarnessRegistry::new()), HarnessId::Codex, None).unwrap();
    let rpc = core.rpc_service();
    let person = zeron_rpc::memory_client(rpc.clone());
    person.call(methods::MUTATE, json!({"op":"createChat","chatId":"old","deviceId":core.device_id,
        "config":{"harness":"codex","sandbox":"workspace-write","access":"supervised"}})).await.unwrap();
    core.workspace.set_chat_cwd("old", "~").unwrap();
    let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(rpc.clone(), "old".into()));
    // What the MCP server sends for create_chat with no project, folder or device: the parent's cwd.
    let made = agent.call(methods::MUTATE, json!({"op":"createChat","chatId":"kid","deviceId":core.device_id,
        "parentChatId":"old","childKind":"subagent","cwd":"~",
        "config":{"harness":"codex","sandbox":"read-only","access":"supervised"}})).await;
    assert!(made.is_ok());
    let child = core.workspace.chat("kid").unwrap().unwrap();
    assert!(zeron_proto::projectless::is_scratch_cwd(child.cwd.as_deref().unwrap()));
    let own = dir.path().join("own-folder");
    std::fs::create_dir(&own).unwrap();
    core.workspace.set_chat_cwd("old", &own.to_string_lossy()).unwrap();
    agent.call(methods::MUTATE, json!({"op":"createChat","chatId":"own-kid","deviceId":core.device_id,
        "parentChatId":"old","childKind":"subagent","cwd":own,
        "config":{"harness":"codex","sandbox":"read-only","access":"supervised"}})).await.unwrap();
    core.shutdown().await;
}

