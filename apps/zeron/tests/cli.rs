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
async fn provider_shell_uses_agent_ipc_and_applies_the_change() {
    use zeron_engine::{EngineCore, HarnessId};
    use zeron_rpc::ipc_auth;

    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Default::default(), HarnessId::Codex, None).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let tokens = ipc_auth::issue_tokens(dir.path()).unwrap();
    // Only the agent token is left to connect with.
    std::fs::remove_file(ipc_auth::token_path(dir.path())).unwrap();
    let server = tokio::spawn(zeron_rpc::serve_ws_listener_scoped(listener, core.rpc_service(), tokens));

    let folder = dir.path().join("codex-home");
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_zeron"));
    command.args(["provider", "config-dir", "codex"])
        .arg(&folder)
        .env("ZERON_DATA_DIR", dir.path())
        .env("ZERON_IPC_PORT", port.to_string())
        .env("ZERON_RUN_FILE", dir.path().join("run"))
        .env("ZERON_ORIGIN", "chat:chat-1")
        .env_remove("ZERON_CHAT_ID")
        .env_remove(ipc_auth::TOKEN_ENV)
        .env_remove(ipc_auth::TOKEN_FILE_ENV)
        .kill_on_drop(true);
    let output = tokio::time::timeout(std::time::Duration::from_secs(15), command.output()).await.unwrap().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "Updated provider codex.");
    assert!(folder.is_dir());
    server.abort();
    core.shutdown().await;
}
