use super::*;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};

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
}

const WAIT: Duration = Duration::from_secs(120);

#[derive(Default, Clone, serde::Serialize)]
struct Review {
    item: Option<Value>,
    #[serde(skip)]
    answer: Option<bool>,
}

// A cancelled IPC call drops the review as well as the proposed edit.
pub(super) struct Pending<'a>(&'a watch::Sender<Review>);

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        self.0.send_replace(Review::default());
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

// Build the preview and the single-field Settings patch together. Neither
// caller gets to supply a second patch or a description of what it does.
impl Change {
    fn prepare(self) -> (Value, Value) {
        let text = |kind: &str, value: &Option<String>| {
            let value = value.as_deref().filter(|v| !v.trim().is_empty()).map(visible);
            json!({"kind": kind, "value": value})
        };
        match self {
            Self::Binary(path) => (text("binary", &path), json!({"binary": path})),
            Self::Args(args) => (text("args", &args), json!({"args": args})),
            Self::ConfigDir(path) => (text("config_dir", &path), json!({"options": {"config_dir": path}})),
            Self::Set { name, value, secret } => (
                json!({"kind": "set", "name": visible(&name), "secret": secret, "value": (!secret).then(|| visible(&value))}),
                json!({"env": {"put": [{"name": name, "value": value, "secret": secret}]}}),
            ),
            Self::Unset(name) => (json!({"kind": "unset", "name": visible(&name)}), json!({"env": {"remove": [name]}})),
        }
    }
}

// Don't let control or direction characters disguise a change in the sheet.
fn visible(value: &str) -> String {
    let mut text = String::new();
    for c in value.chars() {
        if matches!(c, '\'' | '"' | '\\') {
            text.push(c);
        } else {
            text.extend(c.escape_debug());
        }
    }
    text
}

#[derive(Clone, Default)]
pub(super) struct Consent(watch::Sender<Review>);

impl Consent {
    pub(super) fn respond(&self, method: &str, params: Value) -> Result<RpcReply, RpcError> {
        if !zeron_rpc::caller().is_local() {
            return Err(crate::plugins::reviews::needed("Changing a provider"));
        }
        if method == methods::WATCH_PROVIDER_CHANGE {
            return Ok(RpcReply::Stream(watch_stream(self.0.subscribe())));
        }
        #[derive(Deserialize)]
        struct Decision {
            id: String,
            allow: bool,
        }
        let decision: Decision = parse_params(params)?;
        if !self.0.send_if_modified(|r| {
            if r.answer.is_some() || r.item.as_ref().is_none_or(|i| i["id"] != decision.id) {
                return false;
            }
            r.answer = Some(decision.allow);
            true
        }) {
            return Err(RpcError::Failed("That provider request is no longer waiting.".into()));
        }
        RpcReply::value(&json!({"ok": true}))
    }

    pub(super) async fn confirm(
        &self,
        workspace: &WorkspaceHost,
        params: Value,
    ) -> Result<(Value, Pending<'_>), RpcError> {
        let tx = &self.0;
        let Request { provider, target_device_id: target, change } = serde_json::from_value(params)
            .map_err(|_| RpcError::BadParams("Unknown provider or malformed provider change.".into()))?;
        let (mut item, patch) = change.prepare();
        match zeron_rpc::caller() {
            zeron_rpc::Caller::Local => {}
            zeron_rpc::Caller::Peer { .. } => {
                return Err(RpcError::Failed("Request provider changes on this device.".into()));
            }
            zeron_rpc::Caller::Agent { chat } => {
                let title = chat
                    .as_deref()
                    .and_then(|id| workspace.chat(id).ok().flatten()?.title)
                    .filter(|title| !title.trim().is_empty());
                item["requester"] = json!({
                    "chatId": chat,
                    "title": title.as_deref().or(chat.as_deref()).map(visible),
                });
            }
        }
        item["id"] = json!(zeron_rpc::ipc_auth::generate_token().map_err(|e| RpcError::Failed(e.to_string()))?);
        item["provider"] = json!(if provider.registry().is_some() || provider == HarnessId::Omp {
            provider.as_str()
        } else {
            zeron_proto::providers::provider_name(provider)
        });
        item["device"] = json!(target.as_deref().filter(|d| !d.is_empty()).map(visible));
        if tx.receiver_count() == 0 {
            return Err(RpcError::Failed("Open the Zeron app to confirm provider changes.".into()));
        }
        if !tx.send_if_modified(|r| {
            if r.item.is_some() {
                return false;
            }
            r.item = Some(item);
            true
        }) {
            return Err(RpcError::Failed("Another provider change is waiting in Zeron.".into()));
        }
        let pending = Pending(tx);
        let mut rx = tx.subscribe();
        let deadline = Instant::now() + WAIT;
        let approved = timeout_at(deadline, rx.wait_for(|r| r.answer.is_some()))
            .await
            .ok()
            .and_then(|r| r.ok()?.answer)
            .filter(|_| Instant::now() < deadline)
            .ok_or_else(|| {
                RpcError::Failed("Timed out waiting for provider approval in Zeron. Nothing changed.".into())
            })?;
        if !approved {
            return Err(RpcError::Failed("Provider change cancelled.".into()));
        }
        Ok((json!({"harness": provider, "targetDeviceId": target, "patch": patch}), pending))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use methods::{DECIDE_PROVIDER_CHANGE as DECIDE, REQUEST_PROVIDER_CHANGE as ASK, WATCH_PROVIDER_CHANGE as WATCH};

    #[tokio::test]
    async fn only_a_local_decision_can_apply_the_reviewed_agent_change() {
        assert!(!zeron_rpc::local_only(ASK) && zeron_rpc::agent_allowed(ASK));
        assert!(zeron_rpc::peer_refused(ASK, &Value::Null));
        for method in [WATCH, DECIDE] {
            assert!(zeron_rpc::local_only(method) && !zeron_rpc::agent_allowed(method));
        }
        let _table = crate::agent_launch::test_table();
        let dir = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble(dir.path(), Default::default(), HarnessId::Codex, None).unwrap();
        core.workspace.create_chat("chat", None, Some(&core.device_id), None, None).unwrap();
        core.workspace.rename_chat("chat", "Build tools").unwrap();
        let rpc = core.rpc_service();
        let agent = zeron_rpc::agent_service(rpc.clone(), "chat".into());
        let path = dir.path().join("missing");
        let change = json!({"provider": "codex", "change": {"configDir": path}});
        assert!(matches!(agent.handle(ASK, change.clone()).await, Err(RpcError::Failed(s)) if s.contains("Open")));
        let RpcReply::Stream(mut stream) = rpc.handle(WATCH, json!({})).await.unwrap() else { panic!() };
        assert!(stream.next().await.unwrap()["item"].is_null());
        assert!(agent.handle(WATCH, json!({})).await.is_err());
        let peer = zeron_rpc::Caller::Peer { device: Some("other".into()) };
        assert!(zeron_rpc::with_caller(peer, rpc.handle(ASK, change.clone())).await.is_err());
        let mut cloud = change.clone();
        cloud["targetDeviceId"] = json!("cloud");
        assert!(matches!(agent.handle(ASK, cloud).await, Err(RpcError::Failed(s)) if s.contains("Cloud")));
        let set = json!({"harness": "codex", "patch": {"args": "--smuggled"}});
        assert!(agent.handle(methods::SET_AGENT_LAUNCH, set.clone()).await.is_err());
        let caller = zeron_rpc::Caller::Agent { chat: Some("chat".into()) };
        assert!(zeron_rpc::with_caller(caller, rpc.handle(methods::SET_AGENT_LAUNCH, set.clone())).await.is_err());
        let mut forged = change.clone();
        forged["patch"] = set["patch"].clone();
        forged["allow"] = json!(true);
        assert!(matches!(agent.handle(ASK, forged).await, Err(RpcError::BadParams(_))));

        tokio::time::pause();
        for allow in [None, Some(false), Some(true)] {
            let mut waiting = agent.handle(ASK, change.clone());
            assert!(futures::poll!(&mut waiting).is_pending());
            let item = stream.next().await.unwrap()["item"].clone();
            assert_eq!(item["requester"], json!({"chatId": "chat", "title": "Build tools"}));
            assert_eq!(item["value"], json!(path));
            assert!(!path.exists());
            assert!(rpc.handle(ASK, change.clone()).await.is_err());
            let answer = json!({"id": item["id"], "allow": true});
            assert!(agent.handle(DECIDE, answer.clone()).await.is_err());
            assert!(rpc.handle(DECIDE, json!({"id":"wrong","allow":true})).await.is_err());
            if let Some(allow) = allow {
                rpc.handle(DECIDE, json!({"id": item["id"], "allow": allow})).await.unwrap();
            } else {
                tokio::time::advance(WAIT).await;
            }
            match allow {
                None => assert!(matches!(waiting.await, Err(RpcError::Failed(s)) if s.contains("Timed out"))),
                Some(false) => assert!(matches!(waiting.await, Err(RpcError::Failed(s)) if s.contains("cancelled"))),
                Some(true) => assert!(matches!(waiting.await, Ok(RpcReply::Value(v)) if v["ok"] == true)),
            }
            assert!(rpc.handle(DECIDE, answer).await.is_err());
            assert!(stream.next().await.unwrap()["item"].is_null());
            assert_eq!(path.is_dir(), allow == Some(true));
            let saved = core.agent_launches.stored(HarnessId::Codex);
            assert!(saved.args.is_none());
            assert_eq!(saved.options.is_empty(), allow != Some(true));
        }
        tokio::time::resume();
        core.sessions.shutdown().await;
    }
}
