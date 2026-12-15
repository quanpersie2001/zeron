use std::path::Path;
use std::sync::Arc;

use futures::StreamExt;
use futures::stream::BoxStream;
use serde_json::{Value, json};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode};
use zeron_rpc::{RpcError, RpcService, methods};

struct ListHarness {
    id: HarnessId,
}

#[async_trait::async_trait]
impl Harness for ListHarness {
    fn id(&self) -> HarnessId {
        self.id
    }

    fn display_name(&self) -> &str {
        "List"
    }

    fn supports_steering(&self) -> bool {
        false
    }

    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::TurnBoundary
    }

    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }

    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(["listed-a", "listed-b"]
            .into_iter()
            .map(|id| Model {
                id: id.into(),
                label: id.into(),
                description: None,
                provider: None,
                reasoning_levels: vec![],
                options: vec![],
                default: id == "listed-a",
            })
            .collect())
    }

    async fn run(
        &self,
        _request: RunRequest,
        _controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        Ok(futures::stream::empty().boxed())
    }
}

fn assemble(dir: &Path) -> EngineCore {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("device-id"), "device-a").unwrap();
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(ListHarness { id: HarnessId::Codex }));
    registry.register(Arc::new(ListHarness { id: HarnessId::Pi }));
    EngineCore::assemble(dir, Arc::new(registry), HarnessId::Mock, None).unwrap()
}

async fn shutdown(core: EngineCore) {
    core.shutdown().await;
    drop(core);
}

fn ids(models: &Value) -> Vec<&str> {
    models
        .as_array()
        .unwrap()
        .iter()
        .map(|model| model["id"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn set_then_get_and_errors_are_values_that_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    let empty = client
        .call(methods::GET_AGENT_MODELS, json!({"harness": "codex"}))
        .await
        .unwrap();
    assert_eq!(
        empty,
        json!({
            "customSupported": true,
            "default": null,
            "custom": [],
            "order": [],
            "hidden": [],
            "favorites": [],
            "customEfforts": [
                {"id": "low", "label": "Low"},
                {"id": "medium", "label": "Medium"},
                {"id": "high", "label": "High"},
                {"id": "xhigh", "label": "Extra high"},
                {"id": "max", "label": "Max"}
            ],
            "customOptions": [
                {"id": "serviceTier", "label": "Service Tier", "optionId": "serviceTier"}
            ]
        })
    );

    let set = client
        .call(
            methods::SET_AGENT_MODELS,
            json!({"harness": "codex", "patch": {
                "default": "listed-b",
                "custom": {"put": [{
                    "id": "gateway/next",
                    "label": "Next",
                    "efforts": ["high", "low"],
                    "options": ["serviceTier"]
                }]},
                "order": ["gateway/next", "listed-b"],
                "hidden": {"add": ["listed-a"]},
                "favorite": [{"id": "gateway/next", "favorite": true}, {"id": "gone", "favorite": true}]
            }}),
        )
        .await
        .unwrap();
    assert_eq!(set["ok"], json!(true), "{set}");
    assert_eq!(
        set["view"]["custom"],
        json!([{
            "id": "gateway/next",
            "label": "Next",
            "efforts": ["low", "high"],
            "options": ["serviceTier"]
        }])
    );
    assert_eq!(set["view"]["favorites"], json!(["gateway/next", "gone"]));
    let saved: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("agent-models.json")).unwrap()).unwrap();
    assert_eq!(saved["version"], json!(1));
    assert_eq!(saved["agents"]["codex"]["default"], json!("listed-b"));
    let before = std::fs::read(dir.path().join("agent-models.json")).unwrap();

    let refused = client
        .call(
            methods::SET_AGENT_MODELS,
            json!({"harness": "pi", "patch": {"custom": {"put": [{"id": "x"}]}}}),
        )
        .await
        .unwrap();
    assert_eq!(
        refused,
        json!({"ok": false, "errors": [{"field": "custom", "code": "unsupported"}]})
    );
    let refused = client
        .call(
            methods::SET_AGENT_MODELS,
            json!({"harness": "codex", "patch": {"custom": {"put": [{"id": "-x"}]}}}),
        )
        .await
        .unwrap();
    assert_eq!(
        refused,
        json!({"ok": false, "errors": [{"field": "custom", "id": "-x", "code": "dash"}]})
    );
    assert_eq!(std::fs::read(dir.path().join("agent-models.json")).unwrap(), before);

    let error = core
        .rpc_service()
        .handle(methods::SET_AGENT_MODELS, json!({"harness": "codex", "patch": {"order": "x"}}))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(&error, RpcError::BadParams(message) if message == "expected {harness, patch}"),
        "{error}"
    );

    let listed = client
        .call(methods::LIST_MODELS, json!({"harness": "codex"}))
        .await
        .unwrap();
    assert_eq!(ids(&listed), ["gateway/next", "listed-b", "listed-a"]);
    assert_eq!(listed[0]["reasoningLevels"], json!(["low", "high"]));
    assert_eq!(listed[0]["options"][0]["id"], json!("serviceTier"));
    let with_prefs = client
        .call(methods::LIST_MODELS, json!({"harness": "codex", "withPrefs": true}))
        .await
        .unwrap();
    assert_eq!(ids(&with_prefs["models"]), ["gateway/next", "listed-b", "listed-a"]);
    assert_eq!(with_prefs["default"], json!("listed-b"));
    assert_eq!(with_prefs["custom"], json!(["gateway/next"]));
    assert_eq!(with_prefs["hidden"], json!(["listed-a"]));
    assert_eq!(with_prefs["favorites"], json!(["gateway/next"]));
    let pi = client
        .call(methods::LIST_MODELS, json!({"harness": "pi", "withPrefs": true}))
        .await
        .unwrap();
    assert_eq!(pi["default"], Value::Null);
    assert_eq!(pi["custom"], json!([]));
    assert_eq!(pi["favorites"], json!([]));
    shutdown(core).await;
}

#[tokio::test]
async fn usage_fallback_round_trips_through_rpc_and_model_preferences() {
    let dir = tempfile::tempdir().unwrap();
    let core = assemble(dir.path());
    let client = zeron_rpc::memory_client(core.rpc_service());
    let empty = client.call(methods::GET_USAGE_FALLBACK, json!({})).await.unwrap();
    assert_eq!(empty, json!({"usageFallback": null}));
    let error = core.rpc_service().handle(methods::SET_USAGE_FALLBACK, json!({})).await.err().unwrap();
    assert!(
        matches!(error, RpcError::BadParams(ref message) if message == "expected {fallback}"),
        "{error}"
    );

    let set = client
        .call(
            methods::SET_USAGE_FALLBACK,
            json!({"fallback": {"harness": "pi", "model": "openai/gpt"}}),
        )
        .await
        .unwrap();
    assert_eq!(set["ok"], json!(true), "{set}");
    assert_eq!(set["view"]["usageFallback"], json!({"harness": "pi", "model": "openai/gpt"}));
    let got = client.call(methods::GET_USAGE_FALLBACK, json!({})).await.unwrap();
    assert_eq!(got["usageFallback"], json!({"harness": "pi", "model": "openai/gpt"}));
    let models = client
        .call(methods::LIST_MODELS, json!({"harness": "codex", "withPrefs": true}))
        .await
        .unwrap();
    assert_eq!(models["usageFallback"], json!({"harness": "pi", "model": "openai/gpt"}));

    let refused = client
        .call(
            methods::SET_USAGE_FALLBACK,
            json!({"fallback": {"harness": "bad/agent", "model": "x"}}),
        )
        .await
        .unwrap();
    assert_eq!(
        refused,
        json!({"ok": false, "errors": [{"field": "fallback", "id": "bad/agent", "code": "slash"}]})
    );
    let got = client.call(methods::GET_USAGE_FALLBACK, json!({})).await.unwrap();
    assert_eq!(got["usageFallback"], json!({"harness": "pi", "model": "openai/gpt"}));

    let cleared = client
        .call(methods::SET_USAGE_FALLBACK, json!({"fallback": null}))
        .await
        .unwrap();
    assert_eq!(cleared["ok"], json!(true));
    assert_eq!(cleared["view"]["usageFallback"], Value::Null);
    let models = client
        .call(methods::LIST_MODELS, json!({"harness": "codex", "withPrefs": true}))
        .await
        .unwrap();
    assert!(models.get("usageFallback").is_none());
    shutdown(core).await;
}

#[tokio::test]
async fn agents_cloud_and_forwarding_peers_may_not_use_model_settings() {
    let dir = tempfile::tempdir().unwrap();
    let core = assemble(dir.path());
    let patch = json!({"harness": "codex", "patch": {"default": "listed-a"}});
    let agent = zeron_rpc::memory_client(zeron_rpc::agent_service(core.rpc_service(), "chat-1".into()));
    for (method, params) in [
        (methods::GET_AGENT_MODELS, json!({"harness": "codex"})),
        (methods::SET_AGENT_MODELS, patch.clone()),
        (methods::GET_USAGE_FALLBACK, json!({})),
        (methods::SET_USAGE_FALLBACK, json!({"fallback": null})),
    ] {
        let error = agent.call(method, params).await.unwrap_err();
        assert!(error.to_string().contains("isn't open to agents"), "{method}: {error}");
    }

    let service = core.rpc_service();
    for (method, params) in [
        (methods::GET_AGENT_MODELS, json!({"harness": "codex"})),
        (methods::SET_AGENT_MODELS, patch.clone()),
        (methods::GET_USAGE_FALLBACK, json!({})),
        (methods::SET_USAGE_FALLBACK, json!({"fallback": null})),
    ] {
        let error = zeron_rpc::with_caller(
            zeron_rpc::Caller::Peer { device: Some("cloud-runner-1".into()) },
            service.handle(method, params.clone()),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.to_string(), "Agents on Cloud have no model settings.", "{method}");

        let mut remote = params.clone();
        remote["targetDeviceId"] = json!("device-b");
        let error = zeron_rpc::with_caller(
            zeron_rpc::Caller::Peer { device: Some("device-b".into()) },
            service.handle(method, remote),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(
            error.to_string(),
            "An agent's model settings are read or changed on another device only from this computer's own Zeron.",
            "{method}"
        );

        for target in [json!("cloud"), json!("cloud-session-1")] {
            let mut cloud = params.clone();
            cloud["targetDeviceId"] = target;
            let error = service.handle(method, cloud).await.err().unwrap();
            assert_eq!(error.to_string(), "Agents on Cloud have no model settings.", "{method}");
        }
        let mut bad = params.clone();
        bad["targetDeviceId"] = json!(7);
        let error = service.handle(method, bad).await.err().unwrap();
        assert!(
            matches!(&error, RpcError::BadParams(message) if message == "targetDeviceId must be a device id"),
            "{method}: {error}"
        );
        let mut here = params.clone();
        here["targetDeviceId"] = json!("");
        service.handle(method, here).await.unwrap();

        let reply = zeron_rpc::with_caller(
            zeron_rpc::Caller::Peer { device: Some("device-b".into()) },
            service.handle(method, params.clone()),
        )
        .await;
        assert!(matches!(reply, Ok(zeron_rpc::RpcReply::Value(_))), "{method}");
    }
    assert!(!dir.path().join("agent-models.json.bad").exists());
    shutdown(core).await;
}
