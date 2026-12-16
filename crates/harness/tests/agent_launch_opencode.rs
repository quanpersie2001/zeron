#![cfg(unix)]

use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use tokio::sync::{Mutex, MutexGuard};
use zeron_harness::{
    Harness, OpencodeHarness,
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::HarnessId;

static LOCK: Mutex<()> = Mutex::const_new(());

struct LaunchGuard {
    _lock: MutexGuard<'static, ()>,
}

impl Drop for LaunchGuard {
    fn drop(&mut self) {
        agent_launch::set(HarnessId::Opencode, AgentLaunch::default());
        zeron_harness::catalog_env::set(HarnessId::Opencode, BTreeMap::new());
    }
}

async fn launch_guard() -> LaunchGuard {
    let lock = LOCK.lock().await;
    agent_launch::set(HarnessId::Opencode, AgentLaunch::default());
    LaunchGuard { _lock: lock }
}

fn write_opencode(dir: &Path, name: &str) -> PathBuf {
    let exe = dir.join(name);
    let log = dir.join("invocations.log");
    let script = format!(
        r#"#!/usr/bin/env node
const fs = require('node:fs');
const http = require('node:http');
if (process.argv.includes('--version')) {{ console.log('1.14.0'); process.exit(0); }}
fs.appendFileSync({log:?}, JSON.stringify({{
  exe: {name:?},
  argv: process.argv.slice(2),
  launch: process.env.OPENCODE_LAUNCH_TEST ?? null,
  run: process.env.OPENCODE_RUN_TEST ?? null,
  client: process.env.OPENCODE_CLIENT ?? null,
}}) + '\n');
const port = Number(process.argv[process.argv.indexOf('--port') + 1]);
http.createServer((req, res) => {{
  res.setHeader('content-type', 'application/json');
  if (req.url.startsWith('/global/health')) {{ res.end(JSON.stringify({{version: '1.14.0'}})); return; }}
  if (req.url.startsWith('/command')) {{
    res.end(JSON.stringify([{{name: process.env.OPENCODE_LAUNCH_TEST || 'none', description: 'x'}}]));
    return;
  }}
  res.statusCode = 404; res.end('{{}}');
}}).listen(port, '127.0.0.1', () => console.log(`opencode server listening on http://127.0.0.1:${{port}}`));
"#,
        log = log.display().to_string(),
    );
    std::fs::write(&exe, script).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    exe
}

fn invocations(dir: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(dir.join("invocations.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn launch(binary: Option<PathBuf>, args: &[&str], env: &[(&str, &str)]) -> AgentLaunch {
    AgentLaunch {
        binary,
        args: args.iter().map(|arg| arg.to_string()).collect(),
        env: env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        ..Default::default()
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_configured_binary_args_and_env_reach_opencode_serve() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let configured = write_opencode(dir.path(), "configured-opencode");
    let other = write_opencode(dir.path(), "other-opencode");
    agent_launch::set(
        HarnessId::Opencode,
        launch(
            Some(configured.clone()),
            &["--log-level", "DEBUG"],
            &[
                ("OPENCODE_LAUNCH_TEST", "configured"),
                ("OPENCODE_RUN_TEST", "configured"),
                ("OPENCODE_CLIENT", "configured"),
            ],
        ),
    );
    zeron_harness::catalog_env::set(
        HarnessId::Opencode,
        BTreeMap::from([("OPENCODE_RUN_TEST".to_string(), "catalog".to_string())]),
    );
    let previous = std::env::var_os("OPENCODE_EXECUTABLE");
    unsafe {
        std::env::set_var("OPENCODE_EXECUTABLE", &other);
    }
    let harness = OpencodeHarness::new();
    let path = harness.executable_path();
    let commands = harness.commands_for(dir.path()).await;
    unsafe {
        match previous {
            Some(value) => std::env::set_var("OPENCODE_EXECUTABLE", value),
            None => std::env::remove_var("OPENCODE_EXECUTABLE"),
        }
    }
    assert_eq!(path, Some(configured));
    assert_eq!(commands.unwrap()[0].name, "configured");
    let invocations = invocations(dir.path());
    assert_eq!(invocations.len(), 1, "{invocations:?}");
    let serve = &invocations[0];
    assert_eq!(serve["exe"], "configured-opencode");
    let argv: Vec<&str> = serve["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|arg| arg.as_str().unwrap())
        .collect();
    assert_eq!(argv[..2], ["serve", "--port"]);
    assert_eq!(
        argv[3..],
        ["--hostname", "127.0.0.1", "--log-level", "DEBUG"]
    );
    assert_eq!(serve["launch"], "configured");
    assert_eq!(serve["run"], "catalog");
    assert_eq!(serve["client"], "zeron");
}

#[tokio::test(flavor = "current_thread")]
async fn a_configured_binary_that_cant_run_is_refused_instead_of_searched_for() {
    let _guard = launch_guard().await;
    let missing = PathBuf::from("/nonexistent/opencode");
    agent_launch::set(HarnessId::Opencode, launch(Some(missing.clone()), &[], &[]));
    let harness = OpencodeHarness::new();
    assert!(!harness.installed());
    assert_eq!(harness.executable_path(), None);
    let error = harness
        .commands_for(std::env::temp_dir().as_path())
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        zeron_harness::HarnessError::NotInstalled(format!(
            "{} can't be run. Change it in Settings › Providers › OpenCode.",
            missing.display()
        ))
        .to_string()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn discovered_commands_follow_the_launch_settings() {
    let _guard = launch_guard().await;
    let dir = tempfile::tempdir().unwrap();
    let exe = write_opencode(dir.path(), "opencode");
    agent_launch::set(
        HarnessId::Opencode,
        launch(Some(exe.clone()), &[], &[("OPENCODE_LAUNCH_TEST", "first")]),
    );
    let harness = OpencodeHarness::new();
    assert_eq!(harness.commands().await.unwrap()[0].name, "first");
    assert_eq!(harness.commands().await.unwrap()[0].name, "first");
    assert_eq!(
        invocations(dir.path()).len(),
        1,
        "the second call is cached"
    );
    agent_launch::set(
        HarnessId::Opencode,
        launch(Some(exe), &[], &[("OPENCODE_LAUNCH_TEST", "second")]),
    );
    assert_eq!(harness.commands().await.unwrap()[0].name, "second");
}
