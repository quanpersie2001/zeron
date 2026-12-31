use super::*;
use serde_json::{Value, json};

impl EngineRpc {
    pub(super) async fn list_providers(&self, params: Value) -> Result<RpcReply, RpcError> {
        let launches = self.agent_launches.clone();
        let registry = self.registry.clone();
        tokio::task::spawn_blocking(move || {
            let provider = params["provider"].as_str();
            let rows = registry
                .descriptors()
                .into_iter()
                .map(|d| d.id)
                .filter(|id| *id != HarnessId::Mock && provider.is_none_or(|p| p == id.as_str()))
                .map(|id| launches.provider_row(id, found_binary(&registry, id), provider.is_some()))
                .collect();
            RpcReply::Value(Value::Array(rows))
        })
        .await
        .map_err(|e| RpcError::Failed(e.to_string()))
    }

    // Agents can't send a launch patch. The engine builds it from one typed
    // change, then saves it exactly as Settings would.
    pub(super) async fn change_provider(&self, params: Value) -> Result<RpcReply, RpcError> {
        let by = match zeron_rpc::caller() {
            zeron_rpc::Caller::Local => "cli".to_owned(),
            zeron_rpc::Caller::Agent { chat } => chat.unwrap_or_else(|| "agent".into()),
            zeron_rpc::Caller::Peer { .. } => {
                return Err(RpcError::Failed("Change this device's providers on the device itself.".into()));
            }
        };
        let Request { provider, target_device_id: device, change } = serde_json::from_value(params)
            .map_err(|_| RpcError::BadParams("Unknown provider or malformed provider change.".into()))?;
        let (field, patch) = change.into_patch();
        let params = json!({"harness": provider, "targetDeviceId": device, "patch": patch});
        let reply = match device.as_deref().filter(|id| *id != self.doc_host.device_id()) {
            Some(target) => self.forward(target, methods::SET_AGENT_LAUNCH, params).await?,
            None => self.set_agent_launch(params).await?,
        };
        if matches!(&reply, RpcReply::Value(saved) if saved["ok"] == true) {
            tracing::info!(provider = provider.as_str(), field, by, device, "provider changed");
        }
        Ok(reply)
    }

    pub(super) async fn set_agent_launch(&self, params: Value) -> Result<RpcReply, RpcError> {
        let p: SetAgentParams<crate::agent_launch::LaunchPatch> = agent_params(params)?;
        if let Some(agent) = p.harness.registry()
            && zeron_harness::acp_registry::record(agent).is_none()
        {
            return RpcReply::value(&json!({
                "ok": false,
                "errors": [{"field": "agent", "code": "not_added"}],
            }));
        }
        let launches = self.agent_launches.clone();
        let registry = self.registry.clone();
        let harness = p.harness;
        let (result, view) = tokio::task::spawn_blocking(move || {
            let result = launches.set(harness, &p.patch);
            let view = agent_launch_view(&launches, &registry, harness);
            (result, view)
        })
        .await
        .map_err(|e| RpcError::Failed(e.to_string()))?;
        match result {
            Ok(warnings) => {
                if let Some(coordinator) = &self.harness_updates {
                    coordinator.launch_changed();
                    coordinator.recheck_binary_soon(harness);
                }
                RpcReply::value(&json!({"ok": true, "view": view, "warnings": warnings}))
            }
            Err(errors) => RpcReply::value(&json!({"ok": false, "errors": errors})),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    provider: HarnessId,
    target_device_id: Option<String>,
    change: Change,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum Change {
    Binary(Option<String>),
    Args(Option<String>),
    ConfigDir(Option<String>),
    Set { name: String, value: String, secret: bool },
    Unset(String),
}

impl Change {
    // The field to log, never its value, and the Settings patch.
    fn into_patch(self) -> (String, Value) {
        match self {
            Self::Binary(path) => ("binary".into(), json!({"binary": path})),
            Self::Args(args) => ("args".into(), json!({"args": args})),
            Self::ConfigDir(path) => ("config_dir".into(), json!({"options": {"config_dir": path}})),
            Self::Set { name, value, secret } => (
                format!("env {name}"),
                json!({"env": {"put": [{"name": name, "value": value, "secret": secret}]}}),
            ),
            Self::Unset(name) => (format!("env {name}"), json!({"env": {"remove": [name]}})),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use methods::{CHANGE_PROVIDER as CHANGE, GET_AGENT_LAUNCH as GET, SET_AGENT_LAUNCH as SET};
    use std::sync::{Arc, Mutex};
    use tracing::instrument::WithSubscriber;
    use zeron_rpc::Caller;

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(bytes)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn an_agent_change_applies_at_once_under_settings_rules_and_logs_no_value() {
        assert!(zeron_rpc::agent_allowed(CHANGE) && zeron_rpc::peer_refused(CHANGE, &Value::Null));
        let _table = crate::agent_launch::test_table();
        let dir = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble(dir.path(), Default::default(), HarnessId::Codex, None).unwrap();
        let rpc = core.rpc_service();
        rpc.handle(methods::MUTATE, json!({"op":"createChat", "chatId":"chat-1", "deviceId":core.device_id,
            "config":{"harness":"codex", "sandbox":"workspace-write", "access":"full-access"}}))
            .await.unwrap();
        let agent = zeron_rpc::agent_service(rpc.clone(), "chat-1".into());
        let request = |change: Value| json!({"provider": "codex", "change": change});
        let folder = dir.path().join("missing/config");

        for method in [GET, SET] {
            let params = json!({"harness": "codex", "patch": {"args": "--smuggled"}});
            assert!(agent.handle(method, params.clone()).await.is_err());
            let caller = Caller::Agent { chat: Some("chat-1".into()) };
            assert!(zeron_rpc::with_caller(caller, rpc.handle(method, params)).await.is_err());
        }
        for device in ["other", "cloud-1"] {
            let caller = Caller::Peer { device: Some(device.into()) };
            let change = request(json!({"configDir": folder}));
            assert!(zeron_rpc::with_caller(caller, rpc.handle(CHANGE, change)).await.is_err());
        }
        let mut cloud = request(json!({"configDir": folder}));
        cloud["targetDeviceId"] = json!("cloud");
        assert!(matches!(agent.handle(CHANGE, cloud).await, Err(RpcError::Failed(s)) if s.contains("Cloud")));

        let mut smuggled = request(json!({"configDir": folder}));
        smuggled["patch"] = json!({"args": "--smuggled"});
        for params in [
            smuggled,
            request(json!({"options": {"sign_in_method": "x"}})),
            request(json!({"args": null, "binary": null})),
            request(json!({"set": {"name": "A", "value": "b", "secret": true, "was": "TOKEN"}})),
        ] {
            assert!(matches!(agent.handle(CHANGE, params).await, Err(RpcError::BadParams(_))));
        }
        for (change, code) in [
            (json!({"set": {"name": "PATH", "value": "x", "secret": false}}), "reserved_name"),
            (json!({"set": {"name": "CODEX_HOME", "value": "x", "secret": false}}), "use_config_dir"),
            (json!({"set": {"name": "OPENAI_API_KEY", "value": "x", "secret": true}}), "use_accounts"),
            (json!({"configDir": "relative"}), "not_absolute_dir"),
        ] {
            let RpcReply::Value(reply) = agent.handle(CHANGE, request(change)).await.unwrap() else { panic!() };
            assert_eq!(reply["errors"][0]["code"], code, "{reply}");
        }
        assert!(!folder.exists());
        assert_eq!(core.agent_launches.stored(HarnessId::Codex), Default::default());

        let log = Log::default();
        let writer = log.clone();
        let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(move || writer.clone()).finish();
        async {
            for change in [
                json!({"configDir": folder}),
                json!({"set": {"name": "TOKEN", "value": "never-log", "secret": true}}),
            ] {
                let RpcReply::Value(reply) = agent.handle(CHANGE, request(change)).await.unwrap() else { panic!() };
                assert_eq!(reply["ok"], true, "{reply}");
                assert!(!reply.to_string().contains("never-log"));
            }
            assert_eq!(core.agent_launches.stored(HarnessId::Codex).env[0].value, "never-log");
            rpc.handle(CHANGE, request(json!({"unset": "TOKEN"}))).await.map(drop).unwrap();
        }
        .with_subscriber(subscriber)
        .await;
        assert!(folder.is_dir());
        assert!(core.agent_launches.stored(HarnessId::Codex).env.is_empty());
        let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<_> = log.lines().filter(|line| line.contains("provider changed")).collect();
        assert_eq!(lines.len(), 3, "{log}");
        for (line, field, by) in [
            (lines[0], "config_dir", "chat-1"),
            (lines[1], "env TOKEN", "chat-1"),
            (lines[2], "env TOKEN", "cli"),
        ] {
            assert!(line.contains(" INFO ") && line.contains("provider=\"codex\""), "{line}");
            assert!(line.contains(&format!("field=\"{field}\" by=\"{by}\"")), "{line}");
        }
        assert!(!log.contains("never-log"), "{log}");
        core.sessions.shutdown().await;
    }
}
