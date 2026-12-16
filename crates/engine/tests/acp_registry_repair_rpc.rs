#![cfg(unix)]

use std::io::Write;
use std::path::PathBuf;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zeron_engine::EngineCore;
use zeron_proto::{HarnessId, RegistryAgent};
use zeron_rpc::methods;

fn fake_agent() -> Vec<u8> {
    let script = std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../harness/tests/fixtures/fake-acp.sh")).unwrap();
    let mut tar = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(script.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    tar.append_data(&mut header, "agent", &script[..]).unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&tar.into_inner().unwrap()).unwrap();
    gz.finish().unwrap()
}

async fn serve(files: Vec<(String, Vec<u8>)>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let files: Vec<(String, Vec<u8>)> = files
        .into_iter()
        .map(|(path, body)| {
            (path, String::from_utf8(body.clone()).map(|text| text.replace("PORT", &port.to_string()).into_bytes()).unwrap_or(body))
        })
        .collect();
    unsafe {
        std::env::set_var("ZERON_ACP_REGISTRY_URL", format!("http://127.0.0.1:{port}/registry.json"));
    }
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let files = files.clone();
            tokio::spawn(async move {
                let mut buf = vec![0; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let reply = match files.iter().find(|(p, _)| *p == path) {
                    Some((_, body)) => {
                        let mut reply = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len()).into_bytes();
                        reply.extend_from_slice(body);
                        reply
                    }
                    None => b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_vec(),
                };
                let _ = socket.write_all(&reply).await;
            });
        }
    });
}

fn find<'a>(list: &'a Value, key: &str, id: &str) -> Option<&'a Value> {
    list.as_array()?.iter().find(|entry| entry[key] == id)
}

#[tokio::test]
async fn reinstalling_a_missing_registry_agent_preserves_its_settings_and_identity() {
    let dir = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("ZERON_ACP_REGISTRY_LOOPBACK", "1");
        std::env::set_var("ZERON_AGENTS_DIR", dir.path().join("agents"));
    }
    let build = fake_agent();
    let sha = format!("{:x}", Sha256::digest(&build));
    let platform = zeron_harness::acp_registry::platform().unwrap();
    let index = json!({
        "version": "1.0.0",
        "agents": [
            { "id": "repair-agent", "name": "Repair Agent", "version": "1.2.0", "description": "Can be repaired.",
              "authors": ["Zeron tests <tests@zeron.sh>"], "license": "MIT",
              "distribution": { "binary": { platform: { "archive": "http://127.0.0.1:PORT/fake.tar.gz", "cmd": "./agent", "sha256": sha } } } }
        ]
    });
    serve(vec![
        ("/registry.json".into(), index.to_string().into_bytes()),
        ("/fake.tar.gz".into(), build),
    ])
    .await;

    let core = EngineCore::assemble(dir.path(), zeron_engine::registry::default_registry().into(), HarnessId::Mock, None)
        .expect("an isolated engine");
    zeron_engine::acp_registry::start(dir.path(), &core.registry);
    let client = zeron_rpc::memory_client(core.rpc_service());
    client.call(methods::LIST_ACP_REGISTRY, json!({ "refresh": true })).await.unwrap();
    client.call(methods::ADD_ACP_AGENT, json!({ "id": "repair-agent" })).await.unwrap();
    client
        .call(
            methods::SET_ACP_AGENT_ENV,
            json!({ "id": "repair-agent", "env": "MODE=kept\nsecret TOKEN=reinstall-secret-value" }),
        )
        .await
        .unwrap();
    client
        .call(
            methods::SET_AGENT_LAUNCH,
            json!({ "harness": "acp.repair-agent", "patch": {"options": {"sign_in_method": "oauth"}} }),
        )
        .await
        .unwrap();

    let agent = RegistryAgent::new("repair-agent").unwrap();
    let harness = HarnessId::Registry(agent);
    let before = zeron_harness::agent_launch::get(harness);
    assert_eq!(before.env.get("MODE").map(String::as_str), Some("kept"));
    assert_eq!(before.env.get("TOKEN").map(String::as_str), Some("reinstall-secret-value"));
    assert!(before.secrets.contains("TOKEN"));
    let record = zeron_harness::acp_registry::record(agent).unwrap();
    std::fs::remove_file(&record.program).unwrap();

    let harnesses = client.call(methods::LIST_HARNESSES, json!({ "includeRegistry": true })).await.unwrap();
    let broken = find(&harnesses, "id", "acp.repair-agent").expect("the broken install stays listed");
    assert_eq!(broken["problem"], "registry_missing", "{broken}");
    assert_eq!(broken["installed"], false, "{broken}");
    assert_eq!(broken["enabled"], false, "{broken}");

    let repaired = client.call(methods::ADD_ACP_AGENT, json!({ "id": "repair-agent" })).await.unwrap();
    assert_eq!(repaired["agent"]["id"], "repair-agent", "{repaired}");
    assert_eq!(repaired["agent"]["added"], "1.2.0", "{repaired}");
    let card = find(&repaired["harnesses"], "id", "acp.repair-agent").expect("the same harness id");
    assert_eq!(card["installed"], true, "{card}");
    assert!(card.get("problem").is_none(), "{card}");

    let after = zeron_harness::agent_launch::get(harness);
    assert_eq!(after.env.get("MODE").map(String::as_str), Some("kept"));
    assert_eq!(after.env.get("TOKEN").map(String::as_str), Some("reinstall-secret-value"));
    assert!(after.secrets.contains("TOKEN"));
    assert_eq!(
        after.option(&zeron_harness::agent_launch::SIGN_IN_METHOD).and_then(Value::as_str),
        Some("oauth")
    );
    let saved: Value = serde_json::from_slice(&std::fs::read(dir.path().join("agent-launch.json")).unwrap()).unwrap();
    assert_eq!(
        saved["agents"]["acp.repair-agent"]["env"],
        json!([
            {"name": "MODE", "value": "kept", "secret": false},
            {"name": "TOKEN", "secret": true}
        ]),
        "{saved}"
    );
    let secrets: Value = serde_json::from_slice(&std::fs::read(dir.path().join("agent-secrets.json")).unwrap()).unwrap();
    assert_eq!(secrets["agents"]["acp.repair-agent"]["TOKEN"], "reinstall-secret-value");
}
