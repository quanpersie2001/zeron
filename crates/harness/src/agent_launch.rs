use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use sha2::{Digest, Sha256};
use zeron_proto::HarnessId;

mod args;
mod binary;
mod env;

pub use args::check_args;
pub use binary::{binary_path, check_binary, launchable_file};
pub use env::{check_env_name, check_env_value};

#[derive(Clone, Default, PartialEq, Eq)]
pub struct AgentLaunch {
    pub binary: Option<PathBuf>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

impl AgentLaunch {
    pub fn is_empty(&self) -> bool {
        self.binary.is_none() && self.args.is_empty() && self.env.is_empty()
    }
}

impl std::fmt::Debug for AgentLaunch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentLaunch")
            .field("binary", &self.binary)
            .field("args", &self.args.len())
            .field("env", &self.env.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchError {
    pub code: &'static str,
    pub detail: Option<String>,
}

impl LaunchError {
    pub fn new(code: &'static str) -> Self {
        Self { code, detail: None }
    }

    pub fn about(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
        }
    }
}

pub fn supports(id: HarnessId) -> bool {
    matches!(id, HarnessId::ClaudeCode | HarnessId::Codex | HarnessId::Pi)
}

pub fn validate_configured_binary(
    id: HarnessId,
    path: &Path,
) -> Result<PathBuf, crate::HarnessError> {
    if launchable_file(path) {
        return Ok(path.to_path_buf());
    }
    let agent = match id {
        HarnessId::ClaudeCode => "Claude Code",
        HarnessId::Codex => "Codex",
        HarnessId::Pi => "Pi",
        _ => id.as_str(),
    };
    Err(crate::HarnessError::NotInstalled(format!(
        "{} can't be run. Change it in Settings › Providers › {agent}.",
        path.display()
    )))
}

fn table() -> &'static RwLock<HashMap<HarnessId, Arc<AgentLaunch>>> {
    static TABLE: OnceLock<RwLock<HashMap<HarnessId, Arc<AgentLaunch>>>> = OnceLock::new();
    TABLE.get_or_init(Default::default)
}

pub fn set(id: HarnessId, launch: AgentLaunch) {
    let mut table = table().write().unwrap_or_else(PoisonError::into_inner);
    if launch.is_empty() {
        table.remove(&id);
    } else {
        table.insert(id, Arc::new(launch));
    }
}

pub fn get(id: HarnessId) -> Arc<AgentLaunch> {
    table()
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&id)
        .cloned()
        .unwrap_or_default()
}

pub fn fingerprint(id: HarnessId) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash_into(&mut hash, id);
    hash.finalize().into()
}

pub fn apply_env(cmd: &mut crate::process::Command, id: HarnessId) {
    for (key, value) in &get(id).env {
        cmd.env(key, value);
    }
}

pub(crate) fn hash_into(hash: &mut Sha256, id: HarnessId) {
    let launch = get(id);
    if launch.is_empty() {
        return;
    }
    let mut field = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    match &launch.binary {
        Some(binary) => {
            field(b"binary");
            field(binary.as_os_str().as_encoded_bytes());
        }
        None => field(b"found"),
    }
    field(&(launch.args.len() as u64).to_le_bytes());
    for arg in &launch.args {
        field(arg.as_bytes());
    }
    for (key, value) in &launch.env {
        field(key.as_bytes());
        field(value.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> AgentLaunch {
        AgentLaunch {
            args: list.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn every_part_changes_the_fingerprint_and_empty_clears() {
        let id = HarnessId::Mock;
        let none = fingerprint(id);
        set(id, args(&["a", "b"]));
        let two = fingerprint(id);
        assert_ne!(two, none);
        set(id, args(&["ab"]));
        assert_ne!(fingerprint(id), two, "words keep their edges");
        set(
            id,
            AgentLaunch {
                binary: Some("/bin/a".into()),
                ..Default::default()
            },
        );
        let binary = fingerprint(id);
        assert!(binary != none && binary != two);
        set(
            id,
            AgentLaunch {
                env: BTreeMap::from([("A".into(), "1".into())]),
                ..Default::default()
            },
        );
        assert!(![none, two, binary].contains(&fingerprint(id)));
        set(id, AgentLaunch::default());
        assert_eq!(fingerprint(id), none);
        assert!(get(id).is_empty());
    }

    #[test]
    fn debug_names_variables_without_their_values() {
        let launch = AgentLaunch {
            args: vec!["--key=sk-hidden".into()],
            env: BTreeMap::from([("TOKEN".into(), "sk-hidden".into())]),
            ..Default::default()
        };
        let text = format!("{launch:?}");
        assert!(text.contains("TOKEN") && !text.contains("sk-hidden"), "{text}");
    }
}
