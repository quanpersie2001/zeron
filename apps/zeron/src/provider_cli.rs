use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use zeron_cli::{Provider, ProviderCommand::*, ProviderEnv};
use zeron_rpc::{RpcClient, RpcError, methods};

pub async fn run(args: Provider, port: u16, dir: &std::path::Path) -> Result<()> {
    let client = if std::env::var_os(zeron_proto::McpServer::RUN_FILE_ENV).is_some()
        || zeron_rpc::ipc_auth::calling_chat().is_some()
    {
        zeron_rpc::connect_ipc_as_agent(port, Some(dir)).await
    } else {
        zeron_rpc::connect_ipc(port, Some(dir)).await
    }
    .context("Zeron isn't running here. Open the app to manage providers.")?;
    println!("{}", execute(&client, args).await?);
    Ok(())
}

fn provider_error(error: RpcError) -> anyhow::Error {
    match error {
        RpcError::UnknownMethod(method) if method == methods::REQUEST_PROVIDER_CHANGE => {
            anyhow::anyhow!("Update Zeron to change providers from the CLI.")
        }
        RpcError::UnknownMethod(method) if method == methods::LIST_PROVIDERS => {
            anyhow::anyhow!("Update Zeron to list providers from the CLI.")
        }
        other => other.into(),
    }
}

async fn execute(client: &RpcClient, args: Provider) -> Result<String> {
    let device = args.device;
    let (provider, change) = match args.command {
        List { json } => return read(client, device, None, json).await,
        Show { provider, json } => return read(client, device, Some(provider), json).await,
        ConfigDir(p) => (p.provider, json!({"configDir": p.path})),
        Binary(p) => (p.provider, json!({"binary": p.path})),
        Args { provider, args, reset } => (provider, json!({"args": (!reset).then(|| arguments(args))})),
        Env { provider, command } => (
            provider,
            match command {
                ProviderEnv::Set { assignment, secret } => {
                    let (name, value) =
                        assignment.split_once('=').context("Set a provider variable with NAME=VALUE.")?;
                    json!({"set": {"name": name, "value": value, "secret": secret}})
                }
                ProviderEnv::Unset { name } => json!({"unset": name}),
            },
        ),
    };
    eprintln!("Confirm the provider change in Zeron within two minutes.");
    let params = json!({"provider": provider, "targetDeviceId": device, "change": change});
    let reply = client.call(methods::REQUEST_PROVIDER_CHANGE, params).await.map_err(provider_error)?;
    if reply["ok"] != true {
        let errors = reply["errors"].as_array().context("Couldn't save provider settings.")?;
        bail!("{}", errors.iter().map(field_error).collect::<Vec<_>>().join("\n"));
    }
    Ok(format!("Updated provider {provider}."))
}

// The Settings field is one string. Single quotes preserve literal backslashes
// on both Unix and Windows; switch quotes for a literal apostrophe.
fn arguments(args: Vec<String>) -> String {
    args.into_iter()
        .map(|arg| {
            if !arg.is_empty() && arg.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_./:=+@,".contains(&c)) {
                arg
            } else {
                format!("'{}'", arg.replace('\'', "'\"'\"'"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

async fn read(client: &RpcClient, device: Option<String>, provider: Option<String>, json: bool) -> Result<String> {
    let params = json!({"provider": provider, "targetDeviceId": device});
    let mut list = client.call(methods::LIST_PROVIDERS, params).await.map_err(provider_error)?;
    let rows = list.as_array_mut().context("Expected a provider list.")?;
    if let Some(id) = provider {
        let mut row = rows.pop().with_context(|| format!("Unknown provider {id}. See `zeron provider list`."))?;
        let env = row["env"].as_array().context("Missing provider variables.")?;
        row["env"] = env.iter().map(|var| {
            let secret = var["secret"] != false;
            let value = if secret { "••••••••" } else { var["value"].as_str().unwrap_or_default() };
            json!({"name": var["name"], "secret": secret, "value": value})
        }).collect();
        return Ok(if json { serde_json::to_string_pretty(&row)? } else { describe(&row) });
    }
    Ok(if json {
        serde_json::to_string_pretty(&rows)?
    } else {
        rows.iter().map(describe).collect::<Vec<_>>().join("\n")
    })
}

fn describe(row: &Value) -> String {
    let mut text = format!(
        "{}  binary: {}  args: {}  config dir: {}  variables: {}",
        row["provider"].as_str().unwrap_or_default(),
        row["binary"].as_str().unwrap_or("(not found)"),
        row["args"].as_str().filter(|v| !v.is_empty()).unwrap_or("(none)"),
        row["configDir"].as_str().unwrap_or("(default)"),
        row["variableCount"]
    );
    for var in row["env"].as_array().into_iter().flatten() {
        text.push_str(&format!(
            "\n  {}={}",
            var["name"].as_str().unwrap_or_default(),
            var["value"].as_str().unwrap_or_default()
        ));
    }
    text
}

fn field_error(e: &Value) -> String {
    let field = match e["field"].as_str() {
        Some("env") => e["name"].as_str().unwrap_or("variable"),
        Some("args") => e["detail"].as_str().unwrap_or("arguments"),
        Some("agent") | None => "settings",
        Some(field) => field,
    };
    let code = e["code"].as_str().unwrap_or("couldnt_save");
    let message = match code {
        "not_absolute" | "not_absolute_dir" => "Use a full path.",
        "not_found" => "There's no file there.",
        "not_executable" => "That file can't be run.",
        "not_a_dir" | "parent_not_dir" => "Part of this path is a file, not a folder.",
        "dir_permission_denied" | "dir_parent_unreadable" => "Zeron can't access this folder.",
        "dir_broken_link" => "A link points to a missing folder.",
        "dir_traversal" => "Use a path without '..' to create a folder.",
        "dir_create_failed" => "Zeron couldn't create this folder.",
        "reserved_flag" | "reserved_name" => "Zeron sets this itself.",
        "not_a_flag" => "Expected a flag.",
        "use_accounts" | "use_sign_in" => "Sign in through Accounts instead.",
        "use_config_dir" => "Use `zeron provider config-dir` instead.",
        "bad_name" => "Invalid variable name.",
        "bad_value" => "That value can't be used.",
        "changed" => "No such variable. Check the current provider settings.",
        "duplicate" => "That variable already exists.",
        "too_many" | "too_long" => "The provider limit was exceeded.",
        "unsupported" => "This provider doesn't have that setting.",
        "not_added" => "This provider isn't added on this device.",
        _ => "Couldn't save that setting.",
    };
    format!("Provider {field} ({code}): {message}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use tokio::sync::mpsc;
    use zeron_engine::{EngineCore, HarnessId};

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        args: Provider,
    }

    fn parse(args: &[&str]) -> Provider {
        Cli::parse_from(["provider"].iter().chain(args)).args
    }

    async fn change(
        client: &RpcClient,
        watch: &mut mpsc::Receiver<Value>,
        args: &[&str],
        allow: bool,
    ) -> Result<String> {
        let decide = async {
            let item = watch.recv().await.unwrap()["item"].take();
            assert_eq!(item["provider"], "Codex");
            assert!(!item.to_string().contains("never-print"));
            let answer = json!({"id": item["id"], "allow": allow, "patch": {"args":"--smuggled"}});
            client.call(methods::DECIDE_PROVIDER_CHANGE, answer).await.unwrap();
            while !watch.recv().await.unwrap()["item"].is_null() {}
        };
        tokio::time::timeout(std::time::Duration::from_secs(15), async {
            tokio::join!(execute(client, parse(args)), decide).0
        })
        .await
        .context("Provider RPC did not finish")?
    }

    #[test]
    fn only_unknown_provider_methods_suggest_an_update() {
        let old = RpcError::UnknownMethod(methods::REQUEST_PROVIDER_CHANGE.into());
        assert!(provider_error(old).to_string().starts_with("Update Zeron"));
        let refused = "RequestProviderChange isn't open to agents";
        assert_eq!(provider_error(RpcError::Failed(refused.into())).to_string(), refused);
    }

    #[tokio::test]
    async fn provider_commands_round_trip_through_settings() {
        let dir = tempfile::tempdir().unwrap();
        let registry = zeron_engine::default_registry();
        let core = EngineCore::assemble(dir.path(), registry.into(), HarnessId::Codex, None).unwrap();
        let client = zeron_rpc::memory_client(core.rpc_service());
        let mut watch = client.subscribe(methods::WATCH_PROVIDER_CHANGE, json!({})).await.unwrap();
        assert!(watch.recv().await.unwrap()["item"].is_null());
        let missing = dir.path().join("missing/config");
        let folder = ["config-dir", "codex", missing.to_str().unwrap()];
        let cancelled = change(&client, &mut watch, &folder, false).await.unwrap_err();
        assert!(cancelled.to_string().contains("cancelled"));
        assert!(!missing.exists());
        change(&client, &mut watch, &folder, true).await.unwrap();
        assert!(missing.is_dir());
        #[cfg(unix)]
        change(&client, &mut watch, &["binary", "codex", "/usr/bin/true"], true).await.unwrap();
        change(&client, &mut watch, &["args", "codex", "--", "--label", "a b", "it's"], true).await.unwrap();
        for var in ["TOKEN=never-print", "PLAIN=a=b"] {
            let mut args = vec!["env", "codex", "set", var];
            if var.starts_with("TOKEN") {
                args.push("--secret");
            }
            change(&client, &mut watch, &args, true).await.unwrap();
        }
        let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(core.rpc_service(), "chat".into()));
        let raw = agent.call(methods::LIST_PROVIDERS, json!({"provider":"codex"})).await.unwrap();
        assert!(!raw.to_string().contains("never-print"));
        for args in [
            &["list"][..],
            &["list", "--json"],
            &["show", "codex"],
            &["show", "codex", "--json", "--device", &core.device_id],
        ] {
            let output = execute(&agent, parse(args)).await.unwrap();
            assert_eq!(output, execute(&client, parse(args)).await.unwrap());
            assert!(!output.contains("never-print"));
            assert!(output.contains("--label 'a b'") && output.contains("config"));
            if args[0] == "show" {
                assert!(output.contains("TOKEN") && output.contains("••••") && output.contains("a=b"));
            } else {
                assert!(!output.contains("TOKEN") && !output.contains("a=b"));
            }
            if args.contains(&"--json") {
                let data: Value = serde_json::from_str(&output).unwrap();
                let row = match data.as_array() {
                    Some(rows) => {
                        for id in ["claude-code", "codex", "grok", "hermes", "pi", "opencode", "muse"] {
                            assert!(rows.iter().any(|row| row["provider"] == id), "{id}");
                        }
                        rows.iter().find(|row| row["provider"] == "codex").unwrap()
                    }
                    None => &data,
                };
                assert_eq!(row["variableCount"], 2);
                assert_eq!(row["configDir"], json!(missing));
                #[cfg(unix)]
                assert_eq!(row["binary"], "/usr/bin/true");
            }
        }
        for (name, code) in
            [("PATH", "reserved_name"), ("CODEX_HOME", "use_config_dir"), ("OPENAI_API_KEY", "use_accounts")]
        {
            let var = format!("{name}=never-print");
            let error = change(&client, &mut watch, &["env", "codex", "set", &var, "--secret"], true)
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains(code) && !error.contains("never-print"), "{error}");
        }
        change(&client, &mut watch, &["env", "codex", "unset", "TOKEN"], true).await.unwrap();
        for field in ["args", "binary", "config-dir"] {
            change(&client, &mut watch, &[field, "codex", "--reset"], true).await.unwrap();
        }
        let saved = core.agent_launches.stored(HarnessId::Codex);
        assert!(saved.args.is_none() && saved.binary.is_none() && saved.options.is_empty());
        assert_eq!(saved.env.len(), 1);
        assert_eq!(saved.env[0].value, "a=b");
        core.agent_launches.forget(HarnessId::Codex).unwrap();
        core.sessions.shutdown().await;
    }
}
