#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use zeron_engine::registry::RunEnvironment;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, RunRequest};
use zeron_rpc::methods;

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
for arg in "$@"; do
    if [ "$arg" = "--version" ]; then
        echo "claude 2.1.400"
        exit 0
    fi
done
capture="$record/invocation.$$"
{
    printf 'foo=%s\n' "${FOO-}"
    printf 'shared=%s\n' "${ZT_SHARED-}"
    printf 'arg=%s\n' "$@"
} > "$capture.tmp"
mv "$capture.tmp" "$capture"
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

fn chat_runs(records: &Path) -> Vec<String> {
    std::fs::read_dir(records)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| !path.to_string_lossy().ends_with(".tmp"))
        .map(|path| std::fs::read_to_string(path).unwrap())
        .filter(|text| {
            let mut args = text.lines().filter_map(|line| line.strip_prefix("arg="));
            args.clone().any(|arg| arg == "--permission-prompt-tool")
                && !args.any(|arg| arg == "--system-prompt")
        })
        .collect()
}

fn completed(core: &EngineCore, chat: &str) -> bool {
    core.sessions.subscribe(chat, 0).is_ok_and(|(events, _)| {
        events.iter().any(|event| {
            matches!(
                event.event,
                AgentEvent::Done {
                    status: DoneStatus::Completed,
                    ..
                }
            )
        })
    })
}

#[tokio::test]
async fn binary_args_and_env_reach_the_real_claude_process_but_account_env_wins() {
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
        claude_config,
    }));
    let core =
        EngineCore::assemble(&data, Arc::new(registry), HarnessId::ClaudeCode, None).unwrap();
    core.sessions.set_no_ipc_port();
    let client = zeron_rpc::memory_client(core.rpc_service());
    let chat = "e2e-launch";
    client
        .call(
            methods::MUTATE,
            json!({
                "op": "createChat", "chatId": chat, "deviceId": core.device_id, "cwd": project,
            }),
        )
        .await
        .unwrap();
    client
        .call(
            methods::MUTATE,
            json!({"op": "renameChat", "chatId": chat, "title": "basic"}),
        )
        .await
        .unwrap();
    core.registry
        .set_account_environment(Arc::new(SharedAccountEnv));
    let set = client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({
                "harness": "claude-code",
                "patch": {
                    "binary": binary,
                    "args": "--chrome --disallowedTools WebSearch",
                    "env": {"put": [
                        {"name": "FOO", "value": "1", "secret": false},
                        {"name": "ZT_SHARED", "value": "person", "secret": false}
                    ]}
                }
            }),
        )
        .await
        .unwrap();
    assert_eq!(set["ok"], true, "{set}");
    client
        .call(
            methods::QUEUE_COMMAND,
            json!({
                "chatId": chat,
                "command": {
                    "kind": "run", "messageId": "m-1",
                    "request": {
                        "prompt": "hello", "harness": HarnessId::ClaudeCode, "cwd": project,
                        "sandbox": "danger-full-access", "autoApprove": true,
                    },
                },
            }),
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !completed(&core, chat)
            || core.sessions.turn_in_flight(chat)
            || !core.sessions.live_run_steerable(chat)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the fake Claude reply");
    let runs = chat_runs(&records);
    assert_eq!(runs.len(), 1, "{runs:?}");
    let run = &runs[0];
    assert!(run.starts_with("foo=1\nshared=account\n"), "{run}");
    assert!(
        run.ends_with("arg=--chrome\narg=--disallowedTools\narg=WebSearch\n"),
        "{run}"
    );
    core.shutdown().await;
}
