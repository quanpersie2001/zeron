use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use zeron_proto::{HarnessId, RegistryAgent};

use crate::agent_launch::{self, AgentLaunch};

use crate::HarnessError;

pub const INDEX_URL: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
pub const ICON_ORIGIN: &str = "https://cdn.agentclientprotocol.com/";

const MAX_INDEX_BYTES: usize = 1024 * 1024;
const MAX_AGENTS: usize = 512;
const MAX_URL_BYTES: usize = 2048;
const MAX_COMMAND_BYTES: usize = 1024;
const MAX_PACKAGE_BYTES: usize = 256;
const MAX_NAME_BYTES: usize = 80;
const MAX_VERSION_BYTES: usize = 64;
const MAX_DESCRIPTION_BYTES: usize = 600;
const MAX_AUTHORS: usize = 16;
const MAX_AUTHOR_BYTES: usize = 120;
const MAX_LICENSE_BYTES: usize = 120;
const MAX_COMPAT_NAME_BYTES: usize = 160;
const MAX_COMPAT_DESCRIPTION_BYTES: usize = 1024;
const MAX_COMPAT_AUTHOR_BYTES: usize = 256;
const MAX_COMPAT_LICENSE_BYTES: usize = 128;
pub const MAX_ICON_BYTES: usize = 16 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 3 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 20_000;
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
const UV_TIMEOUT: Duration = Duration::from_secs(600);
const MARKER: &str = ".zeron-install-ok";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub distribution: Distribution,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Distribution {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub binary: BTreeMap<String, BinaryTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npx: Option<Package>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uvx: Option<Package>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BinaryTarget {
    pub archive: String,
    pub cmd: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub package: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Binary,
    Npx,
    Uvx,
    Own,
}

pub const BUILT_IN: &[(&str, &str)] = &[
    ("claude-acp", "claude-code"),
    ("codex-acp", "codex"),
    ("cursor", "cursor"),
    ("devin", "devin"),
    ("grok-build", "grok"),
    ("opencode", "opencode"),
    ("pi-acp", "pi"),
    ("antigravity-acp", "antigravity"),
    ("muse-code", "muse"),
    ("opencode-v2", "opencode"),
];

pub fn built_in(registry_id: &str) -> Option<&'static str> {
    BUILT_IN
        .iter()
        .find(|(id, _)| *id == registry_id)
        .map(|(_, harness)| *harness)
}

pub fn parse_index(bytes: &[u8]) -> Result<Vec<Entry>, String> {
    if bytes.len() > MAX_INDEX_BYTES {
        return Err(format!("the registry index is over {} KiB", MAX_INDEX_BYTES / 1024));
    }
    let index: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("the registry index isn't JSON: {e}"))?;
    let agents = index
        .get("agents")
        .and_then(serde_json::Value::as_array)
        .ok_or("the registry index has no agents")?;
    let mut out: Vec<Entry> = Vec::new();
    for raw in agents.iter().take(MAX_AGENTS) {
        let mut normalized = raw.clone();
        if let Some(binary) = normalized
            .pointer_mut("/distribution/binary")
            .and_then(serde_json::Value::as_object_mut)
        {
            binary.retain(|platform, _| PLATFORMS.contains(&platform.as_str()));
        }
        let Ok(mut entry) = serde_json::from_value::<Entry>(normalized) else {
            skipped_index_entry(raw, "shape");
            continue;
        };
        if !clamp_display_fields(&mut entry) {
            skipped_index_entry(raw, "display field");
            continue;
        }
        if let Some(reason) = invalid_reason(&entry) {
            skipped_index_entry(raw, reason);
            continue;
        }
        if out.iter().any(|e| e.id == entry.id) {
            skipped_index_entry(raw, "duplicate id");
            continue;
        }
        let d = &mut entry.distribution;
        for env in d
            .binary
            .values_mut()
            .map(|t| &mut t.env)
            .chain(d.npx.iter_mut().chain(d.uvx.iter_mut()).map(|p| &mut p.env))
        {
            leave_out_reserved(&entry.id, env);
        }
        out.push(entry);
    }
    Ok(out)
}

fn skipped_index_entry(raw: &serde_json::Value, reason: &'static str) {
    let id: String = raw
        .get("id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .chars()
        .take(128)
        .collect();
    tracing::debug!(agent = ?id, reason, "a registry agent entry was skipped");
}

fn truncate_to_bytes(text: &mut String, max: usize) {
    if text.len() <= max {
        return;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
}

fn clamp_display_fields(entry: &mut Entry) -> bool {
    if entry.name.len() > MAX_COMPAT_NAME_BYTES
        || entry.description.len() > MAX_COMPAT_DESCRIPTION_BYTES
        || entry.authors.iter().any(|a| a.len() > MAX_COMPAT_AUTHOR_BYTES)
        || entry.license.as_deref().is_some_and(|l| l.len() > MAX_COMPAT_LICENSE_BYTES)
    {
        return false;
    }
    truncate_to_bytes(&mut entry.name, MAX_NAME_BYTES);
    truncate_to_bytes(&mut entry.description, MAX_DESCRIPTION_BYTES);
    for author in &mut entry.authors {
        truncate_to_bytes(author, MAX_AUTHOR_BYTES);
    }
    if let Some(license) = &mut entry.license {
        truncate_to_bytes(license, MAX_LICENSE_BYTES);
    }
    true
}

fn short(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.len() <= max && !text.chars().any(char::is_control)
}

pub fn safe_url(url: &str) -> bool {
    url.len() <= MAX_URL_BYTES
        && reqwest::Url::parse(url).is_ok_and(|u| {
            let loopback = u.scheme() == "http"
                && matches!(u.host_str(), Some("127.0.0.1" | "localhost"))
                && std::env::var("ZERON_ACP_REGISTRY_LOOPBACK").is_ok_and(|v| v == "1");
            (u.scheme() == "https" || loopback)
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
}

pub fn index_url() -> String {
    std::env::var("ZERON_ACP_REGISTRY_URL")
        .ok()
        .filter(|u| safe_url(u))
        .unwrap_or_else(|| INDEX_URL.to_owned())
}

fn env_ok(env: &BTreeMap<String, String>) -> bool {
    env.len() <= 32
        && env.iter().all(|(k, v)| {
            !k.is_empty()
                && k.len() <= 128
                && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && v.len() <= 4096
                && !v.contains('\0')
        })
}

fn first_time(agent: &str, name: &str, what: &'static str) -> bool {
    static SEEN: std::sync::Mutex<std::collections::BTreeSet<(String, String, &str)>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    SEEN.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert((agent.to_owned(), name.to_owned(), what))
}

fn leave_out_reserved(agent: &str, env: &mut BTreeMap<String, String>) {
    env.retain(|name, _| match agent_launch::check_common_env_name(name) {
        Ok(()) => true,
        Err(error) => {
            if first_time(agent, name, "left out") {
                tracing::warn!(
                    agent,
                    name = error.detail.as_deref().unwrap_or_default(),
                    code = error.code,
                    "a registry agent variable was left out"
                );
            }
            false
        }
    });
}

fn args_ok(args: &[String]) -> bool {
    args.len() <= 32 && args.iter().all(|a| a.len() <= 512 && !a.contains('\0'))
}

pub fn npm_pin(spec: &str) -> Option<(&str, &str)> {
    if spec.len() > MAX_PACKAGE_BYTES {
        return None;
    }
    let at = spec.rfind('@').filter(|&at| at > 0)?;
    let (name, version) = (&spec[..at], &spec[at + 1..]);
    let exact = semver::Version::parse(version).is_ok();
    let name_ok = !name.is_empty()
        && name.len() <= 214
        && name
            .trim_start_matches('@')
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.' | b'/'))
        && name.matches('/').count() == usize::from(name.starts_with('@'));
    (exact && name_ok).then_some((name, version))
}

pub fn uv_pin(spec: &str) -> Option<(&str, &str)> {
    if spec.len() > MAX_PACKAGE_BYTES {
        return None;
    }
    let (name, version) = spec.split_once("==").or_else(|| spec.split_once('@'))?;
    let name_ok = !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
    let version_ok = !version.is_empty()
        && version.len() <= 64
        && version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'));
    (name_ok && version_ok).then_some((name, version))
}

fn relative_cmd(cmd: &str) -> Option<PathBuf> {
    let cmd = cmd.replace('\\', "/");
    let mut out = PathBuf::new();
    for part in cmd.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    (out.components().count() > 0 && !cmd.starts_with('/')).then_some(out)
}

const PLATFORMS: [&str; 8] = [
    "darwin-aarch64",
    "darwin-x86_64",
    "linux-aarch64",
    "linux-aarch64-musl",
    "linux-x86_64",
    "linux-x86_64-musl",
    "windows-aarch64",
    "windows-x86_64",
];

fn safe_version(text: &str) -> bool {
    let mut bytes = text.bytes();
    short(text, MAX_VERSION_BYTES)
        && bytes.next().is_some_and(|b| b.is_ascii_alphanumeric())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+' | b'-'))
}

fn invalid_reason(e: &Entry) -> Option<&'static str> {
    let d = &e.distribution;
    if RegistryAgent::new(&e.id).is_none() {
        return Some("id");
    }
    if e.id.starts_with(OWN_PREFIX) {
        return Some("own id prefix");
    }
    if !short(&e.name, MAX_NAME_BYTES) {
        return Some("name");
    }
    if !safe_version(&e.version) {
        return Some("version");
    }
    if e.description.len() > MAX_DESCRIPTION_BYTES {
        return Some("description");
    }
    if e.authors.len() > MAX_AUTHORS || e.authors.iter().any(|a| a.len() > MAX_AUTHOR_BYTES) {
        return Some("authors");
    }
    if e.license.as_deref().is_some_and(|l| l.len() > MAX_LICENSE_BYTES) {
        return Some("license");
    }
    if [&e.repository, &e.website, &e.icon]
        .iter()
        .any(|u| u.as_deref().is_some_and(|u| !safe_url(u)))
    {
        return Some("metadata url");
    }
    if d.binary.is_empty() && d.npx.is_none() && d.uvx.is_none() {
        return Some("distribution");
    }
    if d.binary.iter().any(|(platform, t)| {
        !PLATFORMS.contains(&platform.as_str())
            || !safe_url(&t.archive)
            || t.cmd.len() > MAX_COMMAND_BYTES
            || t.cmd.contains('\0')
            || relative_cmd(&t.cmd).is_none()
            || !args_ok(&t.args)
            || !env_ok(&t.env)
            || t.sha256.as_deref().is_some_and(|h| {
                h.len() != 64 || h.bytes().any(|b| !b.is_ascii_hexdigit())
            })
    }) {
        return Some("binary distribution");
    }
    if d.npx.as_ref().is_some_and(|p| {
        npm_pin(&p.package).is_none() || !args_ok(&p.args) || !env_ok(&p.env)
    }) {
        return Some("npx distribution");
    }
    if d.uvx.as_ref().is_some_and(|p| {
        uv_pin(&p.package).is_none() || !args_ok(&p.args) || !env_ok(&p.env)
    }) {
        return Some("uvx distribution");
    }
    None
}

fn valid(e: &Entry) -> bool {
    invalid_reason(e).is_none()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinuxLibc {
    Gnu,
    Musl,
}

fn build_linux_libc() -> LinuxLibc {
    if cfg!(all(target_os = "linux", target_env = "musl")) {
        LinuxLibc::Musl
    } else {
        LinuxLibc::Gnu
    }
}

#[cfg(any(target_os = "linux", test))]
fn linux_libc_from_ldd_output(stdout: &[u8], stderr: &[u8]) -> Option<LinuxLibc> {
    let output = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    )
    .to_ascii_lowercase();
    if output.contains("gnu libc") || output.contains("glibc") {
        Some(LinuxLibc::Gnu)
    } else if output.contains("musl libc") {
        Some(LinuxLibc::Musl)
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn runtime_linux_libc() -> Option<LinuxLibc> {
    ["/usr/bin/ldd", "/bin/ldd"].into_iter().find_map(|ldd| {
        let output = std::process::Command::new(ldd)
            .arg("--version")
            .env_clear()
            .env("LC_ALL", "C")
            .output()
            .ok()?;
        linux_libc_from_ldd_output(&output.stdout, &output.stderr)
    })
}

#[cfg(not(target_os = "linux"))]
fn runtime_linux_libc() -> Option<LinuxLibc> {
    None
}

fn host_linux_libc_from(runtime: Option<LinuxLibc>, built: LinuxLibc) -> LinuxLibc {
    runtime.unwrap_or(built)
}

fn host_linux_libc() -> LinuxLibc {
    static HOST: std::sync::OnceLock<LinuxLibc> = std::sync::OnceLock::new();
    *HOST.get_or_init(|| host_linux_libc_from(runtime_linux_libc(), build_linux_libc()))
}

fn platform_target(os: &str, arch: &str, linux_libc: LinuxLibc) -> Option<&'static str> {
    Some(match (os, arch) {
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", "x86_64") => "darwin-x86_64",
        ("linux", "aarch64") if linux_libc == LinuxLibc::Musl => "linux-aarch64-musl",
        ("linux", "aarch64") => "linux-aarch64",
        ("linux", "x86_64") if linux_libc == LinuxLibc::Musl => "linux-x86_64-musl",
        ("linux", "x86_64") => "linux-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        ("windows", "x86_64") => "windows-x86_64",
        _ => return None,
    })
}

pub fn platform() -> Option<&'static str> {
    platform_target(std::env::consts::OS, std::env::consts::ARCH, host_linux_libc())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Choice<'a> {
    Binary(&'a BinaryTarget),
    Npx(&'a Package),
    Uvx(&'a Package),
}

impl Choice<'_> {
    pub fn kind(&self) -> Kind {
        match self {
            Choice::Binary(_) => Kind::Binary,
            Choice::Npx(_) => Kind::Npx,
            Choice::Uvx(_) => Kind::Uvx,
        }
    }
}

fn target_candidates<'a>(
    platform: Option<&'a str>,
    explicit_executable_override: bool,
) -> impl Iterator<Item = &'a str> {
    let windows_fallback = (platform == Some("windows-aarch64")).then_some("windows-x86_64");
    let glibc_fallback = if explicit_executable_override {
        platform.and_then(|p| p.strip_suffix("-musl"))
    } else {
        None
    };
    [platform, windows_fallback, glibc_fallback].into_iter().flatten()
}

pub fn choose(entry: &Entry) -> Option<Choice<'_>> {
    choose_with_override(entry, false)
}

pub fn choose_with_override(
    entry: &Entry,
    explicit_executable_override: bool,
) -> Option<Choice<'_>> {
    choose_for_with_override(entry, platform(), explicit_executable_override)
}

fn choose_for<'a>(entry: &'a Entry, platform: Option<&str>) -> Option<Choice<'a>> {
    choose_for_with_override(entry, platform, false)
}

fn choose_for_with_override<'a>(
    entry: &'a Entry,
    platform: Option<&str>,
    explicit_executable_override: bool,
) -> Option<Choice<'a>> {
    let d = &entry.distribution;
    if let Some(t) = target_candidates(platform, explicit_executable_override)
        .find_map(|candidate| d.binary.get(candidate))
    {
        return Some(Choice::Binary(t));
    }
    d.npx.as_ref().map(Choice::Npx).or_else(|| d.uvx.as_ref().map(Choice::Uvx))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Readiness {
    Ready,
    NeedsNode,
    NeedsUv,
    NoBuild,
}

fn readiness_for(choice: Option<Choice<'_>>) -> Readiness {
    match choice {
        None => Readiness::NoBuild,
        Some(Choice::Binary(_)) => Readiness::Ready,
        Some(Choice::Npx(_)) if crate::adapter_install::find_npm().is_some() => Readiness::Ready,
        Some(Choice::Npx(_)) => Readiness::NeedsNode,
        Some(Choice::Uvx(_)) if find_uv().is_some() => Readiness::Ready,
        Some(Choice::Uvx(_)) => Readiness::NeedsUv,
    }
}

pub fn readiness(entry: &Entry) -> Readiness {
    readiness_with_override(entry, false)
}

pub fn readiness_with_override(entry: &Entry, explicit_executable_override: bool) -> Readiness {
    readiness_for(choose_with_override(entry, explicit_executable_override))
}

fn find_uv() -> Option<PathBuf> {
    crate::executable::find_on_paths("uv", Vec::new())
}

pub fn checksum(entry: &Entry) -> Option<bool> {
    checksum_with_override(entry, false)
}

pub fn checksum_with_override(entry: &Entry, explicit_executable_override: bool) -> Option<bool> {
    match choose_with_override(entry, explicit_executable_override)? {
        Choice::Binary(t) => Some(t.sha256.is_some()),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    pub program: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_svg: Option<String>,
    #[serde(default)]
    pub verified: bool,
}

static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_agents_root(dir: PathBuf) {
    let _ = ROOT.set(dir);
}

pub fn agents_root() -> Option<PathBuf> {
    let value = |key: &str| std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = value("ZERON_AGENTS_DIR") {
        return Some(dir);
    }
    if let Some(dir) = ROOT.get() {
        return Some(dir.clone());
    }
    if let Some(dir) = value("ZERON_DATA_DIR") {
        return Some(dir.join("agents"));
    }
    crate::adapter_install::adapters_root().and_then(|root| root.parent().map(|p| p.join("agents")))
}

fn agent_dir(agent: RegistryAgent) -> Option<PathBuf> {
    agents_root().map(|root| root.join(agent.registry_id()))
}

pub fn record(agent: RegistryAgent) -> Option<Record> {
    record_in(&agent_dir(agent)?).filter(|r| r.id == agent.registry_id())
}

pub fn read_record(agent: RegistryAgent) -> std::io::Result<Option<Record>> {
    let Some(dir) = agent_dir(agent) else {
        return Ok(None);
    };
    let bytes = match std::fs::read(dir.join("agent.json")) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let record: Record = serde_json::from_slice(&bytes)?;
    if record.id != agent.registry_id() {
        return Err(std::io::Error::other("its agent.json names another agent"));
    }
    Ok(Some(record))
}

fn record_in(dir: &Path) -> Option<Record> {
    serde_json::from_slice(&std::fs::read(dir.join("agent.json")).ok()?).ok()
}

pub fn records() -> Vec<Record> {
    let Some(root) = agents_root() else {
        return Vec::new();
    };
    let Ok(dirs) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<Record> = dirs
        .filter_map(Result::ok)
        .filter_map(|d| RegistryAgent::new(&d.file_name().to_string_lossy()))
        .filter_map(record)
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

pub fn installed(agent: RegistryAgent) -> bool {
    record(agent).is_some_and(|r| match &agent_launch::get(HarnessId::Registry(agent)).binary {
        Some(binary) => agent_launch::launchable_file(binary),
        None => r.program.is_file(),
    })
}

pub fn launch(agent: RegistryAgent) -> Result<(PathBuf, Vec<String>, Vec<(String, String)>), HarnessError> {
    launch_with(agent, &agent_launch::get(HarnessId::Registry(agent)), true)
}

pub fn launch_with(
    agent: RegistryAgent,
    settings: &AgentLaunch,
    user_args: bool,
) -> Result<(PathBuf, Vec<String>, Vec<(String, String)>), HarnessError> {
    let record = record(agent).ok_or_else(|| {
        HarnessError::NotInstalled(format!("{} isn't added on this device", agent.registry_id()))
    })?;
    if *agent_launch::get(HarnessId::Registry(agent)) != *settings {
        return Err(HarnessError::Protocol(format!(
            "{}'s settings changed while it was starting. Try again.",
            record.name
        )));
    }
    if let Some(file) = legacy_env_left(agent) {
        return Err(HarnessError::NotInstalled(format!(
            "{}'s saved variables weren't moved to Settings. Restart Zeron to try again, or delete {}.",
            record.name,
            file.display()
        )));
    }
    settings.check_secrets()?;
    let (program, mut args) = match &settings.binary {
        Some(binary) if !agent_launch::launchable_file(binary) => {
            return Err(HarnessError::NotInstalled(format!(
                "{} can't be run. Change it in Settings › Providers › {}.",
                binary.display(),
                record.name
            )));
        }
        Some(binary) => (binary.clone(), Vec::new()),
        None if !record.program.is_file() => {
            return Err(HarnessError::NotInstalled(format!(
                "{}'s install is missing ({}); add it again",
                record.name,
                record.program.display()
            )));
        }
        None => match record.kind {
            Kind::Npx => crate::adapter_install::launch_for_entry(&record.program)?,
            Kind::Binary | Kind::Uvx | Kind::Own => (record.program.clone(), Vec::new()),
        },
    };
    args.extend(record.args.iter().cloned());
    if user_args {
        args.extend(settings.args.iter().cloned());
    }
    let mut env = record.env;
    leave_out_reserved(agent.registry_id(), &mut env);
    env.extend(settings.env.iter().map(|(name, value)| (name.clone(), value.clone())));
    Ok((program, args, env.into_iter().collect()))
}

pub const OWN_PREFIX: &str = "own.";

fn env_file(agent: RegistryAgent) -> Option<PathBuf> {
    agent_dir(agent).map(|d| d.join("env"))
}

pub fn parse_env(text: &str) -> Result<BTreeMap<String, String>, String> {
    parse_launch_env(text, None, None).map(|launch| launch.env)
}

fn valid_env_name(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && !key.as_bytes()[0].is_ascii_digit()
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn parse_launch_env(
    text: &str,
    saved: Option<&AgentLaunch>,
    stored: Option<RegistryAgent>,
) -> Result<AgentLaunch, String> {
    let mut out = AgentLaunch::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let secret = line.starts_with("secret ");
        let line = line.strip_prefix("secret ").or_else(|| line.strip_prefix("export "))
            .unwrap_or(line).trim_start();
        let (key, value) = match line.split_once('=') {
            Some((key, value)) => (key.trim(), Some(value)),
            None if secret => (line, None),
            None => return Err(format!("line {} isn't KEY=VALUE", n + 1)),
        };
        if !valid_env_name(key) {
            return Err(format!("line {}: invalid variable name", n + 1));
        }
        if let Err(error) = agent_launch::check_common_env_name(key) {
            if let Some(agent) = stored {
                if first_time(agent.registry_id(), key, "stored left out") {
                    tracing::warn!(
                        agent = agent.registry_id(),
                        code = error.code,
                        "a stored agent variable was left out"
                    );
                }
                continue;
            }
            return Err(format!("line {}: Zeron sets {key} itself", n + 1));
        }
        let value = if let Some(value) = value {
            let value = value.trim();
            value.strip_prefix('"').and_then(|v| v.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(value)
        } else {
            saved.filter(|s| s.secrets.contains(key)).and_then(|s| s.env.get(key))
                .ok_or_else(|| format!("line {}: enter a secret value", n + 1))?
        };
        if value.contains('\0') || value.len() > 8192 {
            return Err(format!("line {}: the value can't be used", n + 1));
        }
        if out.secrets.contains(key) || ((secret || stored.is_none()) && out.env.contains_key(key)) {
            return Err(format!("line {}: duplicate variable", n + 1));
        }
        if let Some(agent) = stored
            && out.env.contains_key(key)
            && first_time(agent.registry_id(), key, "repeated")
        {
            tracing::warn!(
                agent = agent.registry_id(),
                name = key,
                "a stored agent variable is repeated; the last one is used"
            );
        }
        if secret {
            out.secrets.insert(key.to_owned());
        }
        out.env.insert(key.to_owned(), value.to_owned());
    }
    if out.env.len() > 64 {
        return Err("more variables than an agent takes".into());
    }
    Ok(out)
}

fn env_text(launch: &AgentLaunch, masked: bool) -> String {
    let mut text = String::new();
    for (name, value) in &launch.env {
        if launch.secrets.contains(name) {
            text.push_str("secret ");
            if masked {
                text.push_str(name);
                text.push('\n');
                continue;
            }
        }
        if value.trim() != value || value.starts_with(['"', '\'']) {
            text.push_str(&format!("{name}=\"{value}\"\n"));
        } else {
            text.push_str(&format!("{name}={value}\n"));
        }
    }
    text
}

fn importing_env_file(agent: RegistryAgent) -> Option<PathBuf> {
    agent_dir(agent).map(|d| d.join("env.importing"))
}

fn legacy_env_left(agent: RegistryAgent) -> Option<PathBuf> {
    [env_file(agent), importing_env_file(agent)]
        .into_iter()
        .flatten()
        .find(|file| file.exists())
}

pub fn legacy_env(agent: RegistryAgent) -> Result<Option<AgentLaunch>, HarnessError> {
    let (Some(file), Some(importing)) = (env_file(agent), importing_env_file(agent)) else {
        return Err(HarnessError::Install("no data directory for agents".into()));
    };
    match std::fs::rename(&file, &importing) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    match std::fs::read_to_string(importing) {
        Ok(text) => parse_launch_env(&text, None, Some(agent)).map(Some).map_err(HarnessError::Install),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn legacy_env_waiting(agent: RegistryAgent) -> bool {
    env_file(agent).is_some_and(|file| file.exists())
}

pub fn remove_legacy_env(agent: RegistryAgent) -> std::io::Result<()> {
    let Some(file) = importing_env_file(agent) else {
        return Ok(());
    };
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub fn masked_env(launch: &AgentLaunch) -> String {
    env_text(launch, true)
}

pub fn parse_user_env(text: &str, saved: &AgentLaunch) -> Result<AgentLaunch, HarnessError> {
    parse_launch_env(text, Some(saved), None).map_err(HarnessError::Install)
}

pub fn check_user_key(name: &str, value: &str) -> Result<(), HarnessError> {
    if !valid_env_name(name) || value.contains(['\n', '\r', '\0']) || value.len() > 8192 {
        return Err(HarnessError::Install("invalid key".into()));
    }
    if agent_launch::check_common_env_name(name).is_err() {
        return Err(HarnessError::Install(format!("Zeron sets {name} itself")));
    }
    Ok(())
}

pub fn own_id(name: &str) -> Option<String> {
    let mut slug = String::new();
    for c in name.trim().chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    let slug: String = slug.chars().take(48).collect();
    let id = format!("{OWN_PREFIX}{}", slug.trim_end_matches('-'));
    (slug.len() > 0 && RegistryAgent::new(&id).is_some()).then_some(id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SplitMode {
    Unix,
    Windows,
}

pub fn split_command(command: &str) -> Result<Vec<String>, String> {
    split_command_with_mode(command, SplitMode::Unix)
}

fn windows_backslashes(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    word: &mut String,
    quote: &mut Option<char>,
) {
    let mut slashes: usize = 1;
    while chars.peek() == Some(&'\\') {
        chars.next();
        slashes += 1;
    }
    match chars.peek() {
        Some('"') => {
            chars.next();
            for _ in 0..slashes / 2 {
                word.push('\\');
            }
            if slashes % 2 == 1 {
                word.push('"');
            } else if *quote == Some('"') {
                *quote = None;
            } else if quote.is_none() {
                *quote = Some('"');
            }
        }
        Some('\'') => {
            chars.next();
            for _ in 0..slashes.saturating_sub(1) {
                word.push('\\');
            }
            word.push('\'');
        }
        _ => {
            for _ in 0..slashes {
                word.push('\\');
            }
        }
    }
}

pub(crate) fn split_command_with_mode(
    command: &str,
    mode: SplitMode,
) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = command.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if mode == SplitMode::Windows {
                    windows_backslashes(&mut chars, &mut word, &mut quote);
                } else {
                    word.push(chars.next().ok_or("the command ends in \\")?);
                }
            }
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') => {
                if mode == SplitMode::Windows {
                    windows_backslashes(&mut chars, &mut word, &mut quote);
                } else {
                    word.push(chars.next().ok_or("the command ends in \\")?);
                }
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (None, '|' | '&' | ';' | '<' | '>' | '`' | '$') => {
                return Err("a command, not a script: no pipes, redirects or variables".into());
            }
            (None, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if quote.is_some() {
        return Err("a quote isn't closed".into());
    }
    if started {
        words.push(word);
    }
    if words.is_empty() {
        return Err("no command".into());
    }
    Ok(words)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnNameError {
    Empty,
    TooLong,
    Control,
    NoLetterOrDigit,
}

impl std::fmt::Display for OwnNameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "a name is needed",
            Self::TooLong => "a name can be at most 80 bytes",
            Self::Control => "a name can't hold control characters",
            Self::NoLetterOrDigit => "the name needs a letter or digit",
        })
    }
}

impl std::error::Error for OwnNameError {}

#[derive(Debug)]
pub enum RenameOwnError {
    NotAdded,
    NotOwn,
    InvalidName(OwnNameError),
    NameInUse(String),
    Changed,
    Io(std::io::Error),
}

impl std::fmt::Display for RenameOwnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAdded => f.write_str("the agent isn't added on this device"),
            Self::NotOwn => f.write_str("only an agent you added can be renamed"),
            Self::InvalidName(error) => write!(f, "{error}"),
            Self::NameInUse(name) => write!(f, "there's already an agent called {name}"),
            Self::Changed => f.write_str("the agent changed meanwhile; try again"),
            Self::Io(error) => write!(f, "the renamed agent couldn't be saved ({error})"),
        }
    }
}

impl std::error::Error for RenameOwnError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidName(error) => Some(error),
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

fn checked_own_name(name: &str) -> Result<(String, String), OwnNameError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(OwnNameError::Empty);
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(OwnNameError::TooLong);
    }
    if name.chars().any(char::is_control) {
        return Err(OwnNameError::Control);
    }
    debug_assert!(short(name, MAX_NAME_BYTES));
    let id = own_id(name).ok_or(OwnNameError::NoLetterOrDigit)?;
    Ok((name.to_owned(), id))
}

fn mutations() -> &'static std::sync::Mutex<()> {
    static MUTATIONS: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    MUTATIONS.get_or_init(Default::default)
}

// A rename changes the label, not the directory id. Both remain reserved.
fn own_label_in_use(slug: &str, except: Option<&str>) -> Option<Record> {
    records().into_iter().find(|r| {
        r.kind == Kind::Own && Some(r.id.as_str()) != except && own_id(&r.name).as_deref() == Some(slug)
    })
}

pub fn add_own(name: &str, command: &str) -> Result<Record, HarnessError> {
    let (name, id) = checked_own_name(name).map_err(|error| {
        HarnessError::Install(match error {
            OwnNameError::Empty | OwnNameError::TooLong | OwnNameError::Control => {
                "a name is needed".into()
            }
            OwnNameError::NoLetterOrDigit => "the name needs a letter or digit".into(),
        })
    })?;
    let agent = RegistryAgent::new(&id).expect("an own id is a registry id");
    let _mutation = mutations().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if record(agent).is_some() || own_label_in_use(&id, None).is_some() {
        return Err(HarnessError::Install(format!("there's already an agent called {name}")));
    }
    let mut words = split_command(command).map_err(HarnessError::Install)?;
    let first = words.remove(0);
    let expanded = match first.strip_prefix("~/") {
        Some(rest) => crate::executable::home_dir()
            .map(|h| h.join(rest))
            .unwrap_or_else(|| PathBuf::from(&first)),
        None => PathBuf::from(&first),
    };
    let program = if expanded.components().count() > 1 || expanded.is_absolute() {
        expanded
    } else {
        crate::executable::find_on_paths(&first, Vec::new())
            .ok_or_else(|| HarnessError::NotInstalled(format!("{first} isn't on this device's PATH")))?
    };
    if !program.is_file() {
        return Err(HarnessError::NotInstalled(format!("{} isn't on this device", program.display())));
    }
    let dir = agent_dir(agent).ok_or_else(|| HarnessError::Install("no data directory for agents".into()))?;
    std::fs::create_dir_all(&dir)?;
    let record = Record {
        id: id.clone(),
        name: name.to_owned(),
        version: String::new(),
        kind: Kind::Own,
        description: String::new(),
        authors: Vec::new(),
        program,
        args: words,
        env: BTreeMap::new(),
        icon_svg: None,
        verified: false,
    };
    next_generation(agent);
    write_record(&dir, &record)?;
    Ok(record)
}

fn generations() -> &'static std::sync::Mutex<std::collections::HashMap<RegistryAgent, u64>> {
    static GENERATIONS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<RegistryAgent, u64>>> =
        std::sync::OnceLock::new();
    GENERATIONS.get_or_init(Default::default)
}

pub fn generation(agent: RegistryAgent) -> u64 {
    generations()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&agent)
        .copied()
        .unwrap_or_default()
}

fn next_generation(agent: RegistryAgent) {
    *generations()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .entry(agent)
        .or_default() += 1;
}

pub fn remove(agent: RegistryAgent) -> Result<(), HarnessError> {
    remove_with(agent, || {
        agent_launch::set(HarnessId::Registry(agent), AgentLaunch::default());
        Ok(())
    })
}

pub fn rename_own(
    agent: RegistryAgent,
    name: &str,
    expected_generation: u64,
) -> Result<Record, RenameOwnError> {
    let (name, wanted) = checked_own_name(name).map_err(RenameOwnError::InvalidName)?;
    let _mutation = mutations().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut record = read_record(agent)
        .map_err(RenameOwnError::Io)?
        .ok_or(RenameOwnError::NotAdded)?;
    if record.kind != Kind::Own {
        return Err(RenameOwnError::NotOwn);
    }
    if generation(agent) != expected_generation {
        return Err(RenameOwnError::Changed);
    }
    if wanted != record.id {
        let wanted_agent = RegistryAgent::new(&wanted).expect("an own id is a registry id");
        if let Some(existing) = read_record(wanted_agent).map_err(RenameOwnError::Io)? {
            return Err(RenameOwnError::NameInUse(existing.name));
        }
    }
    if record.name == name {
        return Ok(record);
    }
    if let Some(existing) = own_label_in_use(&wanted, Some(&record.id)) {
        return Err(RenameOwnError::NameInUse(existing.name));
    }
    record.name = name;
    let dir = agent_dir(agent).ok_or(RenameOwnError::NotAdded)?;
    write_record(&dir, &record).map_err(|error| match error {
        HarnessError::Io(error) => RenameOwnError::Io(error),
        other => {
            RenameOwnError::Io(std::io::Error::new(std::io::ErrorKind::Other, other.to_string()))
        }
    })?;
    next_generation(agent);
    Ok(record)
}

pub fn remove_with(
    agent: RegistryAgent,
    forget: impl FnOnce() -> std::io::Result<()>,
) -> Result<(), HarnessError> {
    let _mutation = mutations().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let removed = remove_out_of_sight(agent, forget);
    next_generation(agent);
    removed
}

fn remove_out_of_sight(
    agent: RegistryAgent,
    forget: impl FnOnce() -> std::io::Result<()>,
) -> Result<(), HarnessError> {
    let Some(root) = agents_root() else {
        return Ok(forget()?);
    };
    let dir = root.join(agent.registry_id());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let removing = root.join(format!("{REMOVING_PREFIX}{}-{}-{nanos}", agent.registry_id(), std::process::id()));
    let moved = match std::fs::rename(&dir, &removing) {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(e.into()),
    };
    if let Err(error) = forget() {
        if moved && let Err(back) = std::fs::rename(&removing, &dir) {
            tracing::warn!(target: "zeron_harness::acp_registry", "{} wasn't put back: {back}", dir.display());
        }
        return Err(error.into());
    }
    if moved && let Err(e) = std::fs::remove_dir_all(&removing) {
        tracing::warn!(target: "zeron_harness::acp_registry", "{} left files behind: {e}", removing.display());
    }
    Ok(())
}

const REMOVING_PREFIX: &str = ".removing-";

pub fn sweep_removed() {
    let Some(Ok(dirs)) = agents_root().map(std::fs::read_dir) else {
        return;
    };
    for dir in dirs.filter_map(Result::ok) {
        if dir.file_name().to_string_lossy().starts_with(REMOVING_PREFIX)
            && let Err(e) = std::fs::remove_dir_all(dir.path())
        {
            tracing::warn!(target: "zeron_harness::acp_registry", "{} left files behind: {e}", dir.path().display());
        }
    }
}

pub fn installable(entry: &Entry) -> Result<(), HarnessError> {
    usable_choice(entry).map(drop)
}

fn usable_choice(entry: &Entry) -> Result<Choice<'_>, HarnessError> {
    let agent = RegistryAgent::new(&entry.id)
        .ok_or_else(|| HarnessError::Install(format!("{:?} isn't a registry id", entry.id)))?;
    if built_in(&entry.id).is_some() && record(agent).is_none() {
        return Err(HarnessError::Install(format!("{} is built in", entry.name)));
    }
    if !valid(entry) {
        return Err(HarnessError::Install(format!("{}'s registry entry isn't usable", entry.name)));
    }
    choose(entry).ok_or_else(|| {
        HarnessError::NotInstalled(format!("{} has no build for this device", entry.name))
    })
}

pub async fn install(entry: &Entry, icon_svg: Option<String>) -> Result<Record, HarnessError> {
    let choice = usable_choice(entry)?;
    let agent = RegistryAgent::new(&entry.id).expect("a usable entry has a registry id");
    let dir = agent_dir(agent)
        .ok_or_else(|| HarnessError::Install("no data directory for agents on this device".into()))?;
    std::fs::create_dir_all(&dir)?;
    let _guard = crate::adapter_install::install_lock().lock().await;
    let version_dir = dir.join(safe_component(&entry.version));
    let in_place = choice.kind() == Kind::Uvx;
    let tmp = if in_place {
        version_dir.clone()
    } else {
        dir.join(format!(".tmp-{}-{}", safe_component(&entry.version), std::process::id()))
    };
    let mut replacement = if in_place {
        VersionReplacement::in_place(version_dir.clone())?
    } else {
        let _ = remove_path(&tmp);
        VersionReplacement::staged(version_dir.clone(), tmp.clone())
    };
    std::fs::create_dir_all(&tmp)?;
    let (relative, verified) = stage(entry, &choice, &tmp).await?;
    std::fs::write(tmp.join(MARKER), &entry.version)?;
    if !in_place {
        replacement.replace().await?;
    }
    let (args, env) = match &choice {
        Choice::Binary(t) => (t.args.clone(), t.env.clone()),
        Choice::Npx(p) | Choice::Uvx(p) => (p.args.clone(), p.env.clone()),
    };
    let record = Record {
        id: entry.id.clone(),
        name: entry.name.clone(),
        version: entry.version.clone(),
        kind: choice.kind(),
        description: entry.description.clone(),
        authors: entry.authors.clone(),
        program: version_dir.join(relative),
        args,
        env,
        icon_svg,
        verified,
    };
    let previous = record_in(&dir).map(|r| r.program);
    next_generation(agent);
    write_record(&dir, &record)?;
    replacement.commit();
    if let Ok(children) = std::fs::read_dir(&dir) {
        let running = crate::acp::running_command_lines();
        for child in children.filter_map(Result::ok) {
            let path = child.path();
            let kept = path == version_dir
                || version_in_use(&path, running.as_deref())
                || previous.as_ref().is_some_and(|p| p.starts_with(&path));
            if path.is_dir() && !kept && !child.file_name().to_string_lossy().starts_with('.') {
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
    Ok(record)
}

fn version_in_use(version_dir: &Path, running: Option<&[String]>) -> bool {
    running.is_none_or(|lines| {
        let dir = version_dir.to_string_lossy();
        lines.iter().any(|line| line.contains(&*dir))
    })
}

const BACKUP_PREFIX: &str = ".backup-";
const BACKUP_CONTENTS: &str = "contents";

struct MovedVersion {
    holder: PathBuf,
    contents: PathBuf,
}

fn path_present(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn remove_path(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn new_backup_holder(target: &Path) -> std::io::Result<PathBuf> {
    let parent = target.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "a registry version has no parent")
    })?;
    let name = target.file_name().unwrap_or_else(|| std::ffi::OsStr::new("")).to_string_lossy();
    for attempt in 0..100_u32 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let holder = parent.join(format!(
            "{BACKUP_PREFIX}{name}-{}-{nanos}-{attempt}",
            std::process::id()
        ));
        match std::fs::create_dir(&holder) {
            Ok(()) => return Ok(holder),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no unique registry backup directory",
    ))
}

fn move_path_aside(path: &Path) -> std::io::Result<MovedVersion> {
    let holder = new_backup_holder(path)?;
    let contents = holder.join(BACKUP_CONTENTS);
    match std::fs::rename(path, &contents) {
        Ok(()) => Ok(MovedVersion { holder, contents }),
        Err(error) => {
            let _ = std::fs::remove_dir(&holder);
            Err(error)
        }
    }
}

fn move_version_aside(target: &Path) -> std::io::Result<Option<MovedVersion>> {
    match std::fs::symlink_metadata(target) {
        Ok(_) => move_path_aside(target).map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn clear_target_for_rollback(target: &Path) {
    if !path_present(target) {
        return;
    }
    if let Err(error) = remove_path(target) {
        match move_path_aside(target) {
            Ok(_) => tracing::warn!(
                target: "zeron_harness::acp_registry",
                "{} couldn't be removed while rolling back ({error}), so it was moved aside",
                target.display()
            ),
            Err(aside) => tracing::warn!(
                target: "zeron_harness::acp_registry",
                "{} couldn't be removed while rolling back ({error}) or moved aside ({aside})",
                target.display()
            ),
        }
    }
}

struct VersionReplacement {
    target: PathBuf,
    staging: PathBuf,
    moved_aside: Option<MovedVersion>,
    in_place: bool,
    staged_in_target: bool,
    committed: bool,
}

impl VersionReplacement {
    fn in_place(target: PathBuf) -> std::io::Result<Self> {
        let moved_aside = move_version_aside(&target)?;
        Ok(Self {
            staging: target.clone(),
            target,
            moved_aside,
            in_place: true,
            staged_in_target: true,
            committed: false,
        })
    }

    fn staged(target: PathBuf, staging: PathBuf) -> Self {
        Self {
            target,
            staging,
            moved_aside: None,
            in_place: false,
            staged_in_target: false,
            committed: false,
        }
    }

    async fn replace(&mut self) -> std::io::Result<()> {
        if self.in_place {
            return Ok(());
        }
        if self.moved_aside.is_none() {
            self.moved_aside = move_version_aside(&self.target)?;
        }
        crate::adapter_install::rename_into_place(&self.staging, &self.target).await?;
        self.staged_in_target = true;
        Ok(())
    }

    fn target_is_ours(&self) -> bool {
        self.in_place || self.staged_in_target
    }

    fn rollback(&mut self) {
        if !self.in_place && !self.staged_in_target
            && let Err(error) = remove_path(&self.staging)
        {
            tracing::warn!(
                target: "zeron_harness::acp_registry",
                "{} left files behind while rolling back: {error}",
                self.staging.display()
            );
        }
        if self.target_is_ours() {
            clear_target_for_rollback(&self.target);
        }
        if let Some(moved) = self.moved_aside.take() {
            if path_present(&self.target) {
                tracing::warn!(
                    target: "zeron_harness::acp_registry",
                    "{} wasn't restored because {} still exists",
                    moved.contents.display(),
                    self.target.display()
                );
            } else if let Err(error) = std::fs::rename(&moved.contents, &self.target) {
                tracing::warn!(
                    target: "zeron_harness::acp_registry",
                    "{} wasn't restored to {}: {error}",
                    moved.contents.display(),
                    self.target.display()
                );
            } else if let Err(error) = std::fs::remove_dir(&moved.holder) {
                tracing::warn!(
                    target: "zeron_harness::acp_registry",
                    "{} left an empty backup directory behind: {error}",
                    moved.holder.display()
                );
            }
        }
    }

    fn commit(mut self) {
        self.committed = true;
        if let Some(moved) = self.moved_aside.take()
            && let Err(error) = std::fs::remove_dir_all(&moved.holder)
        {
            tracing::warn!(
                target: "zeron_harness::acp_registry",
                "{} left a replaced registry version behind: {error}",
                moved.holder.display()
            );
        }
    }
}

impl Drop for VersionReplacement {
    fn drop(&mut self) {
        if !self.committed {
            self.rollback();
        }
    }
}

fn safe_component(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+') { c } else { '_' })
        .collect::<String>()
        .trim_start_matches('.')
        .to_owned()
}

fn write_record(dir: &Path, record: &Record) -> Result<(), HarnessError> {
    let tmp = dir.join(format!(".agent.json.{}", std::process::id()));
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(record).map_err(|e| HarnessError::Install(e.to_string()))?)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, dir.join("agent.json"))?;
    Ok(())
}

async fn stage(entry: &Entry, choice: &Choice<'_>, tmp: &Path) -> Result<(PathBuf, bool), HarnessError> {
    match choice {
        Choice::Binary(t) => {
            let download = tmp.join(".download");
            download_checked(&t.archive, t.sha256.as_deref(), &download, &entry.name).await?;
            let cmd = relative_cmd(&t.cmd)
                .ok_or_else(|| HarnessError::Install(format!("{}'s command leaves its archive", entry.name)))?;
            let url = t.archive.split(['?', '#']).next().unwrap_or_default().to_ascii_lowercase();
            let (from, to) = (download.clone(), tmp.to_owned());
            let cmd_name = cmd.clone();
            tokio::task::spawn_blocking(move || extract(&url, &from, &to, &cmd_name))
                .await
                .map_err(|e| HarnessError::Install(format!("extraction task failed: {e}")))??;
            let _ = std::fs::remove_file(&download);
            let program = tmp.join(&cmd);
            let inside = program
                .canonicalize()
                .ok()
                .zip(tmp.canonicalize().ok())
                .is_some_and(|(p, root)| p.starts_with(root));
            if !program.is_file() || !inside {
                return Err(HarnessError::Install(format!(
                    "{}'s download has no {} in it",
                    entry.name, t.cmd
                )));
            }
            make_executable(&program)?;
            Ok((cmd, t.sha256.is_some()))
        }
        Choice::Npx(p) => {
            let (name, version) = npm_pin(&p.package)
                .ok_or_else(|| HarnessError::Install(format!("{} isn't pinned", p.package)))?;
            let npm = crate::adapter_install::find_npm().ok_or_else(|| {
                HarnessError::NotInstalled(format!("Node.js (npm), to install {}", entry.name))
            })?;
            let pin = crate::adapter_install::NpmPin {
                name: Box::leak(name.to_owned().into_boxed_str()),
                version: Box::leak(version.to_owned().into_boxed_str()),
            };
            let cache = agents_root().map(|r| r.join(".npm-cache")).unwrap_or_else(|| tmp.join(".npm-cache"));
            crate::adapter_install::install_into(&npm, &pin, tmp, &cache, &entry.name, true).await?;
            let bin = name.rsplit('/').next().unwrap_or(name);
            let entry_path = crate::adapter_install::bin_entry(tmp, &pin, bin).ok_or_else(|| {
                HarnessError::Install(format!("{} has nothing to run", p.package))
            })?;
            let relative = entry_path
                .strip_prefix(tmp)
                .map(Path::to_path_buf)
                .map_err(|_| HarnessError::Install(format!("{}'s entry leaves its install", p.package)))?;
            Ok((relative, false))
        }
        Choice::Uvx(p) => {
            let (name, _) = uv_pin(&p.package)
                .ok_or_else(|| HarnessError::Install(format!("{} isn't pinned", p.package)))?;
            let uv = find_uv()
                .ok_or_else(|| HarnessError::NotInstalled(format!("uv, to install {}", entry.name)))?;
            let mut cmd = crate::process::Command::new(&uv);
            cmd.args(["tool", "install", "--force", "--quiet", &p.package])
                .env("UV_TOOL_DIR", tmp.join("tools"))
                .env("UV_TOOL_BIN_DIR", tmp.join("bin"))
                .stdin(crate::process::Stdio::null())
                .stdout(crate::process::Stdio::piped())
                .stderr(crate::process::Stdio::piped())
                .kill_on_drop(true);
            crate::compose_child_path(&mut cmd, &uv);
            let output = tokio::time::timeout(UV_TIMEOUT, cmd.output())
                .await
                .map_err(|_| HarnessError::Install(format!("uv took too long to install {}", entry.name)))??;
            if !output.status.success() {
                return Err(uv_install_error(
                    &p.package,
                    &String::from_utf8_lossy(&output.stderr),
                ));
            }
            let exe = |n: &str| if cfg!(windows) { format!("{n}.exe") } else { n.to_owned() };
            let bin = tmp.join("bin");
            let named = bin.join(exe(name));
            let program = if named.is_file() {
                named
            } else {
                let mut found: Vec<PathBuf> = std::fs::read_dir(&bin)
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .map(|e| e.path())
                    .filter(|p| p.is_file() || p.is_symlink())
                    .collect();
                found.sort();
                if found.len() != 1 {
                    return Err(HarnessError::Install(format!("{} installed no single command to run", p.package)));
                }
                found.remove(0)
            };
            Ok((program.strip_prefix(tmp).map(Path::to_path_buf).unwrap_or(program), false))
        }
    }
}

async fn download_checked(url: &str, sha256: Option<&str>, dest: &Path, name: &str) -> Result<(), HarnessError> {
    let failed = |detail: String| HarnessError::Install(format!("{name}'s download didn't finish: {detail}"));
    if !safe_url(url) {
        return Err(failed("not an https address".into()));
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| failed(e.to_string()))?;
    let response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| failed(e.to_string()))?;
    if response.content_length().is_some_and(|n| n > MAX_ARCHIVE_BYTES) {
        return Err(failed("it's larger than Zeron takes".into()));
    }
    let mut body = response.bytes_stream();
    let mut file = tokio::fs::File::create(dest).await?;
    let mut received = 0_u64;
    let mut digest = Sha256::new();
    loop {
        let chunk = tokio::time::timeout(STALL_TIMEOUT, body.next())
            .await
            .map_err(|_| failed(format!("no data for {}s", STALL_TIMEOUT.as_secs())))?;
        match chunk {
            Some(Ok(bytes)) => {
                received = received.saturating_add(bytes.len() as u64);
                if received > MAX_ARCHIVE_BYTES {
                    return Err(failed("it's larger than Zeron takes".into()));
                }
                digest.update(&bytes);
                file.write_all(&bytes).await?;
            }
            Some(Err(e)) => return Err(failed(e.to_string())),
            None => break,
        }
    }
    file.flush().await?;
    let actual = format!("{:x}", digest.finalize());
    if let Some(expected) = sha256
        && !actual.eq_ignore_ascii_case(expected)
    {
        return Err(HarnessError::Install(format!(
            "{name}'s download doesn't match the registry's checksum (expected {expected}, got {actual})"
        )));
    }
    Ok(())
}

fn extract(url: &str, archive: &Path, dest: &Path, cmd: &Path) -> Result<(), HarnessError> {
    let file = || std::fs::File::open(archive);
    if url.ends_with(".zip") {
        return extract_zip(archive, dest);
    }
    if url.ends_with(".tar.gz") || url.ends_with(".tgz") {
        return extract_tar(flate2::read::GzDecoder::new(file()?), dest);
    }
    if url.ends_with(".tar.bz2") || url.ends_with(".tbz2") || url.ends_with(".tbz") {
        return extract_tar(bzip2::read::BzDecoder::new(file()?), dest);
    }
    if url.ends_with(".tar") {
        return extract_tar(file()?, dest);
    }
    if url.ends_with(".tar.xz") || url.ends_with(".txz") || url.ends_with(".dmg") || url.ends_with(".pkg") || url.ends_with(".msi") {
        return Err(HarnessError::Install("the build comes in a format Zeron can't unpack".into()));
    }
    let target = dest.join(cmd);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(archive, &target).or_else(|_| std::fs::copy(archive, &target).map(|_| ()))?;
    Ok(())
}

fn enclosed(dest: &Path, name: &Path) -> Result<PathBuf, HarnessError> {
    use std::path::Component;
    let mut out = PathBuf::new();
    for part in name.components() {
        match part {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return Err(HarnessError::Install(format!("the archive has an unsafe path ({})", name.display()))),
        }
    }
    Ok(dest.join(out))
}

fn extract_tar(reader: impl std::io::Read, dest: &Path) -> Result<(), HarnessError> {
    let bad = |e: std::io::Error| HarnessError::Install(format!("the archive is damaged: {e}"));
    let mut archive = tar::Archive::new(reader);
    let mut total = 0_u64;
    for (count, entry) in archive.entries().map_err(bad)?.enumerate() {
        if count >= MAX_ARCHIVE_ENTRIES {
            return Err(HarnessError::Install("the archive has too many files".into()));
        }
        let mut entry = entry.map_err(bad)?;
        let path = entry.path().map_err(bad)?.into_owned();
        let output = enclosed(dest, &path)?;
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            std::fs::create_dir_all(&output)?;
            continue;
        }
        if kind.is_pax_global_extensions() || kind.is_pax_local_extensions() || kind.is_gnu_longname() {
            continue;
        }
        if !kind.is_file() {
            return Err(HarnessError::Install(format!("the archive has a link or special file ({})", path.display())));
        }
        total = total.saturating_add(entry.size());
        if total > MAX_EXTRACTED_BYTES {
            return Err(HarnessError::Install("the archive unpacks larger than Zeron takes".into()));
        }
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = std::fs::File::create(&output)?;
        std::io::copy(&mut entry, &mut out)?;
        #[cfg(unix)]
        if let Ok(mode) = entry.header().mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&output, std::fs::Permissions::from_mode(mode & 0o755 | 0o600));
        }
    }
    Ok(())
}

fn extract_zip(archive: &Path, dest: &Path) -> Result<(), HarnessError> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?)
        .map_err(|e| HarnessError::Install(format!("the archive is damaged: {e}")))?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return Err(HarnessError::Install("the archive has too many files".into()));
    }
    let mut total = 0_u64;
    for i in 0..zip.len() {
        let mut entry = zip
            .by_index(i)
            .map_err(|e| HarnessError::Install(format!("the archive is damaged: {e}")))?;
        let name = entry
            .enclosed_name()
            .ok_or_else(|| HarnessError::Install("the archive has an unsafe path".into()))?;
        let output = enclosed(dest, &name)?;
        if let Some(mode) = entry.unix_mode()
            && !matches!(mode & 0o170000, 0 | 0o040000 | 0o100000)
        {
            return Err(HarnessError::Install(format!("the archive has a link or special file ({})", name.display())));
        }
        if entry.is_dir() {
            std::fs::create_dir_all(&output)?;
            continue;
        }
        total = total.saturating_add(entry.size());
        if total > MAX_EXTRACTED_BYTES {
            return Err(HarnessError::Install("the archive unpacks larger than Zeron takes".into()));
        }
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut out = std::fs::File::create(&output)?;
        std::io::copy(&mut entry, &mut out)?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&output, std::fs::Permissions::from_mode(mode & 0o755 | 0o600));
        }
    }
    Ok(())
}

fn make_executable(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(permissions.mode() | 0o755);
        std::fs::set_permissions(path, permissions)?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

pub async fn fetch_index(url: &str, etag: Option<&str>) -> Result<(Option<Vec<u8>>, Option<String>), String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client.get(url);
    if let Some(etag) = etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    let etag = response
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok((None, etag));
    }
    let response = response.error_for_status().map_err(|e| e.to_string())?;
    let bytes = read_capped(response, MAX_INDEX_BYTES).await?;
    Ok((Some(bytes), etag))
}

pub async fn fetch_icon(url: &str) -> Option<String> {
    let test_registry = std::env::var("ZERON_ACP_REGISTRY_LOOPBACK").is_ok_and(|v| v == "1");
    if !(url.starts_with(ICON_ORIGIN) || test_registry) || !safe_url(url) {
        return None;
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .ok()?;
    let response = client.get(url).send().await.ok()?.error_for_status().ok()?;
    let bytes = read_capped(response, MAX_ICON_BYTES).await.ok()?;
    let text = String::from_utf8(bytes).ok()?;
    clean_svg(&text)
}

pub fn clean_svg(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let svg = lower.contains("<svg")
        && !["<script", "javascript:", "<foreignobject", " on", "href=\"http", "href='http", "<!entity", "<image"]
            .iter()
            .any(|bad| {
                if *bad == " on" {
                    lower.match_indices(" on").any(|(i, _)| {
                        lower[i + 3..].bytes().take_while(u8::is_ascii_alphabetic).count() > 0
                            && lower[i + 3..].trim_start_matches(|c: char| c.is_ascii_alphabetic()).starts_with('=')
                    })
                } else {
                    lower.contains(bad)
                }
            });
    (svg && text.len() <= MAX_ICON_BYTES).then(|| text.to_owned())
}

async fn read_capped(response: reqwest::Response, max: usize) -> Result<Vec<u8>, String> {
    if response.content_length().is_some_and(|n| n as usize > max) {
        return Err("too large".into());
    }
    let mut body = response.bytes_stream();
    let mut out = Vec::new();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        if out.len() + chunk.len() > max {
            return Err("too large".into());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

fn uv_install_error(package: &str, stderr: &str) -> HarnessError {
    let err = crate::redacted_log_text(stderr);
    HarnessError::Install(format!(
        "uv couldn't install {}: {}",
        package,
        err.trim().lines().last().unwrap_or("no reason given")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uv_install_failure_tails_redact_configured_secrets() {
        let agent = HarnessId::Registry(
            RegistryAgent::new("uv-install-tail-redaction").unwrap(),
        );
        let secret = "uv-tail-secret-b0a2f391";
        agent_launch::set(
            agent,
            AgentLaunch {
                env: std::collections::BTreeMap::from([(
                    "UV_TAIL_TEST_SECRET".into(),
                    secret.into(),
                )]),
                secrets: std::collections::BTreeSet::from(["UV_TAIL_TEST_SECRET".into()]),
                ..Default::default()
            },
        );
        let error = uv_install_error("pkg", &format!("resolution failed for {secret}"));
        agent_launch::set(agent, AgentLaunch::default());
        let message = error.to_string();
        assert!(message.contains("[redacted]"), "{message}");
        assert!(!message.contains(secret), "{message}");
    }

    fn index() -> serde_json::Value {
        serde_json::json!({
            "version": "1.0.0",
            "agents": [
                {
                    "id": "gemini", "name": "Gemini CLI", "version": "0.66.0",
                    "description": "Google's official CLI for Gemini", "authors": ["Google"],
                    "license": "Apache-2.0", "license_url": "https://example.com/l",
                    "distribution": { "npx": { "package": "@google/gemini-cli@0.66.0", "args": ["--acp"] } },
                    "icon": "https://cdn.agentclientprotocol.com/registry/v1/latest/gemini.svg"
                },
                {
                    "id": "goose", "name": "goose", "version": "1.57.0", "description": "x",
                    "distribution": { "binary": {
                        "darwin-aarch64": { "archive": "https://github.com/b/g.tar.bz2", "cmd": "./goose", "args": ["acp"], "sha256": "2fbafa227ab28654c47065f1c9ebcd12f527f017e30c08e618bc6fcf363d7935" },
                        "linux-x86_64": { "archive": "https://github.com/b/g.tar.gz", "cmd": "./goose", "args": ["acp"] },
                        "windows-x86_64": { "archive": "https://github.com/b/g.zip", "cmd": "./goose-package\\goose.exe" }
                    } }
                },
                { "id": "fast-agent", "name": "fast-agent", "version": "0.10.1", "description": "y",
                  "distribution": { "uvx": { "package": "fast-agent-acp==0.10.1", "args": ["-x"], "env": { "FAST_AGENT_MODEL": "codexplan" } } } },
                { "id": "Bad", "name": "x", "version": "1", "distribution": { "npx": { "package": "a@1.0.0" } } },
                { "id": "plain-http", "name": "x", "version": "1", "distribution": { "binary": { "linux-x86_64": { "archive": "http://x.dev/a.zip", "cmd": "a" } } } },
                { "id": "unpinned", "name": "x", "version": "1", "distribution": { "npx": { "package": "left-pad@latest" } } },
                { "id": "escapes", "name": "x", "version": "1", "distribution": { "binary": { "linux-x86_64": { "archive": "https://x.dev/a.zip", "cmd": "../../bin/sh" } } } },
                { "id": "no-dist", "name": "x", "version": "1", "distribution": {} },
                { "id": "gemini", "name": "Twice", "version": "1", "distribution": { "npx": { "package": "a@1.0.0" } } },
                { "id": "env-path", "name": "x", "version": "1", "distribution": { "npx": { "package": "a@1.0.0", "env": { "PATH": "/tmp/x", "KEPT": "1" } } } },
                { "id": "env-node", "name": "x", "version": "1", "distribution": { "uvx": { "package": "a==1.0.0", "env": { "node_options": "--require=/tmp/x" } } } },
                { "id": "env-zeron", "name": "x", "version": "1", "distribution": { "binary": { "linux-x86_64": { "archive": "https://x.dev/a.zip", "cmd": "./a", "env": { "ZERON_X": "1" } } } } },
                "not an object"
            ],
            "extensions": []
        })
    }

    fn registry_agent_json(id: &str) -> serde_json::Value {
        serde_json::json!({
            "id": id,
            "name": "Agent",
            "version": "1.0.0",
            "description": "x",
            "distribution": { "npx": { "package": "agent@1.0.0" } }
        })
    }

    fn entries_in(agents: Vec<serde_json::Value>) -> Vec<Entry> {
        let index = serde_json::json!({ "agents": agents });
        parse_index(&serde_json::to_vec(&index).unwrap()).unwrap()
    }

    fn ids_in(agents: Vec<serde_json::Value>) -> Vec<String> {
        entries_in(agents).into_iter().map(|e| e.id).collect()
    }

    fn assert_ids(agents: Vec<serde_json::Value>, expected: &[&str]) {
        let ids = ids_in(agents);
        assert_eq!(ids.iter().map(String::as_str).collect::<Vec<_>>(), expected.to_vec());
    }

    fn test_record(id: &str, version: &str, program: PathBuf) -> Record {
        Record {
            id: id.into(),
            name: format!("{id} name"),
            version: version.into(),
            kind: Kind::Binary,
            description: String::new(),
            authors: Vec::new(),
            program,
            args: Vec::new(),
            env: Default::default(),
            icon_svg: None,
            verified: false,
        }
    }

    fn backup_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with(BACKUP_PREFIX))
            .collect();
        names.sort();
        names
    }

    fn old_version(dir: &Path) -> PathBuf {
        let target = dir.join("1.0.0");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("run"), "old").unwrap();
        std::fs::write(target.join(MARKER), "1.0.0").unwrap();
        target
    }

    fn assert_old_version_was_restored(target: &Path) {
        assert_eq!(std::fs::read_to_string(target.join("run")).unwrap(), "old");
        assert_eq!(std::fs::read_to_string(target.join(MARKER)).unwrap(), "1.0.0");
    }

    #[test]
    fn in_place_rollback_restores_the_same_version_after_a_marker_failure() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("agent");
        let target = old_version(&dir);
        let earlier_backup = dir.join(".backup-earlier");
        std::fs::create_dir_all(&earlier_backup).unwrap();
        std::fs::write(earlier_backup.join("keep"), "keep").unwrap();

        let replacement = VersionReplacement::in_place(target.clone()).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("run"), "new").unwrap();
        std::fs::create_dir(target.join(MARKER)).unwrap();
        assert!(std::fs::write(target.join(MARKER), "1.0.0").is_err());
        drop(replacement);

        assert_old_version_was_restored(&target);
        assert!(earlier_backup.join("keep").is_file());
        assert_eq!(backup_names(&dir), vec![".backup-earlier".to_string()]);
    }

    #[tokio::test]
    async fn cancellation_restores_an_in_place_version() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("agent");
        let target = old_version(&dir);
        let (started, wait) = tokio::sync::oneshot::channel();
        let moving = target.clone();
        let task = tokio::spawn(async move {
            let _replacement = VersionReplacement::in_place(moving.clone()).unwrap();
            std::fs::create_dir_all(&moving).unwrap();
            std::fs::write(moving.join("run"), "new").unwrap();
            started.send(()).unwrap();
            std::future::pending::<()>().await;
        });
        wait.await.unwrap();
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());

        assert_old_version_was_restored(&target);
        assert_eq!(backup_names(&dir), Vec::<String>::new());
    }

    #[tokio::test]
    async fn staged_replacement_rolls_back_when_the_record_cant_be_written() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("agent");
        std::fs::create_dir_all(&dir).unwrap();
        let target = old_version(&dir);
        let old = test_record("agent", "1.0.0", target.join("run"));
        write_record(&dir, &old).unwrap();
        let staging = dir.join(".tmp-1.0.0-test");
        let mut replacement = VersionReplacement::staged(target.clone(), staging.clone());
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join("run"), "new").unwrap();
        std::fs::write(staging.join(MARKER), "1.0.0").unwrap();
        replacement.replace().await.unwrap();
        assert_eq!(std::fs::read_to_string(target.join("run")).unwrap(), "new");
        assert!(replacement.moved_aside.is_some(), "the original stays aside until the record commits");

        let blocked_record_tmp = dir.join(format!(".agent.json.{}", std::process::id()));
        std::fs::create_dir(&blocked_record_tmp).unwrap();
        let new = test_record("agent", "1.0.0", target.join("run"));
        assert!(write_record(&dir, &new).is_err());
        std::fs::remove_dir(&blocked_record_tmp).unwrap();
        drop(replacement);

        assert_old_version_was_restored(&target);
        let saved: Record = serde_json::from_slice(&std::fs::read(dir.join("agent.json")).unwrap()).unwrap();
        assert_eq!(saved, old);
        assert_eq!(backup_names(&dir), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_failed_staged_rename_restores_the_same_version() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("agent");
        let target = old_version(&dir);
        let staging = dir.join(".tmp-1.0.0-missing");
        let mut replacement = VersionReplacement::staged(target.clone(), staging);

        assert!(replacement.replace().await.is_err());
        drop(replacement);

        assert_old_version_was_restored(&target);
        assert_eq!(backup_names(&dir), Vec::<String>::new());
    }

    #[test]
    fn rollback_leaves_an_unrelated_recreated_target_and_the_backup_in_place() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("agent");
        let target = dir.join("1.0.0");
        let staging = dir.join(".tmp-1.0.0-test");
        let holder = dir.join(".backup-1.0.0-test");
        let contents = holder.join(BACKUP_CONTENTS);
        std::fs::create_dir_all(&contents).unwrap();
        std::fs::write(contents.join("run"), "old").unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("run"), "unrelated").unwrap();
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join("run"), "new").unwrap();
        let mut replacement = VersionReplacement {
            target: target.clone(),
            staging: staging.clone(),
            moved_aside: Some(MovedVersion {
                holder: holder.clone(),
                contents: contents.clone(),
            }),
            in_place: false,
            staged_in_target: false,
            committed: false,
        };

        replacement.rollback();

        assert_eq!(std::fs::read_to_string(target.join("run")).unwrap(), "unrelated");
        assert_eq!(std::fs::read_to_string(contents.join("run")).unwrap(), "old");
        assert!(!staging.exists());
        assert_eq!(backup_names(&dir), vec![holder.file_name().unwrap().to_string_lossy().to_string()]);
    }

    #[tokio::test]
    async fn a_committed_replacement_removes_only_its_own_backup() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("agent");
        let target = old_version(&dir);
        let earlier_backup = dir.join(".backup-earlier");
        std::fs::create_dir_all(&earlier_backup).unwrap();
        std::fs::write(earlier_backup.join("keep"), "keep").unwrap();
        let staging = dir.join(".tmp-1.0.0-test");
        let mut replacement = VersionReplacement::staged(target.clone(), staging.clone());
        std::fs::create_dir_all(&staging).unwrap();
        std::fs::write(staging.join("run"), "new").unwrap();
        replacement.replace().await.unwrap();
        let backup = replacement.moved_aside.as_ref().unwrap().holder.clone();
        assert!(backup.is_dir());

        replacement.commit();

        assert_eq!(std::fs::read_to_string(target.join("run")).unwrap(), "new");
        assert!(!backup.exists());
        assert!(earlier_backup.join("keep").is_file());
        assert_eq!(backup_names(&dir), vec![".backup-earlier".to_string()]);
    }

    #[test]
    fn a_version_a_chat_runs_from_is_kept() {
        let dir = std::path::Path::new("/data/acp-registry/agent/1.0.0");
        let running = |line: &str| vec![line.to_owned()];
        assert!(version_in_use(dir, Some(&running("/data/acp-registry/agent/1.0.0/bin/agent --acp"))));
        assert!(!version_in_use(dir, Some(&running("/data/acp-registry/agent/2.0.0/bin/agent --acp"))));
        assert!(!version_in_use(dir, Some(&[])));
        assert!(version_in_use(dir, None));
    }

    #[test]
    fn the_index_keeps_every_entry_that_holds_up() {
        let entries = parse_index(&serde_json::to_vec(&index()).unwrap()).unwrap();
        let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["gemini", "goose", "fast-agent", "env-path", "env-node", "env-zeron"]);
        assert_eq!(entries[0].name, "Gemini CLI");
        let npx = entries[3].distribution.npx.as_ref().unwrap();
        assert_eq!(npx.env.keys().collect::<Vec<_>>(), ["KEPT"]);
        assert!(entries[4].distribution.uvx.as_ref().unwrap().env.is_empty());
        assert!(entries[5].distribution.binary["linux-x86_64"].env.is_empty());
        assert!(parse_index(b"{\"agents\": 3}").is_err());
        assert!(parse_index(&vec![b' '; MAX_INDEX_BYTES + 1]).is_err());
    }

    #[test]
    fn own_names_are_trimmed_and_checked_the_same_way_for_adding_and_renaming() {
        assert_eq!(
            checked_own_name("  Halcyon agent  ").unwrap(),
            ("Halcyon agent".to_string(), "own.halcyon-agent".to_string())
        );
        assert_eq!(checked_own_name("   ").unwrap_err(), OwnNameError::Empty);
        assert_eq!(
            checked_own_name(&"x".repeat(MAX_NAME_BYTES + 1)).unwrap_err(),
            OwnNameError::TooLong
        );
        assert_eq!(checked_own_name("Halcyon\nline").unwrap_err(), OwnNameError::Control);
        assert_eq!(
            checked_own_name("!!!").unwrap_err(),
            OwnNameError::NoLetterOrDigit
        );
    }

    #[test]
    fn display_fields_are_clamped_and_compat_limits_are_enforced_entry_by_entry() {
        let with = |id: &str, field: &str, value: serde_json::Value| {
            let mut agent = registry_agent_json(id);
            agent[field] = value;
            agent
        };
        let mut clamped = registry_agent_json("clamped-display");
        clamped["name"] = serde_json::json!("n".repeat(MAX_COMPAT_NAME_BYTES));
        clamped["description"] = serde_json::json!("d".repeat(MAX_COMPAT_DESCRIPTION_BYTES));
        clamped["authors"] = serde_json::json!(["a".repeat(MAX_COMPAT_AUTHOR_BYTES)]);
        clamped["license"] = serde_json::json!("l".repeat(MAX_COMPAT_LICENSE_BYTES));
        let entries = entries_in(vec![clamped.clone()]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name.len(), MAX_NAME_BYTES);
        assert_eq!(entries[0].description.len(), MAX_DESCRIPTION_BYTES);
        assert_eq!(entries[0].authors[0].len(), MAX_AUTHOR_BYTES);
        assert_eq!(entries[0].license.as_deref().map(str::len), Some(MAX_LICENSE_BYTES));
        let mut unicode = "n".repeat(MAX_NAME_BYTES - 1);
        unicode.push('é');
        truncate_to_bytes(&mut unicode, MAX_NAME_BYTES);
        assert_eq!(unicode, "n".repeat(MAX_NAME_BYTES - 1));
        assert_ids(
            vec![
                clamped,
                with("long-name", "name", serde_json::json!("n".repeat(MAX_COMPAT_NAME_BYTES + 1))),
                with(
                    "long-description",
                    "description",
                    serde_json::json!("d".repeat(MAX_COMPAT_DESCRIPTION_BYTES + 1)),
                ),
                with("many-authors", "authors", serde_json::json!(vec!["a"; MAX_AUTHORS + 1])),
                with(
                    "long-author",
                    "authors",
                    serde_json::json!(["a".repeat(MAX_COMPAT_AUTHOR_BYTES + 1)]),
                ),
                with(
                    "long-license",
                    "license",
                    serde_json::json!("l".repeat(MAX_COMPAT_LICENSE_BYTES + 1)),
                ),
                registry_agent_json("limits-tail"),
            ],
            &["clamped-display", "limits-tail"],
        );
    }

    #[test]
    fn dotted_ids_are_accepted_but_own_ids_stay_reserved() {
        assert_ids(
            vec![
                registry_agent_json("team.agent"),
                registry_agent_json("own.team"),
                registry_agent_json("plain"),
            ],
            &["team.agent", "plain"],
        );
    }

    #[test]
    fn versions_are_safe_directory_components() {
        let too_long = "1".repeat(65);
        for version in [".", "..", "", "1 2", "1/2", too_long.as_str()] {
            let mut agent = registry_agent_json("bad-version");
            agent["version"] = serde_json::json!(version);
            assert_ids(vec![agent], &[]);
        }
        let longest = "1".repeat(64);
        for version in ["1", "1.2.3+build.4", "v2", longest.as_str()] {
            let mut agent = registry_agent_json("good-version");
            agent["version"] = serde_json::json!(version);
            assert_ids(vec![agent], &["good-version"]);
        }
    }

    #[test]
    fn registry_urls_commands_and_package_specs_are_bounded() {
        let long_url = |len: usize| {
            let prefix = "https://example.com/";
            format!("{}{}", prefix, "u".repeat(len - prefix.len()))
        };
        let long_package = |len: usize| {
            let prefix = "a@1.0.0+";
            format!("{}{}", prefix, "b".repeat(len - prefix.len()))
        };
        let binary_agent = |id: &str, archive: String, cmd: String| {
            let mut agent = registry_agent_json(id);
            agent["distribution"] = serde_json::json!({
                "binary": { "linux-x86_64": { "archive": archive, "cmd": cmd } }
            });
            agent
        };
        let mut metadata = registry_agent_json("bounded-metadata");
        metadata["repository"] = serde_json::json!(long_url(MAX_URL_BYTES));
        let mut package = registry_agent_json("bounded-package");
        package["distribution"] = serde_json::json!({
            "npx": { "package": long_package(MAX_PACKAGE_BYTES) }
        });
        let mut bad_metadata = registry_agent_json("long-metadata-url");
        bad_metadata["website"] = serde_json::json!(long_url(MAX_URL_BYTES + 1));
        let mut bad_package = registry_agent_json("long-package");
        bad_package["distribution"] = serde_json::json!({
            "npx": { "package": long_package(MAX_PACKAGE_BYTES + 1) }
        });
        assert!(safe_url(&long_url(MAX_URL_BYTES)));
        assert!(!safe_url(&long_url(MAX_URL_BYTES + 1)));
        assert_ids(
            vec![
                metadata,
                binary_agent(
                    "bounded-binary",
                    long_url(MAX_URL_BYTES),
                    "c".repeat(MAX_COMMAND_BYTES),
                ),
                package,
                bad_metadata,
                binary_agent(
                    "long-archive",
                    long_url(MAX_URL_BYTES + 1),
                    "./agent".into(),
                ),
                binary_agent(
                    "long-command",
                    "https://example.com/agent.tar.gz".into(),
                    "c".repeat(MAX_COMMAND_BYTES + 1),
                ),
                bad_package,
                registry_agent_json("bounded-tail"),
            ],
            &["bounded-metadata", "bounded-binary", "bounded-package", "bounded-tail"],
        );
    }

    #[test]
    fn builds_for_platforms_zeron_does_not_know_are_ignored() {
        let index = serde_json::json!({ "agents": [
            { "id": "kilo", "name": "Kilo", "version": "1.0.0", "distribution": { "binary": {
                "darwin-aarch64": { "archive": "https://github.com/k/kilo.tar.gz", "cmd": "./kilo" },
                "linux-x86_64-musl": { "archive": "https://github.com/k/kilo-musl.tar.gz", "cmd": "./kilo" },
                "freebsd-x86_64": { "archive": "not a url" }
            } } },
            { "id": "musl-only", "name": "x", "version": "1", "distribution": { "binary": {
                "linux-x86_64-musl": { "archive": "https://x.dev/a.tar.gz", "cmd": "./a" }
            } } },
            { "id": "musl-and-npm", "name": "x", "version": "1", "distribution": {
                "binary": { "linux-x86_64-musl": { "archive": "https://x.dev/a.tar.gz", "cmd": "./a" } },
                "npx": { "package": "a@1.0.0" }
            } }
        ] });
        let entries = parse_index(&serde_json::to_vec(&index).unwrap()).unwrap();
        let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["kilo", "musl-only", "musl-and-npm"]);
        let entry = |id: &str| entries.iter().find(|e| e.id == id).unwrap();
        let kilo = entry("kilo");
        assert_eq!(
            kilo.distribution.binary.keys().collect::<Vec<_>>(),
            ["darwin-aarch64", "linux-x86_64-musl"]
        );
        assert!(matches!(choose_for(kilo, Some("darwin-aarch64")), Some(Choice::Binary(_))));
        assert_eq!(choose_for(kilo, Some("linux-x86_64")), None);
        assert!(matches!(
            choose_for(kilo, Some("linux-x86_64-musl")),
            Some(Choice::Binary(t)) if t.archive.ends_with("-musl.tar.gz")
        ));
        assert_eq!(choose_for(entry("musl-only"), Some("linux-x86_64")), None);
        assert!(matches!(
            choose_for(entry("musl-only"), Some("linux-x86_64-musl")),
            Some(Choice::Binary(_))
        ));
        assert!(matches!(
            choose_for(entry("musl-and-npm"), Some("linux-x86_64")),
            Some(Choice::Npx(_))
        ));
    }

    #[test]
    fn a_device_takes_its_own_build_first_then_npm_then_uv() {
        let entries = parse_index(&serde_json::to_vec(&index()).unwrap()).unwrap();
        let goose = &entries[1];
        assert!(matches!(choose_for(goose, Some("darwin-aarch64")), Some(Choice::Binary(t)) if t.sha256.is_some()));
        assert!(matches!(choose_for(goose, Some("windows-aarch64")), Some(Choice::Binary(t)) if t.archive.ends_with(".zip")));
        assert_eq!(choose_for(goose, Some("linux-aarch64")), None);
        assert!(matches!(choose_for(&entries[0], Some("linux-aarch64")), Some(Choice::Npx(_))));
        assert!(matches!(choose_for(&entries[2], None), Some(Choice::Uvx(p)) if p.env["FAST_AGENT_MODEL"] == "codexplan"));
    }

    #[test]
    fn linux_libc_detection_prefers_the_runtime_host() {
        assert_eq!(
            linux_libc_from_ldd_output(b"ldd (GNU libc) 2.35\n", b""),
            Some(LinuxLibc::Gnu)
        );
        assert_eq!(
            linux_libc_from_ldd_output(b"", b"musl libc (x86_64)\nVersion 1.2.4\n"),
            Some(LinuxLibc::Musl)
        );
        assert_eq!(
            linux_libc_from_ldd_output(b"ldd (GNU libc) 2.35\nmusl libc is also installed\n", b""),
            Some(LinuxLibc::Gnu)
        );
        assert_eq!(linux_libc_from_ldd_output(b"ldd: unrecognized output", b""), None);
        assert_eq!(host_linux_libc_from(Some(LinuxLibc::Gnu), LinuxLibc::Musl), LinuxLibc::Gnu);
        assert_eq!(host_linux_libc_from(Some(LinuxLibc::Musl), LinuxLibc::Gnu), LinuxLibc::Musl);
        assert_eq!(host_linux_libc_from(None, LinuxLibc::Musl), LinuxLibc::Musl);
    }

    #[test]
    fn platform_targets_are_musl_aware() {
        assert_eq!(
            platform_target("linux", "x86_64", LinuxLibc::Musl),
            Some("linux-x86_64-musl")
        );
        assert_eq!(
            platform_target("linux", "aarch64", LinuxLibc::Musl),
            Some("linux-aarch64-musl")
        );
        assert_eq!(platform_target("linux", "x86_64", LinuxLibc::Gnu), Some("linux-x86_64"));
        assert_eq!(platform_target("macos", "aarch64", LinuxLibc::Musl), Some("darwin-aarch64"));
        assert_eq!(platform_target("windows", "aarch64", LinuxLibc::Gnu), Some("windows-aarch64"));
        assert_eq!(platform_target("freebsd", "x86_64", LinuxLibc::Gnu), None);
        assert_eq!(platform_target("linux", "arm", LinuxLibc::Musl), None);
    }

    #[test]
    fn musl_hosts_never_take_glibc_without_an_explicit_override() {
        assert_eq!(
            target_candidates(Some("linux-x86_64-musl"), false).collect::<Vec<_>>(),
            ["linux-x86_64-musl"]
        );
        assert_eq!(
            target_candidates(Some("linux-x86_64-musl"), true).collect::<Vec<_>>(),
            ["linux-x86_64-musl", "linux-x86_64"]
        );
        let gnu = serde_json::json!({ "archive": "https://x.dev/agent-gnu.tar.gz", "cmd": "./agent" });
        let musl = serde_json::json!({ "archive": "https://x.dev/agent-musl.tar.gz", "cmd": "./agent" });
        let index = serde_json::json!({ "agents": [
            { "id": "both-libcs", "name": "x", "version": "1", "distribution": { "binary": {
                "linux-x86_64": gnu.clone(),
                "linux-x86_64-musl": musl
            } } },
            { "id": "glibc-only", "name": "x", "version": "1", "distribution": { "binary": {
                "linux-x86_64": gnu.clone()
            } } },
            { "id": "glibc-and-npm", "name": "x", "version": "1", "distribution": {
                "binary": { "linux-x86_64": gnu },
                "npx": { "package": "agent@1.0.0" }
            } }
        ] });
        let entries = parse_index(&serde_json::to_vec(&index).unwrap()).unwrap();
        let entry = |id: &str| entries.iter().find(|e| e.id == id).unwrap();
        let both = entry("both-libcs");
        assert!(matches!(
            choose_for(both, Some("linux-x86_64-musl")),
            Some(Choice::Binary(t)) if t.archive.ends_with("-musl.tar.gz")
        ));
        assert!(matches!(
            choose_for_with_override(both, Some("linux-x86_64-musl"), true),
            Some(Choice::Binary(t)) if t.archive.ends_with("-musl.tar.gz")
        ));
        assert!(matches!(
            choose_for(both, Some("linux-x86_64")),
            Some(Choice::Binary(t)) if t.archive.ends_with("-gnu.tar.gz")
        ));
        assert_eq!(choose_for(entry("glibc-only"), Some("linux-x86_64-musl")), None);
        assert!(matches!(
            choose_for(entry("glibc-and-npm"), Some("linux-x86_64-musl")),
            Some(Choice::Npx(_))
        ));
        assert!(matches!(
            choose_for_with_override(entry("glibc-and-npm"), Some("linux-x86_64-musl"), true),
            Some(Choice::Binary(t)) if t.archive.ends_with("-gnu.tar.gz")
        ));
    }

    #[test]
    fn windows_arm64_prefers_native_then_the_x64_fallback() {
        assert_eq!(
            target_candidates(Some("windows-aarch64"), false).collect::<Vec<_>>(),
            ["windows-aarch64", "windows-x86_64"]
        );
        let index = serde_json::json!({ "agents": [
            { "id": "windows-agent", "name": "x", "version": "1", "distribution": { "binary": {
                "windows-aarch64": { "archive": "https://x.dev/agent-arm.zip", "cmd": "./agent.exe" },
                "windows-x86_64": { "archive": "https://x.dev/agent-x64.zip", "cmd": "./agent.exe" }
            } } }
        ] });
        let entries = parse_index(&serde_json::to_vec(&index).unwrap()).unwrap();
        assert!(matches!(
            choose_for(&entries[0], Some("windows-aarch64")),
            Some(Choice::Binary(t)) if t.archive.ends_with("-arm.zip")
        ));
    }

    #[test]
    fn pins_are_exact_versions() {
        assert_eq!(npm_pin("@google/gemini-cli@0.66.0"), Some(("@google/gemini-cli", "0.66.0")));
        assert_eq!(npm_pin("cline@3.0.74"), Some(("cline", "3.0.74")));
        assert_eq!(npm_pin("cline@^3"), None);
        assert_eq!(npm_pin("cline"), None);
        assert_eq!(npm_pin("../x@1.0.0"), None);
        assert_eq!(uv_pin("fast-agent-acp==0.10.1"), Some(("fast-agent-acp", "0.10.1")));
        assert_eq!(uv_pin("fast-agent-acp>=0.10"), None);
        assert_eq!(uv_pin("minion-code@0.1.44"), Some(("minion-code", "0.1.44")));
    }

    #[test]
    fn environments_and_commands_read_as_a_shell_would() {
        let env = parse_env("# keys\nOPENAI_API_KEY=sk-1\nexport MODEL=\"gpt 5\"\n\n").unwrap();
        assert_eq!(env["OPENAI_API_KEY"], "sk-1");
        assert_eq!(env["MODEL"], "gpt 5");
        assert!(parse_env("not a pair").is_err());
        assert!(parse_env("1X=y").is_err());
        assert_eq!(env_text(&AgentLaunch { env, ..Default::default() }, true), "MODEL=gpt 5\nOPENAI_API_KEY=sk-1\n");
        assert_eq!(split_command("~/bin/agent --acp 'a b' c\\ d").unwrap(), ["~/bin/agent", "--acp", "a b", "c d"]);
        assert!(split_command("agent | tee").is_err());
        assert!(split_command("agent 'open").is_err());
        assert_eq!(own_id("Halcyon agent").as_deref(), Some("own.halcyon-agent"));
        assert_eq!(own_id("  ").as_deref(), None);
    }

    #[test]
    fn windows_double_quotes_follow_the_backslash_rule() {
        for slashes in 0..=4 {
            let text = format!("--x \"a{}\" z", "\\".repeat(slashes));
            for mode in [SplitMode::Unix, SplitMode::Windows] {
                let split = split_command_with_mode(&text, mode);
                if slashes % 2 == 0 {
                    assert_eq!(
                        split,
                        Ok(vec![
                            "--x".to_owned(),
                            format!("a{}", "\\".repeat(slashes / 2)),
                            "z".to_owned()
                        ]),
                        "{mode:?} {text:?}"
                    );
                } else {
                    assert_eq!(
                        split,
                        Err("a quote isn't closed".to_owned()),
                        "{mode:?} {text:?}"
                    );
                }
            }
        }
        for slashes in [1, 3] {
            let text = format!("--x \"a{}\"b\"", "\\".repeat(slashes));
            for mode in [SplitMode::Unix, SplitMode::Windows] {
                assert_eq!(
                    split_command_with_mode(&text, mode),
                    Ok(vec![
                        "--x".to_owned(),
                        format!("a{}\"b", "\\".repeat(slashes / 2))
                    ]),
                    "{mode:?} {text:?}"
                );
            }
        }
        assert_eq!(
            split_command_with_mode("--add-dir \"C:\\My Dir\\\\\"", SplitMode::Windows).unwrap(),
            ["--add-dir", "C:\\My Dir\\"]
        );
    }

    #[test]
    fn built_in_agents_are_known_by_their_registry_ids() {
        assert_eq!(built_in("claude-acp"), Some("claude-code"));
        assert_eq!(built_in("grok-build"), Some("grok"));
        assert_eq!(built_in("gemini"), None);
        assert_eq!(built_in("muse-code"), Some("muse"));
        assert_eq!(built_in("opencode-v2"), Some("opencode"));
    }

    #[test]
    fn the_index_keeps_registry_copies_of_built_ins_for_earlier_installs() {
        let package = |name: &str| serde_json::json!({ "npx": { "package": format!("{name}@1.0.0") } });
        let index = serde_json::json!({ "agents": [
            { "id": "claude-acp", "name": "Claude", "version": "1", "distribution": package("claude") },
            { "id": "muse-code", "name": "Muse", "version": "1", "distribution": package("muse") },
            { "id": "opencode-v2", "name": "OpenCode", "version": "1", "distribution": {
                "binary": {
                    "linux-x86_64-musl": { "archive": "https://x.dev/o.tar.gz", "cmd": "./opencode" },
                    "darwin-aarch64": { "archive": "https://x.dev/o.tar.gz", "cmd": "./opencode" }
                }
            } },
            { "id": "gemini", "name": "Gemini", "version": "1", "distribution": package("gemini") }
        ] });
        let entries = parse_index(&serde_json::to_vec(&index).unwrap()).unwrap();
        let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["claude-acp", "muse-code", "opencode-v2", "gemini"]);
    }

    #[test]
    fn icons_draw_and_do_nothing_else() {
        assert!(clean_svg("<svg viewBox=\"0 0 16 16\"><path fill=\"currentColor\" d=\"M0 0h16v16z\"/></svg>").is_some());
        assert!(clean_svg("<svg><script>alert(1)</script></svg>").is_none());
        assert!(clean_svg("<svg onload=\"x()\"></svg>").is_none());
        assert!(clean_svg("<svg><image href=\"http://x\"/></svg>").is_none());
        assert!(clean_svg("<svg> one two </svg>").is_some());
        assert!(clean_svg("not svg").is_none());
    }

    #[tokio::test]
    async fn icons_come_only_from_the_registrys_cdn_and_small() {
        if std::env::var("ZERON_ACP_REGISTRY_LOOPBACK").is_err() {
            assert!(fetch_icon("https://example.com/gemini.svg").await.is_none());
            assert!(fetch_icon("http://cdn.agentclientprotocol.com/registry/v1/latest/gemini.svg").await.is_none());
            assert!(fetch_icon("https://cdn.agentclientprotocol.com.example.com/gemini.svg").await.is_none());
        }
        let big = format!("<svg>{}</svg>", " ".repeat(MAX_ICON_BYTES));
        assert!(clean_svg(&big).is_none());
    }

    #[test]
    fn tar_archives_unpack_inside_and_refuse_links() {
        let dir = tempfile::tempdir().unwrap();
        let mut built = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(4);
        header.set_mode(0o755);
        header.set_cksum();
        built.append_data(&mut header, "pkg/agent", &b"#!/x"[..]).unwrap();
        let bytes = built.into_inner().unwrap();
        extract_tar(&bytes[..], dir.path()).unwrap();
        assert!(dir.path().join("pkg/agent").is_file());

        let mut linked = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_cksum();
        linked.append_link(&mut header, "evil", "/etc/passwd").unwrap();
        let bytes = linked.into_inner().unwrap();
        assert!(extract_tar(&bytes[..], dir.path()).is_err());
        assert!(enclosed(dir.path(), Path::new("../x")).is_err());
        assert!(enclosed(dir.path(), Path::new("/etc/x")).is_err());
        assert_eq!(relative_cmd("./goose-package\\goose.exe"), Some(PathBuf::from("goose-package/goose.exe")));
        assert_eq!(relative_cmd("../sh"), None);
        assert_eq!(relative_cmd("C:/x"), None);
    }
}
