use super::*;
use serde_json::{Value, json};
use tokio::time::{Instant, timeout_at};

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
#[serde(rename_all = "camelCase")]
struct Request {
    provider: HarnessId,
    target_device_id: Option<String>,
    change: Change,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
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

    pub(super) async fn confirm(&self, params: Value) -> Result<(Value, Pending<'_>), RpcError> {
        let tx = &self.0;
        let Request { provider, target_device_id: target, change } = serde_json::from_value(params)
            .map_err(|_| RpcError::BadParams("Unknown provider or malformed provider change.".into()))?;
        let (mut item, patch) = change.prepare();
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

    #[tokio::test]
    async fn an_unconfirmed_request_cannot_create_a_folder_or_be_replayed() {
        use methods::{
            DECIDE_PROVIDER_CHANGE as DECIDE, REQUEST_PROVIDER_CHANGE as ASK, WATCH_PROVIDER_CHANGE as WATCH,
        };
        for method in [ASK, WATCH, DECIDE] {
            assert!(zeron_rpc::local_only(method) && !zeron_rpc::agent_allowed(method));
        }
        let _table = crate::agent_launch::test_table();
        let dir = tempfile::tempdir().unwrap();
        let core = crate::EngineCore::assemble(dir.path(), Default::default(), HarnessId::Codex, None).unwrap();
        let rpc = core.rpc_service();
        let path = dir.path().join("missing");
        let change = json!({"provider": "codex", "change": {"configDir": path}, "allow": true});
        assert!(rpc.handle(ASK, change.clone()).await.is_err());
        let RpcReply::Stream(mut stream) = rpc.handle(WATCH, json!({})).await.unwrap() else { panic!() };
        assert!(stream.next().await.unwrap()["item"].is_null());
        tokio::time::pause();
        let mut waiting = rpc.handle(ASK, change.clone());
        assert!(futures::poll!(&mut waiting).is_pending());
        let item = stream.next().await.unwrap()["item"].clone();
        assert_eq!(item["value"], json!(path));
        assert!(!path.exists());
        assert!(rpc.handle(ASK, change).await.is_err());
        let answer = json!({"id": item["id"], "allow": true});
        let agent = zeron_rpc::agent_service(rpc.clone(), "chat".into());
        assert!(agent.handle(DECIDE, answer.clone()).await.is_err());
        assert!(rpc.handle(DECIDE, json!({"id":"wrong","allow":true})).await.is_err());
        tokio::time::advance(WAIT).await;
        assert!(matches!(waiting.await, Err(RpcError::Failed(s)) if s.contains("Timed out")));
        assert!(rpc.handle(DECIDE, answer).await.is_err());
        assert!(!path.exists());
        tokio::time::resume();
        core.sessions.shutdown().await;
    }
}
