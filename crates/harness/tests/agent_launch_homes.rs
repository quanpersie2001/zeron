#![cfg(unix)]

use std::{os::unix::fs::PermissionsExt, path::Path, time::Duration};
use zeron_harness::{
    AcpHarness, Harness, MuseHarness, OpencodeHarness, PiHarness,
    agent_launch::{self, AgentLaunch},
};
use zeron_proto::HarnessId;

/// The home variable each agent reads, and how to make it start a process.
fn cases() -> Vec<(HarnessId, &'static str, Box<dyn Harness>)> {
    vec![
        (
            HarnessId::Muse,
            "XDG_CONFIG_HOME",
            Box::new(MuseHarness::new()),
        ),
        (
            HarnessId::Opencode,
            "XDG_DATA_HOME",
            Box::new(OpencodeHarness::new()),
        ),
        (
            HarnessId::Pi,
            "PI_CODING_AGENT_DIR",
            Box::new(PiHarness::new()),
        ),
        (HarnessId::Grok, "GROK_HOME", Box::new(AcpHarness::grok())),
        (
            HarnessId::Hermes,
            "HERMES_HOME",
            Box::new(AcpHarness::hermes()),
        ),
    ]
}

/// An agent program that records its home variable and gives up.
fn recorder(dir: &Path, variable: &str, record: &Path) -> std::path::PathBuf {
    let script = dir.join("agent");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo 1.0.0; exit 0; }}\n\
             printf '%s\\n' \"${{{variable}-unset}}\" >> '{}'\nexit 1\n",
            record.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[tokio::test]
async fn each_agent_starts_with_its_configured_home_and_keeps_the_machines_otherwise() {
    for (id, variable, harness) in cases() {
        let temp = tempfile::tempdir().unwrap();
        let machine = temp.path().join("machine-home");
        let configured = temp.path().join("configured-home");
        std::fs::create_dir_all(&machine).unwrap();
        std::fs::create_dir_all(&configured).unwrap();
        // This test is alone in its binary, so nothing else reads the environment.
        unsafe { std::env::set_var(variable, &machine) };
        assert_eq!(agent_launch::config_dir_variable(id), Some(variable));
        assert_eq!(
            agent_launch::check_env_name(id, variable).map_err(|error| error.code),
            Err("use_config_dir")
        );
        for (setting, expected) in [(None, &machine), (Some(&configured), &configured)] {
            let record = temp.path().join(format!("record-{}", setting.is_some()));
            let mut launch = AgentLaunch {
                binary: Some(recorder(temp.path(), variable, &record)),
                ..Default::default()
            };
            if let Some(dir) = setting {
                launch.options.insert(
                    agent_launch::CONFIG_DIR.key,
                    dir.to_string_lossy().into_owned().into(),
                );
            }
            agent_launch::set(id, launch);
            assert_eq!(agent_launch::config_dir(id).as_ref(), Some(expected));
            let _ = tokio::time::timeout(Duration::from_secs(20), harness.models()).await;
            let recorded =
                std::fs::read_to_string(&record).unwrap_or_else(|_| panic!("{id:?} never started"));
            let expected = expected.to_string_lossy();
            assert!(
                recorded.lines().all(|line| line == expected),
                "{id:?} {recorded}"
            );
        }
        agent_launch::set(id, AgentLaunch::default());
    }
}
