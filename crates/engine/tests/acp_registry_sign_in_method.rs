use std::sync::OnceLock;

use serde_json::json;
use zeron_engine::{AgentLaunches, LaunchPatch, acp_registry};
use zeron_harness::acp_registry as reg;
use zeron_harness::agent_launch;
use zeron_proto::{HarnessId, RegistryAgent};

fn added(name: &str) -> RegistryAgent {
    static AGENTS: OnceLock<tempfile::TempDir> = OnceLock::new();
    AGENTS.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var("ZERON_AGENTS_DIR", dir.path()) };
        dir
    });
    let command = format!("\"{}\"", std::env::current_exe().unwrap().display());
    let record = reg::add_own(name, &command).unwrap();
    RegistryAgent::new(&record.id).unwrap()
}

fn patch(value: serde_json::Value) -> LaunchPatch {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_sign_in_method_lists_the_methods_offered_when_viewed() {
    let tmp = tempfile::tempdir().unwrap();
    let service = AgentLaunches::open(tmp.path());
    let id = HarnessId::Registry(added("Offered methods"));
    let offered = [
        ("browser".to_string(), "Log in with browser".to_string()),
        ("cli".to_string(), "Terminal".to_string()),
    ];
    let mut view = service.view(id, None);
    let unknown = serde_json::to_value(&view).unwrap();
    assert_eq!(
        unknown["options"],
        json!([{"key": "sign_in_method", "kind": "select", "choices": [], "value": null}])
    );
    view.offer("sign_in_method", &offered);
    assert_eq!(
        serde_json::to_value(&view).unwrap()["options"][0]["choices"],
        json!([
            {"value": "browser", "label": "Log in with browser"},
            {"value": "cli", "label": "Terminal"}
        ])
    );

    service
        .set(id, &patch(json!({"options": {"sign_in_method": "cli"}})))
        .unwrap();
    let mut view = service.view(id, None);
    assert_eq!(
        serde_json::to_value(&view).unwrap()["options"][0]["choices"],
        json!([{"value": "cli", "label": "cli"}])
    );
    view.offer("sign_in_method", &offered);
    let view = serde_json::to_value(&view).unwrap();
    assert_eq!(view["options"][0]["value"], json!("cli"));
    assert!(view["options"][0].get("problem").is_none());

    service
        .set(id, &patch(json!({"options": {"sign_in_method": "gone"}})))
        .unwrap();
    let mut view = service.view(id, None);
    view.offer("sign_in_method", &offered);
    let view = serde_json::to_value(&view).unwrap();
    assert_eq!(view["options"][0]["choices"][2], json!({"value": "gone", "label": "gone"}));
    assert_eq!(view["options"][0]["problem"], json!("not_offered"));
    service.forget(id).unwrap();
}

#[test]
fn a_sign_in_that_worked_is_remembered() {
    let agent = added("Remembered method");
    let tmp = tempfile::tempdir().unwrap();
    let launches = AgentLaunches::open(tmp.path());
    let started = reg::generation(agent);
    acp_registry::remember_sign_in_method(&launches, agent, started, "cli");
    let id = HarnessId::Registry(agent);
    assert_eq!(
        launches.stored(id).options,
        [("sign_in_method".to_string(), json!("cli"))].into()
    );
    assert_eq!(
        agent_launch::get(id).option(&agent_launch::SIGN_IN_METHOD),
        Some(&json!("cli"))
    );

    reg::remove_with(agent, || launches.forget(id)).unwrap();
    assert_eq!(added("Remembered method"), agent);
    acp_registry::remember_sign_in_method(&launches, agent, started, "cli");
    assert!(launches.stored(id).options.is_empty());
    assert!(agent_launch::get(id).is_empty());
    launches.forget(id).unwrap();
}

#[test]
fn a_save_that_arrived_before_the_agent_was_replaced_is_refused() {
    let agent = added("Replaced while saving");
    let tmp = tempfile::tempdir().unwrap();
    let launches = AgentLaunches::open(tmp.path());
    let id = HarnessId::Registry(agent);
    let arrived = Some(reg::generation(agent));
    let save = patch(json!({"env": {"put": [{"name": "TOKEN", "value": "old-agent-secret", "secret": true}]}}));
    reg::remove_with(agent, || launches.forget(id)).unwrap();
    assert_eq!(added("Replaced while saving"), agent);
    let errors = acp_registry::save_launch(&launches, id, &save, arrived).unwrap_err();
    assert_eq!(serde_json::to_value(&errors).unwrap(), json!([{"field": "agent", "code": "changed"}]));
    assert!(launches.stored(id).env.is_empty());
    acp_registry::save_launch(&launches, id, &save, Some(reg::generation(agent))).unwrap();
    assert_eq!(launches.stored(id).env.len(), 1);
    launches.forget(id).unwrap();

    let created = reg::generation(agent);
    reg::remove_with(agent, || launches.forget(id)).unwrap();
    assert_eq!(added("Replaced while saving"), agent);
    acp_registry::undo_own_add(&launches, agent, created);
    assert!(reg::record(agent).is_some(), "the agent added since stays");
    acp_registry::undo_own_add(&launches, agent, reg::generation(agent));
    assert!(reg::record(agent).is_none());
}
