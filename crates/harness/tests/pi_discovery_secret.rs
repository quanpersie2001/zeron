#![cfg(feature = "native-fixture")]
use std::time::Duration;
use zeron_harness::{Harness, PiHarness};
use zeron_proto::HarnessId;

#[tokio::test]
async fn model_discovery_redacts_configured_secrets_refused_by_pi() {
    let secret = "pi-discovery-secret-6f30ac91";
    zeron_harness::agent_launch::set(
        HarnessId::Pi,
        zeron_harness::agent_launch::AgentLaunch {
            env: std::collections::BTreeMap::from([(
                "PI_FIXTURE_REFUSE_SECRET".into(),
                secret.into(),
            )]),
            secrets: std::collections::BTreeSet::from(["PI_FIXTURE_REFUSE_SECRET".into()]),
            ..Default::default()
        },
    );
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        PiHarness::new()
            .with_executable(env!("CARGO_BIN_EXE_harness-pi-fixture"))
            .with_agent_dir(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("pi-secret-agent"))
            .with_graces(Duration::from_millis(100), Duration::from_millis(100))
            .model_catalog(true),
    )
    .await
    .expect("Pi model discovery timed out");
    let error = result.expect_err("every listed model is refused");
    let text = error.to_string();
    assert!(text.contains("[redacted]"), "{text}");
    assert!(!text.contains(secret), "{text}");
}
