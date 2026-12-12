#![cfg(unix)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Value, json};
use zeron_engine::registry::RunEnvironment;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, RunRequest, SandboxLevel};
use zeron_rpc::methods;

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

struct ChildDirs {
    home: PathBuf,
    claude_config: PathBuf,
}

#[async_trait::async_trait]
impl RunEnvironment for ChildDirs {
    async fn prepare(
        &self,
        harness: HarnessId,
        _chat_id: Option<&str>,
        request: &mut RunRequest,
    ) -> Result<(), String> {
        if harness == HarnessId::ClaudeCode {
            request
                .env
                .entry("HOME".into())
                .or_insert_with(|| self.home.to_string_lossy().into_owned());
            request
                .env
                .entry("CLAUDE_CONFIG_DIR".into())
                .or_insert_with(|| self.claude_config.to_string_lossy().into_owned());
        }
        Ok(())
    }
}

struct SharedAccountEnv;

#[async_trait::async_trait]
impl RunEnvironment for SharedAccountEnv {
    async fn prepare(
        &self,
        _harness: HarnessId,
        _chat_id: Option<&str>,
        request: &mut RunRequest,
    ) -> Result<(), String> {
        request
            .env
            .entry("ZT_SHARED".into())
            .or_insert_with(|| "account".into());
        Ok(())
    }
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn fake_claude(binary: &Path, records: &Path) {
    std::fs::create_dir_all(records).unwrap();
    let script = r#"#!/bin/sh
record=__RECORD__
mode=run
for arg in "$@"; do
    if [ "$arg" = "--version" ]; then
        mode=version
    fi
done
capture="$record/invocation.$$"
tmp="$capture.tmp"
{
    echo "mode=$mode"
    echo "argc=$#"
    i=0
    for arg in "$@"; do
        i=$((i + 1))
        printf 'arg%s=%s\n' "$i" "$arg"
    done
    printf 'foo=%s\n' "${FOO-}"
    printf 'shared=%s\n' "${ZT_SHARED-}"
} > "$tmp"
mv "$tmp" "$capture"
if [ "$mode" = "version" ]; then
    echo "claude 2.1.400"
    exit 0
fi
started=0
while IFS= read -r line; do
    case "$line" in
        *'"request_id":"zeron_initialize"'*)
            printf '%s\n' '{"type":"control_response","response":{"subtype":"success","request_id":"zeron_initialize","response":{}}}'
            ;;
        *'"type":"user"'*)
            if [ "$started" = 0 ]; then
                printf '%s\n' '{"type":"system","subtype":"init","cwd":"/tmp","session_id":"sess-e2e","tools":[],"mcp_servers":[],"model":"fake-claude","permissionMode":"bypassPermissions","apiKeySource":"none"}'
                started=1
            fi
            printf '%s\n' "$line"
            printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"reply"}},"session_id":"sess-e2e"}'
            printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"duration_ms":1,"duration_api_ms":1,"num_turns":1,"result":"reply","session_id":"sess-e2e","total_cost_usd":0.0,"usage":{"input_tokens":1,"output_tokens":1}}'
            ;;
        *'"type":"control_request"'*)
            rid=$(printf '%s' "$line" | sed -n 's/.*"request_id"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
            if [ -n "$rid" ]; then
                printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{}}}\n' "$rid"
            fi
            ;;
    esac
done
"#;
    std::fs::write(
        binary,
        script.replace("__RECORD__", &shell_quote(&records.to_string_lossy())),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(binary, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[derive(Debug)]
struct Invocation {
    mode: String,
    args: Vec<String>,
    foo: String,
    shared: String,
}

fn invocations(records: &Path) -> Vec<Invocation> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(records)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    let name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("");
                    name.starts_with("invocation.") && !name.ends_with(".tmp")
                })
                .collect()
        })
        .unwrap_or_default();
    paths.sort_by_key(|path| {
        std::fs::metadata(path)
            .and_then(|metadata| metadata.modified())
            .ok()
    });
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let mut mode = String::new();
            let mut args = BTreeMap::new();
            let mut foo_value = String::new();
            let mut shared = String::new();
            for line in text.lines() {
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                if key == "mode" {
                    mode = value.to_owned();
                } else if key == "foo" {
                    foo_value = value.to_owned();
                } else if key == "shared" {
                    shared = value.to_owned();
                } else if let Some(index) = key
                    .strip_prefix("arg")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    args.insert(index, value.to_owned());
                }
            }
            Invocation {
                mode,
                args: args.into_values().collect(),
                foo: foo_value,
                shared,
            }
        })
        .collect()
}

fn chat_runs(records: &Path) -> Vec<Invocation> {
    invocations(records)
        .into_iter()
        .filter(|invocation| {
            invocation.mode == "run"
                && invocation
                    .args
                    .iter()
                    .any(|arg| arg == "--permission-prompt-tool")
                && !invocation.args.iter().any(|arg| arg == "--system-prompt")
        })
        .collect()
}

fn args_end_with(invocation: &Invocation, expected: &[&str]) -> bool {
    invocation.args.len() >= expected.len()
        && invocation.args[invocation.args.len() - expected.len()..]
            .iter()
            .map(String::as_str)
            .eq(expected.iter().copied())
}

struct Rig {
    core: EngineCore,
    client: zeron_rpc::RpcClient,
    _root: tempfile::TempDir,
    project: PathBuf,
    binary: PathBuf,
    records: PathBuf,
    claude_config: PathBuf,
    messages: AtomicUsize,
}

fn rig() -> Rig {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("engine");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("device-id"), "device-a").unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let home = root.path().join("home");
    let claude_config = root.path().join("claude-config");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&claude_config).unwrap();
    let binary = root.path().join("fake-claude");
    let records = root.path().join("records");
    fake_claude(&binary, &records);

    let registry = HarnessRegistry::new();
    registry.register(Arc::new(zeron_harness::ClaudeHarness::new()));
    registry.set_run_environment(Arc::new(ChildDirs {
        home,
        claude_config: claude_config.clone(),
    }));
    let core =
        EngineCore::assemble(&data, Arc::new(registry), HarnessId::ClaudeCode, None).unwrap();
    core.sessions.set_no_ipc_port();
    let client = zeron_rpc::memory_client(core.rpc_service());
    Rig {
        core,
        client,
        _root: root,
        project,
        binary,
        records,
        claude_config,
        messages: AtomicUsize::new(1),
    }
}

async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never: {what}");
}

fn journal(core: &EngineCore, chat: &str) -> Vec<AgentEvent> {
    core.sessions
        .subscribe(chat, 0)
        .map(|(events, _)| events.into_iter().map(|event| event.event).collect())
        .unwrap_or_default()
}

fn completed(core: &EngineCore, chat: &str) -> usize {
    journal(core, chat)
        .into_iter()
        .filter(|event| {
            matches!(
                event,
                AgentEvent::Done {
                    status: DoneStatus::Completed,
                    ..
                }
            )
        })
        .count()
}

fn errors(core: &EngineCore, chat: &str) -> Vec<String> {
    journal(core, chat)
        .into_iter()
        .filter_map(|event| match event {
            AgentEvent::Error { message } => Some(message),
            _ => None,
        })
        .collect()
}

fn request(project: &Path, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: prompt.into(),
        harness: Some(HarnessId::ClaudeCode),
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: project.to_string_lossy().into_owned(),
        sandbox: SandboxLevel::DangerFullAccess,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        code_mode: false,
        zeron_mcp_only: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        extra_mcp: vec![],
        env: Default::default(),
        system_instructions: None,
        disable_native_subagents: false,
    }
}

impl Rig {
    async fn rpc(&self, method: &str, params: Value) -> Value {
        self.client.call(method, params).await.expect(method)
    }

    async fn create_chat(&self, chat: &str, title: &str) {
        self.rpc(
            methods::MUTATE,
            json!({
                "op": "createChat",
                "chatId": chat,
                "deviceId": self.core.device_id,
                "cwd": self.project.to_string_lossy(),
            }),
        )
        .await;
        self.rpc(
            methods::MUTATE,
            json!({"op": "renameChat", "chatId": chat, "title": title}),
        )
        .await;
    }

    async fn set_launch(&self, patch: Value) -> Value {
        self.rpc(
            methods::SET_AGENT_LAUNCH,
            json!({"harness": "claude-code", "patch": patch}),
        )
        .await
    }

    async fn queue(&self, chat: &str, prompt: &str) {
        let id = self.messages.fetch_add(1, Ordering::Relaxed);
        self.rpc(
            methods::QUEUE_COMMAND,
            json!({
                "chatId": chat,
                "command": {
                    "kind": "run",
                    "messageId": format!("m-{id}"),
                    "request": serde_json::to_value(request(&self.project, prompt)).unwrap(),
                }
            }),
        )
        .await;
    }

    async fn send(&self, chat: &str, prompt: &str) {
        let before = completed(&self.core, chat);
        self.queue(chat, prompt).await;
        wait_for("the fake claude reply", || {
            completed(&self.core, chat) > before
                && !self.core.sessions.turn_in_flight(chat)
                && self.core.sessions.live_run_steerable(chat)
        })
        .await;
    }

    async fn send_error(&self, chat: &str, prompt: &str) -> Vec<String> {
        let before = errors(&self.core, chat).len();
        self.queue(chat, prompt).await;
        wait_for("the launch error", || {
            errors(&self.core, chat).len() > before && !self.core.sessions.turn_in_flight(chat)
        })
        .await;
        errors(&self.core, chat)
    }

    fn write_transcript(&self) {
        let project = self.claude_config.join("projects").join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(
            project.join("sess-e2e.jsonl"),
            "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"earlier\"}}\n",
        )
        .unwrap();
    }

    async fn shutdown(self) {
        let Self { core, client, .. } = self;
        core.shutdown().await;
        drop(client);
        drop(core);
    }
}

fn launch_patch(binary: &Path, args: &str, env: Value) -> Value {
    json!({
        "binary": binary.to_string_lossy(),
        "args": args,
        "env": env,
    })
}

#[tokio::test]
async fn binary_args_and_env_reach_the_real_claude_process() {
    let _test = table_guard();
    let rig = rig();
    let chat = "e2e-launch-basic";
    rig.create_chat(chat, "basic").await;

    let set = rig
        .set_launch(launch_patch(
            &rig.binary,
            "--chrome --disallowedTools WebSearch",
            json!({"put": [{"name": "FOO", "value": "1", "secret": false}]}),
        ))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");
    rig.send(chat, "hello").await;

    let runs = chat_runs(&rig.records);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(
        args_end_with(&runs[0], &["--chrome", "--disallowedTools", "WebSearch"]),
        "{runs:?}"
    );
    assert_eq!(runs[0].foo, "1");
    rig.shutdown().await;
}

#[tokio::test]
async fn changing_args_while_idle_starts_a_process_resuming_the_same_session() {
    let _test = table_guard();
    let rig = rig();
    let chat = "e2e-launch-change";
    rig.create_chat(chat, "change").await;
    let set = rig
        .set_launch(launch_patch(
            &rig.binary,
            "--chrome --disallowedTools WebSearch",
            json!({}),
        ))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");
    rig.send(chat, "first").await;
    assert_eq!(chat_runs(&rig.records).len(), 1);
    rig.write_transcript();

    let set = rig
        .set_launch(json!({"args": "--chrome --disallowedTools WebFetch"}))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");
    rig.send(chat, "second").await;

    let runs = chat_runs(&rig.records);
    assert_eq!(runs.len(), 2, "{runs:?}");
    let resumed = runs
        .iter()
        .find(|invocation| invocation.args.iter().any(|arg| arg == "--resume=sess-e2e"))
        .unwrap_or_else(|| panic!("no resumed process: {runs:?}"));
    assert!(
        args_end_with(resumed, &["--chrome", "--disallowedTools", "WebFetch"]),
        "{runs:?}"
    );
    rig.shutdown().await;
}

#[tokio::test]
async fn unchanged_settings_reuse_the_idle_process() {
    let _test = table_guard();
    let rig = rig();
    let chat = "e2e-launch-reuse";
    rig.create_chat(chat, "reuse").await;
    let set = rig
        .set_launch(launch_patch(&rig.binary, "--chrome", json!({})))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");
    rig.send(chat, "first").await;
    assert_eq!(chat_runs(&rig.records).len(), 1);

    rig.send(chat, "second").await;

    assert_eq!(chat_runs(&rig.records).len(), 1);
    assert_eq!(completed(&rig.core, chat), 2);
    rig.shutdown().await;
}

#[tokio::test]
async fn the_account_environment_wins_over_settings_env() {
    let _test = table_guard();
    let rig = rig();
    let chat = "e2e-launch-account";
    rig.create_chat(chat, "account").await;
    rig.core
        .registry
        .set_account_environment(Arc::new(SharedAccountEnv));
    let set = rig
        .set_launch(launch_patch(
            &rig.binary,
            "--chrome",
            json!({"put": [{"name": "ZT_SHARED", "value": "person", "secret": false}]}),
        ))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");

    rig.send(chat, "hello").await;

    let runs = chat_runs(&rig.records);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0].shared, "account");
    rig.shutdown().await;
}

#[tokio::test]
async fn a_saved_custom_binary_that_disappears_does_not_fall_back() {
    let mut test = table_guard();
    let isolated = tempfile::tempdir().unwrap();
    let home = isolated.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let previous_home = std::env::var_os("HOME");
    unsafe { std::env::set_var("HOME", &home) };
    test.env.push(("HOME", previous_home));
    let previous_login_shell = std::env::var_os("ZERON_NO_LOGIN_SHELL");
    unsafe { std::env::set_var("ZERON_NO_LOGIN_SHELL", "1") };
    test.env
        .push(("ZERON_NO_LOGIN_SHELL", previous_login_shell));
    let fallback_dir = isolated.path().join("fallback-bin");
    std::fs::create_dir_all(&fallback_dir).unwrap();
    let fallback_binary = isolated.path().join("claude-fixture");
    let fallback_records = isolated.path().join("fallback-records");
    fake_claude(&fallback_binary, &fallback_records);
    unsafe { std::env::set_var("CLAUDE_CODE_EXECUTABLE", &fallback_binary) };
    let path_records = isolated.path().join("path-records");
    fake_claude(&fallback_dir.join("claude"), &path_records);
    let path = std::env::var_os("PATH");
    let paths = [
        fallback_dir,
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ];
    unsafe { std::env::set_var("PATH", std::env::join_paths(paths).unwrap()) };
    test.env.push(("PATH", path));
    let rig = rig();
    let chat = "e2e-launch-missing-custom";
    rig.create_chat(chat, "missing custom").await;
    let set = rig
        .set_launch(launch_patch(&rig.binary, "--chrome", json!({})))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");

    std::fs::remove_file(&rig.binary).unwrap();
    let messages = rig.send_error(chat, "after the binary disappeared").await;
    let missing = rig.binary.to_string_lossy();
    assert!(
        messages.iter().any(|message| {
            message.contains(missing.as_ref())
                && message.contains("Settings › Providers › Claude Code")
        }),
        "{messages:?}"
    );
    assert!(chat_runs(&rig.records).is_empty());

    let cleared = rig.set_launch(json!({"binary": null})).await;
    assert_eq!(cleared["ok"], json!(true), "{cleared}");
    rig.send(chat, "with the found binary").await;
    assert_eq!(chat_runs(&fallback_records).len(), 1);
    assert!(chat_runs(&rig.records).is_empty());
    assert!(invocations(&path_records).is_empty());
    rig.shutdown().await;
}

#[tokio::test]
async fn clearing_the_binary_stops_the_script_and_setting_it_again_works() {
    let _test = table_guard();
    let rig = rig();
    let chat = "e2e-launch-clear";
    rig.create_chat(chat, "clear").await;
    let set = rig
        .set_launch(launch_patch(&rig.binary, "--chrome", json!({})))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");
    rig.send(chat, "first").await;
    assert_eq!(chat_runs(&rig.records).len(), 1);

    let missing = rig.project.join("missing-claude");
    unsafe { std::env::set_var("CLAUDE_CODE_EXECUTABLE", &missing) };
    let cleared = rig.set_launch(json!({"binary": null})).await;
    assert_eq!(cleared["ok"], json!(true), "{cleared}");
    let messages = rig.send_error(chat, "without the binary").await;
    assert!(
        messages
            .iter()
            .any(|message| message.contains("does not exist")),
        "{messages:?}"
    );
    assert_eq!(chat_runs(&rig.records).len(), 1);

    let set = rig
        .set_launch(json!({"binary": rig.binary.to_string_lossy()}))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");
    rig.send(chat, "with the binary again").await;
    assert_eq!(chat_runs(&rig.records).len(), 2);
    rig.shutdown().await;
}

#[tokio::test]
async fn a_reserved_flag_is_refused_and_the_next_message_keeps_the_old_args() {
    let _test = table_guard();
    let rig = rig();
    let chat = "e2e-launch-reserved";
    rig.create_chat(chat, "reserved").await;
    let set = rig
        .set_launch(launch_patch(&rig.binary, "--chrome", json!({})))
        .await;
    assert_eq!(set["ok"], json!(true), "{set}");
    rig.send(chat, "first").await;
    assert_eq!(chat_runs(&rig.records).len(), 1);

    let refused = rig.set_launch(json!({"args": "--print"})).await;
    assert_eq!(refused["ok"], json!(false), "{refused}");
    rig.send(chat, "second").await;

    let runs = chat_runs(&rig.records);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert!(args_end_with(&runs[0], &["--chrome"]), "{runs:?}");
    assert_eq!(completed(&rig.core, chat), 2);
    rig.shutdown().await;
}
