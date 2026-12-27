use std::path::PathBuf;
use std::process::Command;

fn zeron(dir: &std::path::Path) -> PathBuf {
    let link = dir.join("zeron");
    #[cfg(unix)]
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_zeron"), &link).unwrap();
    #[cfg(not(unix))]
    std::fs::copy(env!("CARGO_BIN_EXE_zeron"), &link).unwrap();
    link
}

#[cfg(unix)]
#[test]
fn every_subcommand_s_help_is_the_shared_command_line_s() {
    let dir = tempfile::tempdir().unwrap();
    let zeron = zeron(dir.path());
    let version = env!("CARGO_PKG_VERSION");
    for path in zeron_cli::subcommand_paths(version) {
        let out = Command::new(&zeron)
            .args(&path)
            .arg("--help")
            .env("ZERON_DATA_DIR", dir.path())
            .output()
            .unwrap();
        assert!(out.status.success(), "{path:?}: {out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim_end(),
            zeron_cli::help_for(version, &path).trim_end(),
            "zeron {} --help",
            path.join(" ")
        );
    }
}

#[test]
fn version_is_zeron_and_the_workspace_s() {
    let out = Command::new(env!("CARGO_BIN_EXE_zeron"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("zeron {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn a_bad_argument_exits_as_clap_does() {
    let out = Command::new(env!("CARGO_BIN_EXE_zeron"))
        .arg("--no-such-flag")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--no-such-flag"));
}

#[tokio::test]
async fn provider_shell_uses_agent_ipc_and_reports_the_local_decision() {
    use serde_json::json;
    use zeron_engine::{EngineCore, HarnessId};
    use zeron_rpc::{ipc_auth, methods};

    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Default::default(), HarnessId::Codex, None).unwrap();
    core.workspace.create_chat("chat-1", None, Some(&core.device_id), None, None).unwrap();
    core.workspace.rename_chat("chat-1", "Build tools").unwrap();
    let rpc = core.rpc_service();
    let local = zeron_rpc::memory_client(rpc.clone());
    let mut review = local.subscribe(methods::WATCH_PROVIDER_CHANGE, json!({})).await.unwrap();
    assert!(review.recv().await.unwrap()["item"].is_null());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let tokens = ipc_auth::issue_tokens(dir.path()).unwrap();
    let server = tokio::spawn(zeron_rpc::serve_ws_listener_scoped(listener, rpc, tokens));

    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_zeron"));
    command.args(["provider", "args", "codex", "--reset"])
        .env("ZERON_DATA_DIR", dir.path())
        .env("ZERON_IPC_PORT", port.to_string())
        .env("ZERON_RUN_FILE", dir.path().join("run"))
        .env("ZERON_ORIGIN", "chat:chat-1")
        .env_remove("ZERON_CHAT_ID")
        .env_remove(ipc_auth::TOKEN_ENV)
        .env_remove(ipc_auth::TOKEN_FILE_ENV)
        .kill_on_drop(true);
    let cancel = async {
        let item = review.recv().await.unwrap()["item"].take();
        assert_eq!(item["requester"], json!({"chatId": "chat-1", "title": "Build tools"}));
        local.call(methods::DECIDE_PROVIDER_CHANGE, json!({"id": item["id"], "allow": false})).await.unwrap();
    };
    let (output, ()) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::join!(command.output(), cancel)
    }).await.unwrap();
    let output = output.unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success() && stderr.contains("Provider change cancelled."), "{stderr}");
    assert!(!stderr.contains("Update Zeron"));
    server.abort();
    core.shutdown().await;
}
