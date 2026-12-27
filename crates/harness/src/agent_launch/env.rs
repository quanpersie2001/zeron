use zeron_proto::HarnessId;
use zeron_proto::providers::{CloudDelivery, api_key_options, cloud_credentials};

use super::LaunchError;
use crate::process::owned::INHERITED_SESSION_MARKERS;

/// Variables Zeron must own, for every agent: where programs and accounts are
/// found, and how Zeron talks to what it starts. `ZERON_*`, `GIT_CONFIG_*`,
/// `*_EXECUTABLE` and the inherited session markers are refused too.
const RESERVED: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_FORWARD_SUBAGENT_TEXT",
    "CLAUDE_CODE_DISABLE_TERMINAL_TITLE",
    "CLAUDE_CODE_DISABLE_1M_CONTEXT",
    "CLAUDE_CODE_AUTO_COMPACT_WINDOW",
    "ENABLE_CLAUDEAI_MCP_SERVERS",
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    "CODEX_HOME",
    "NODE_OPTIONS",
    "NODE_PATH",
];

/// Reserved names Zeron never sets for a registry or own agent, so the user may:
/// e.g. a Codex adapter with a home of its own. An agent's published entry can't.
const REGISTRY_USER_MAY_SET: &[&str] = &["CLAUDE_CONFIG_DIR", "CODEX_HOME", "NODE_OPTIONS"];

pub fn check_registry_env_name(name: &str) -> Result<(), LaunchError> {
    if REGISTRY_USER_MAY_SET.contains(&name.to_ascii_uppercase().as_str()) {
        return Ok(());
    }
    check_common_env_name(name)
}

/// Variables Zeron sets itself, or keeps the agent's sign-in under, for one
/// agent. Another agent may use them, e.g. to get its own home folder.
fn own_names(id: HarnessId) -> &'static [&'static str] {
    match id {
        HarnessId::Pi | HarnessId::Omp => &["PI_CODING_AGENT_DIR", "PI_CODING_AGENT_SESSION_DIR"],
        HarnessId::Hermes => &["HERMES_HOME", "HERMES_SHARED_AUTH_DIR"],
        HarnessId::Grok => &["GROK_HOME", "BROWSER"],
        // Accounts reads and writes Devin's login where Zeron's own environment points.
        HarnessId::Devin if cfg!(windows) => &["XDG_DATA_HOME", "APPDATA"],
        HarnessId::Devin => &["XDG_DATA_HOME"],
        HarnessId::Muse => &[
            "XDG_CONFIG_HOME",
            "MUSE_AUTH_PATH",
            "MUSE_NO_AUTO_UPDATE",
            "TBH_CREDENTIAL_BACKEND",
        ],
        HarnessId::Opencode => &[
            "XDG_DATA_HOME",
            "OPENCODE_CONFIG_CONTENT",
            "OPENCODE_PERMISSION",
            "OPENCODE_PASSWORD",
            "OPENCODE_SERVER_PASSWORD",
            "OPENCODE_SERVER_USERNAME",
            "OPENCODE_CLIENT",
        ],
        HarnessId::Antigravity => &[
            "GEMINI_HOME",
            "AGY_CLI_DISABLE_AUTO_UPDATE",
            "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
            "AGY_ACP_FORCE_FILE_STORAGE",
            "AGY_ACP_CCPA_BASE_URL",
            "CLOUD_CODE_URL",
            "ANTIGRAVITY_HARNESS_PATH",
            "SSH_CONNECTION",
            "BROWSER",
            "PYTHONUNBUFFERED",
            "TEMP",
            "TMP",
            "TMPDIR",
        ],
        _ => &[],
    }
}

/// Sign-in variables would override the account chosen in Accounts.
fn sign_in_names(id: HarnessId) -> &'static [&'static str] {
    match id {
        HarnessId::ClaudeCode => &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "CLAUDE_CODE_OAUTH_TOKEN",
        ],
        HarnessId::Codex => &["OPENAI_API_KEY", "CODEX_API_KEY"],
        HarnessId::Opencode => &["OPENCODE_AUTH_CONTENT"],
        HarnessId::Muse => &["META_API_KEY"],
        _ => &[],
    }
}

pub fn name_for_error(name: &str) -> String {
    let name = name.split_once('=').map_or(name, |(before, _)| before);
    name.chars().take(40).collect()
}

pub fn check_env_name(id: HarnessId, name: &str) -> Result<(), LaunchError> {
    let upper = name.to_ascii_uppercase();
    if super::config_dir_variable(id) == Some(upper.as_str()) {
        return Err(LaunchError::about("use_config_dir", name));
    }
    match id {
        HarnessId::Registry(_) => check_registry_env_name(name)?,
        _ => check_common_env_name(name)?,
    }
    if own_names(id).contains(&upper.as_str()) {
        return Err(LaunchError::about("reserved_name", name));
    }
    if sign_in_names(id).contains(&upper.as_str()) || delivered_by_accounts(id, &upper) {
        return Err(LaunchError::about("use_accounts", name));
    }
    if id == HarnessId::Cursor && upper == "CURSOR_API_KEY" {
        return Err(LaunchError::about("use_sign_in", name));
    }
    Ok(())
}

fn delivered_by_accounts(id: HarnessId, upper: &str) -> bool {
    if !matches!(
        id,
        HarnessId::Fx
            | HarnessId::Hermes
            | HarnessId::Devin
            | HarnessId::Grok
            | HarnessId::Muse
            | HarnessId::Cursor
            | HarnessId::Antigravity
    ) {
        return false;
    }
    let options = api_key_options(id);
    cloud_credentials(id)
        .iter()
        .filter(|credential| {
            options
                .iter()
                .any(|option| option.provider == credential.group)
        })
        .any(|credential| match credential.delivery {
            CloudDelivery::Env(names) => names.contains(&upper),
            _ => false,
        })
}

pub fn check_common_env_name(name: &str) -> Result<(), LaunchError> {
    let valid = !name.is_empty()
        && name.len() <= 128
        && name.bytes().enumerate().all(|(index, byte)| {
            byte.is_ascii_uppercase()
                || byte.is_ascii_lowercase()
                || byte == b'_'
                || (index > 0 && byte.is_ascii_digit())
        });
    if !valid {
        return Err(LaunchError::about("bad_name", name_for_error(name)));
    }

    let upper = name.to_ascii_uppercase();
    let reserved = upper.starts_with("ZERON_")
        || upper.starts_with("GIT_CONFIG_")
        || upper.ends_with("_EXECUTABLE")
        || RESERVED.contains(&upper.as_str())
        || INHERITED_SESSION_MARKERS.contains(&upper.as_str());
    if reserved {
        return Err(LaunchError::about("reserved_name", name));
    }
    Ok(())
}

pub fn check_env_value(value: &str) -> Result<(), LaunchError> {
    if super::has_bad_control(value) || value.len() > 8192 {
        return Err(LaunchError::new("bad_value"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rejected_in_both_cases(id: HarnessId, names: &[&str], code: &'static str) {
        for name in names {
            for variant in [name.to_string(), name.to_ascii_lowercase()] {
                assert_eq!(
                    check_env_name(id, &variant),
                    Err(LaunchError::about(code, &variant)),
                    "{variant}"
                );
            }
        }
    }

    #[test]
    fn rejects_malformed_names_at_the_boundaries() {
        for name in ["1VALID", "HAS-DASH", "", "NON_ASCII_É"] {
            assert_eq!(
                check_env_name(HarnessId::ClaudeCode, name),
                Err(LaunchError::about("bad_name", name)),
                "{name}"
            );
        }
        let longest = "A".repeat(128);
        assert_eq!(check_env_name(HarnessId::ClaudeCode, &longest), Ok(()));
        let too_long = "A".repeat(129);
        assert_eq!(
            check_env_name(HarnessId::ClaudeCode, &too_long),
            Err(LaunchError::about("bad_name", "A".repeat(40)))
        );
    }

    #[test]
    fn a_pasted_assignment_is_cut_before_the_secret_and_invalid_names_are_shortened() {
        let pasted = "TOKEN=sk-abc-secret";
        let error = check_env_name(HarnessId::ClaudeCode, pasted).unwrap_err();
        assert_eq!(error, LaunchError::about("bad_name", "TOKEN"));
        let debug = format!("{error:?}");
        assert!(!debug.contains("sk-abc-secret"), "{debug}");

        for (name, expected) in [
            ("=sk-abc-secret", ""),
            ("TOKEN=sk-abc=more", "TOKEN"),
            (
                "AN_OVER_LONG_OTHERWISE_VALID_PREFIX_THAT_KEEPS_GOING=sk-abc",
                "AN_OVER_LONG_OTHERWISE_VALID_PREFIX_THAT",
            ),
        ] {
            assert_eq!(
                check_env_name(HarnessId::ClaudeCode, name),
                Err(LaunchError::about("bad_name", expected)),
                "{name}"
            );
        }

        let invalid = format!("{}!{}", "A".repeat(39), "Z".repeat(80));
        let expected = format!("{}!", "A".repeat(39));
        assert_eq!(
            check_env_name(HarnessId::ClaudeCode, &invalid),
            Err(LaunchError::about("bad_name", expected))
        );
    }

    #[test]
    fn rejects_reserved_names_in_either_case_for_every_agent() {
        for id in HarnessId::ALL {
            let own = crate::agent_launch::config_dir_variable(id);
            let names: Vec<&str> = RESERVED
                .iter()
                .copied()
                .filter(|name| Some(*name) != own)
                .collect();
            assert_rejected_in_both_cases(id, &names, "reserved_name");
            assert_rejected_in_both_cases(id, &INHERITED_SESSION_MARKERS, "reserved_name");
            assert_rejected_in_both_cases(
                id,
                &["ZERON_TEST", "GIT_CONFIG_COUNT", "ANY_EXECUTABLE"],
                "reserved_name",
            );
        }
    }

    #[test]
    fn home_variables_are_refused_only_for_the_agent_zeron_sets_them_for() {
        use HarnessId::*;
        let owned: [(&str, &[HarnessId]); 11] = [
            ("XDG_CONFIG_HOME", &[Muse]),
            ("XDG_DATA_HOME", &[Opencode, Devin]),
            ("BROWSER", &[Grok, Antigravity]),
            ("SSH_CONNECTION", &[Antigravity]),
            ("GROK_HOME", &[Grok]),
            ("HERMES_HOME", &[Hermes]),
            ("PI_CODING_AGENT_DIR", &[Pi, Omp]),
            ("TEMP", &[Antigravity]),
            ("TMP", &[Antigravity]),
            ("TMPDIR", &[Antigravity]),
            ("PYTHONUNBUFFERED", &[Antigravity]),
        ];
        let custom = Registry(zeron_proto::RegistryAgent::new("home-names").unwrap());
        for (name, owners) in owned {
            for id in HarnessId::ALL.into_iter().chain([custom]) {
                if owners.contains(&id) {
                    let code = match crate::agent_launch::config_dir_variable(id) == Some(name) {
                        true => "use_config_dir",
                        false => "reserved_name",
                    };
                    assert_rejected_in_both_cases(id, &[name], code);
                } else {
                    assert_eq!(check_env_name(id, name), Ok(()), "{id:?} {name}");
                }
            }
            assert_eq!(check_common_env_name(name), Ok(()), "{name}");
        }
    }

    #[test]
    fn registry_and_own_agents_may_set_their_own_home_folders() {
        let custom = HarnessId::Registry(zeron_proto::RegistryAgent::new("own.codex-acp").unwrap());
        for name in ["CODEX_HOME", "CLAUDE_CONFIG_DIR", "node_options"] {
            assert_eq!(check_env_name(custom, name), Ok(()), "{name}");
            assert!(check_env_name(HarnessId::Pi, name).is_err(), "{name}");
            assert!(check_common_env_name(name).is_err(), "published entries: {name}");
            assert!(crate::acp_registry::check_user_key(name, "value").is_ok(), "{name}");
        }
        assert!(check_env_name(custom, "PATH").is_err());
    }

    #[test]
    fn config_dir_names_point_to_the_config_dir_field() {
        assert_rejected_in_both_cases(
            HarnessId::ClaudeCode,
            &["CLAUDE_CONFIG_DIR"],
            "use_config_dir",
        );
        assert_rejected_in_both_cases(HarnessId::Codex, &["CODEX_HOME"], "use_config_dir");
        assert_rejected_in_both_cases(HarnessId::ClaudeCode, &["CODEX_HOME"], "reserved_name");
        assert_rejected_in_both_cases(HarnessId::Codex, &["CLAUDE_CONFIG_DIR"], "reserved_name");
    }

    #[test]
    fn allows_look_alike_names() {
        for name in [
            "PATHEXT",
            "HOMEPAGE",
            "ANTHROPIC_DEFAULT_OPUS_MODEL",
            "MY_ZERON_X",
            "_PRIVATE",
        ] {
            assert_eq!(check_env_name(HarnessId::ClaudeCode, name), Ok(()), "{name}");
        }
    }

    #[test]
    fn rejects_agent_sign_in_names_in_either_case() {
        assert_rejected_in_both_cases(
            HarnessId::ClaudeCode,
            &[
                "ANTHROPIC_API_KEY",
                "ANTHROPIC_AUTH_TOKEN",
                "ANTHROPIC_BASE_URL",
                "CLAUDE_CODE_OAUTH_TOKEN",
            ],
            "use_accounts",
        );
        assert_rejected_in_both_cases(
            HarnessId::Codex,
            &["OPENAI_API_KEY", "CODEX_API_KEY"],
            "use_accounts",
        );
        assert_rejected_in_both_cases(HarnessId::Cursor, &["CURSOR_API_KEY"], "use_sign_in");
        assert_rejected_in_both_cases(
            HarnessId::Opencode,
            &["OPENCODE_AUTH_CONTENT"],
            "use_accounts",
        );
        assert_eq!(
            check_env_name(HarnessId::Pi, "OPENAI_API_KEY"),
            Ok(())
        );
        assert_eq!(check_env_name(HarnessId::Pi, "CURSOR_API_KEY"), Ok(()));
        assert_eq!(check_env_name(HarnessId::Pi, "OPENCODE_AUTH_CONTENT"), Ok(()));
        assert_eq!(
            check_env_name(HarnessId::Codex, "OPENAI_API_KEY"),
            Err(LaunchError::about("use_accounts", "OPENAI_API_KEY"))
        );
    }

    #[test]
    fn names_accounts_deliver_are_refused_only_for_that_agent() {
        let delivered: [(HarnessId, &[&str]); 8] = [
            (HarnessId::Fx, &[]),
            (
                HarnessId::Hermes,
                &[
                    "ANTHROPIC_API_KEY",
                    "OPENAI_API_KEY",
                    "OPENROUTER_API_KEY",
                    "GEMINI_API_KEY",
                    "GOOGLE_API_KEY",
                    "XAI_API_KEY",
                    "DEEPSEEK_API_KEY",
                ],
            ),
            (HarnessId::Devin, &[]),
            (HarnessId::Grok, &[]),
            (HarnessId::Muse, &[]),
            (HarnessId::Cursor, &[]),
            (HarnessId::Antigravity, &[]),
            (HarnessId::Opencode, &[]),
        ];
        let every_name = [
            "AI_GATEWAY_API_KEY",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "OPENROUTER_API_KEY",
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "GOOGLE_GENERATIVE_AI_API_KEY",
            "XAI_API_KEY",
            "DEEPSEEK_API_KEY",
        ];
        for (id, names) in delivered {
            assert_rejected_in_both_cases(id, names, "use_accounts");
            for name in every_name.iter().filter(|name| !names.contains(name)) {
                assert_eq!(check_env_name(id, name), Ok(()), "{id:?} {name}");
            }
        }
        assert_rejected_in_both_cases(HarnessId::Muse, &["META_API_KEY"], "use_accounts");
        for name in ["XAI_API_KEY", "META_API_KEY", "AI_GATEWAY_API_KEY"] {
            assert_eq!(check_env_name(HarnessId::Pi, name), Ok(()), "{name}");
        }
    }

    #[test]
    fn checks_values_at_the_limit_without_echoing_them() {
        assert_eq!(check_env_value(""), Ok(()));
        assert_eq!(check_env_value(&"x".repeat(8192)), Ok(()));
        assert_eq!(
            check_env_value(&"x".repeat(8193)),
            Err(LaunchError::new("bad_value"))
        );

        let bad = "sensitive-value\0rest";
        let error = check_env_value(bad).unwrap_err();
        assert_eq!(error, LaunchError::new("bad_value"));
        let debug = format!("{error:?}");
        assert!(!debug.contains("sensitive-value"), "{debug}");
        assert!(!debug.contains("rest"), "{debug}");

        for value in ["a\u{7}b", "a\u{1b}b"] {
            assert_eq!(
                check_env_value(value),
                Err(LaunchError::new("bad_value")),
                "{value:?}"
            );
        }
        assert_eq!(check_env_value("a\tb\nc\rd"), Ok(()));
    }
}
