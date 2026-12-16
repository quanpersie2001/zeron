use zeron_proto::HarnessId;

use super::LaunchError;

const CLAUDE_CODE_RESERVED: &[&str] = &[
    "-p",
    "--print",
    "--input-format",
    "--output-format",
    "--verbose",
    "--include-partial-messages",
    "--replay-user-messages",
    "--thinking-display",
    "--include-hook-events",
    "--forward-subagent-text",
    "--prompt-suggestions",
    "--await-initialize",
    "--initialize-fields",
    "--managed-settings-in-initialize",
    "--permission-prompt-tool",
    "--permission-prompts",
    "--json-schema",
    "--permission-mode",
    "--dangerously-skip-permissions",
    "--allow-dangerously-skip-permissions",
    "--allowedTools",
    "--allowed-tools",
    "-r",
    "--resume",
    "-c",
    "--continue",
    "--fork-session",
    "--session-id",
    "--from-pr",
    "--remote",
    "--resume-session-at",
    "--resume-drops-turn",
    "--rewind-files",
    "--attach-serve",
    "--on-branch",
    "--await-claim",
    "--session-args-file",
    "--no-session-persistence",
    "--bg",
    "--background",
    "--cloud",
    "--environment",
    "--teleport",
    "--desktop",
    "--remote-control",
    "--rc",
    "--sdk-url",
    "--messaging-socket-path",
    "--init",
    "--init-only",
    "--maintenance",
    "--managed-settings",
    "--tmux",
    "-w",
    "--worktree",
    "--model",
    "--effort",
    "--settings",
    "--mcp-config",
    "--strict-mcp-config",
    "--system-prompt",
    "--system-prompt-file",
    "--append-system-prompt",
    "--append-system-prompt-file",
    "-h",
    "--help",
    "-v",
    "--version",
];

const CLAUDE_CODE_SHORT_VALUE_FLAGS: &[char] = &['d', 'n', 'r', 'w'];

const CODEX_RESERVED: &[&str] = &[
    "--listen",
    "--stdio",
    "--code-mode-host",
    "--print-startup-config",
    "-h",
    "--help",
    "-V",
    "--version",
];

const CODEX_VALUE_FLAGS: &[&str] = &[
    "-c",
    "--config",
    "--enable",
    "--disable",
    "--startup-client-info",
    "--cloud-skills-snapshot",
    "--code-mode-host",
    "--listen",
    "--ws-auth",
    "--ws-token-file",
    "--ws-token-sha256",
    "--ws-shared-secret-file",
    "--ws-issuer",
    "--ws-audience",
    "--ws-max-clock-skew-seconds",
];

const CODEX_CONFIG_KEYS: &[&str] = &["approval_policy", "sandbox_mode"];

const PI_RESERVED: &[&str] = &[
    "--mode",
    "-p",
    "--print",
    "-c",
    "--continue",
    "-r",
    "--resume",
    "--session",
    "--session-id",
    "--session-dir",
    "--fork",
    "--no-session",
    "--export",
    "--list-models",
    "--model",
    "--models",
    "--provider",
    "--thinking",
    "--api-key",
    "--agent-dir",
    "-h",
    "--help",
    "-v",
    "--version",
];

const DEVIN_RESERVED: &[&str] = &["--agent-type", "--model", "--cloud", "-h", "--help"];

const DEVIN_VALUE_FLAGS: &[&str] = &[
    "--agent-type",
    "--model",
    "--refusal-fallback",
    "--process-model",
];

const FX_RESERVED: &[&str] = &["-h", "--help", "-V", "--version"];

const FX_SUBCOMMANDS: &[&str] = &["acp"];

const HERMES_RESERVED: &[&str] = &[
    "--type",
    "--no-browser",
    "--label",
    "-h",
    "--help",
    "-V",
    "--version",
];

const HERMES_SUBCOMMANDS: &[&str] = &["acp", "auth", "add"];

const GROK_RESERVED: &[&str] = &[
    "--no-auto-update",
    "--auto-update",
    "--no-leader",
    "--leader",
    "--device-auth",
    "-h",
    "--help",
    "-V",
    "--version",
];

const GROK_SUBCOMMANDS: &[&str] = &["agent", "stdio", "login"];

const MUSE_RESERVED: &[&str] = &[
    "--trust-workspace",
    "--disable-sandbox",
    "--enable-sandbox",
    "--disable-shell",
    "--disable-write",
    "--no-session-log",
    "-h",
    "--help",
    "-V",
    "--version",
];

const MUSE_SUBCOMMANDS: &[&str] = &["serve"];

const MUSE_CONFIG_KEYS: &[&str] = &["run.code_mode", "run"];

const MUSE_SHORT_VALUE_FLAGS: &[char] = &['c'];

const OPENCODE_RESERVED: &[&str] = &[
    "--port",
    "--hostname",
    "--mdns",
    "--cors",
    "-h",
    "--help",
    "-v",
    "-V",
    "--version",
];

pub fn check_args(id: HarnessId, text: &str) -> Result<Vec<String>, LaunchError> {
    let mode = if cfg!(windows) {
        crate::acp_registry::SplitMode::Windows
    } else {
        crate::acp_registry::SplitMode::Unix
    };
    check_args_with_mode(id, text, mode)
}

fn check_args_with_mode(
    id: HarnessId,
    text: &str,
    mode: crate::acp_registry::SplitMode,
) -> Result<Vec<String>, LaunchError> {
    if !super::fields(id).contains(&super::Field::Args) {
        return Err(LaunchError::new("unsupported"));
    }
    let text = text.trim();
    if text.is_empty() {
        return Ok(vec![]);
    }
    if text.chars().count() > 4096 {
        return Err(LaunchError::new("too_long"));
    }
    let words = crate::acp_registry::split_command_with_mode(text, mode).map_err(|error| {
        if error == "a quote isn't closed" || error == "the command ends in \\" {
            LaunchError::new("unclosed_quote")
        } else {
            LaunchError::new("shell_syntax")
        }
    })?;
    if words.iter().any(|word| super::has_bad_control(word)) {
        return Err(LaunchError::new("bad_value"));
    }
    if words.len() > 64 {
        return Err(LaunchError::new("too_long"));
    }
    if id.registry().is_some() {
        return Ok(words);
    }
    if !words[0].starts_with('-') {
        return Err(LaunchError::about("not_a_flag", words[0].clone()));
    }
    for word in &words {
        if word == "--" {
            return Err(LaunchError::about("not_a_flag", word.clone()));
        }
    }
    if matches!(
        id,
        HarnessId::Codex
            | HarnessId::Devin
            | HarnessId::Fx
            | HarnessId::Hermes
            | HarnessId::Grok
            | HarnessId::Muse
    ) {
        for (index, word) in words.iter().enumerate() {
            if is_flag(word) {
                continue;
            }
            let follows_flag = index > 0
                && is_flag(&words[index - 1])
                && !words[index - 1].contains('=')
                && takes_value(id, flag_name(&words[index - 1]));
            if !follows_flag {
                return Err(LaunchError::about("not_a_flag", word.clone()));
            }
            if subcommands(id).contains(&word.as_str()) {
                return Err(LaunchError::about("reserved_flag", word.clone()));
            }
        }
    }
    if id == HarnessId::Opencode {
        for (index, word) in words.iter().enumerate() {
            let follows_flag =
                index > 0 && is_flag(&words[index - 1]) && !words[index - 1].contains('=');
            if !is_flag(word) && !follows_flag {
                return Err(LaunchError::about("not_a_flag", word.clone()));
            }
        }
    }
    for (index, word) in words.iter().enumerate() {
        if !is_flag(word) {
            continue;
        }
        let reserved = match id {
            HarnessId::ClaudeCode => {
                reserved_flag(word, CLAUDE_CODE_RESERVED, Some(CLAUDE_CODE_SHORT_VALUE_FLAGS))
            }
            HarnessId::Codex => codex_reserved_flag(&words, index),
            HarnessId::Pi => reserved_flag(word, PI_RESERVED, None),
            HarnessId::Devin => reserved_flag(word, DEVIN_RESERVED, Some(&[])),
            HarnessId::Fx => reserved_flag(word, FX_RESERVED, Some(&[])),
            HarnessId::Hermes => reserved_flag(word, HERMES_RESERVED, Some(&[])),
            HarnessId::Grok => reserved_flag(word, GROK_RESERVED, Some(&[])),
            HarnessId::Muse => reserved_flag(word, MUSE_RESERVED, Some(MUSE_SHORT_VALUE_FLAGS))
                .or_else(|| {
                    reserved_config_key(&words, index, MUSE_CONFIG_KEYS).map(str::to_string)
                }),
            HarnessId::Opencode => opencode_reserved_flag(word),
            _ => None,
        };
        if let Some(flag) = reserved {
            return Err(LaunchError::about("reserved_flag", flag));
        }
    }
    Ok(words)
}

fn takes_value(id: HarnessId, flag: &str) -> bool {
    match id {
        HarnessId::Codex => CODEX_VALUE_FLAGS.contains(&flag),
        HarnessId::Devin => DEVIN_VALUE_FLAGS.contains(&flag),
        _ => true,
    }
}

fn subcommands(id: HarnessId) -> &'static [&'static str] {
    match id {
        HarnessId::Fx => FX_SUBCOMMANDS,
        HarnessId::Hermes => HERMES_SUBCOMMANDS,
        HarnessId::Grok => GROK_SUBCOMMANDS,
        HarnessId::Muse => MUSE_SUBCOMMANDS,
        _ => &[],
    }
}

fn is_flag(word: &str) -> bool {
    word.starts_with('-') && !word.as_bytes().get(1).is_some_and(|c| c.is_ascii_digit())
}

fn single_dash(name: &str) -> bool {
    name.starts_with('-') && !name.starts_with("--")
}

fn flag_name(word: &str) -> &str {
    word.split_once('=').map_or(word, |(name, _)| name)
}

fn reserved_flag(word: &str, reserved: &[&str], clusters: Option<&[char]>) -> Option<String> {
    let name = flag_name(word);
    if reserved.contains(&name) {
        return Some(name.to_string());
    }
    if let Some(value_flags) = clusters
        && single_dash(name)
    {
        for letter in name[1..].chars() {
            let short = format!("-{letter}");
            if reserved.contains(&short.as_str()) {
                return Some(short);
            }
            if value_flags.contains(&letter) {
                break;
            }
        }
    }
    None
}

fn opencode_reserved_flag(word: &str) -> Option<String> {
    let name = flag_name(word);
    if OPENCODE_RESERVED.contains(&name) {
        return Some(name.to_string());
    }
    if single_dash(name) {
        for letter in name[1..].chars() {
            let short = format!("-{letter}");
            if OPENCODE_RESERVED.contains(&short.as_str()) {
                return Some(short);
            }
        }
    }
    None
}

fn codex_reserved_flag(words: &[String], index: usize) -> Option<String> {
    let word = &words[index];
    let name = flag_name(word);
    if CODEX_RESERVED.contains(&name) || name.starts_with("--ws-") || name.starts_with("--startup-")
    {
        return Some(name.to_string());
    }
    if let Some(key) = reserved_config_key(words, index, CODEX_CONFIG_KEYS) {
        return Some(key.to_string());
    }
    if single_dash(name) && !codex_config_attached(word) {
        for letter in name[1..].chars() {
            let short = format!("-{letter}");
            if CODEX_RESERVED.contains(&short.as_str()) {
                return Some(short);
            }
        }
    }
    None
}

fn codex_config_attached(word: &str) -> bool {
    word.starts_with("-c") && !word.starts_with("--") && word.len() > 2
}

fn reserved_config_key(
    words: &[String],
    index: usize,
    reserved: &[&'static str],
) -> Option<&'static str> {
    let word = &words[index];
    let value = if word == "-c" || word == "--config" {
        words.get(index + 1).map(String::as_str)
    } else if let Some(value) = word.strip_prefix("--config=") {
        Some(value)
    } else if codex_config_attached(word) {
        let attached = &word[2..];
        Some(attached.strip_prefix('=').unwrap_or(attached))
    } else {
        None
    };
    let (key, _) = value?.split_once('=')?;
    let key: String = key
        .chars()
        .filter(|c| *c != '"' && !c.is_whitespace())
        .collect();
    reserved.iter().copied().find(|reserved| *reserved == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(id: HarnessId, text: &str) -> LaunchError {
        check_args(id, text).unwrap_err()
    }

    #[test]
    fn empty_input_and_the_accepted_examples_are_split() {
        assert_eq!(
            check_args(HarnessId::ClaudeCode, "  \t\n").unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            check_args(
                HarnessId::ClaudeCode,
                "--chrome --disallowedTools WebSearch"
            )
            .unwrap(),
            ["--chrome", "--disallowedTools", "WebSearch"]
        );
        assert_eq!(
            check_args(HarnessId::ClaudeCode, "--agents '{\"a\":\"b; c\"}'").unwrap(),
            ["--agents", "{\"a\":\"b; c\"}"]
        );
        assert_eq!(
            check_args(HarnessId::Codex, "--disable foo -c model=x").unwrap(),
            ["--disable", "foo", "-c", "model=x"]
        );
        assert_eq!(
            check_args(
                HarnessId::Pi,
                "--append-system-prompt \"be brief\" -xt bash"
            )
            .unwrap(),
            ["--append-system-prompt", "be brief", "-xt", "bash"]
        );
    }

    #[test]
    fn every_exactly_reserved_flag_is_refused_with_or_without_a_value() {
        for (id, reserved) in [
            (HarnessId::ClaudeCode, CLAUDE_CODE_RESERVED),
            (HarnessId::Codex, CODEX_RESERVED),
            (HarnessId::Pi, PI_RESERVED),
            (HarnessId::Devin, DEVIN_RESERVED),
            (HarnessId::Fx, FX_RESERVED),
            (HarnessId::Hermes, HERMES_RESERVED),
            (HarnessId::Grok, GROK_RESERVED),
            (HarnessId::Muse, MUSE_RESERVED),
            (HarnessId::Opencode, OPENCODE_RESERVED),
        ] {
            for flag in reserved {
                for text in [flag.to_string(), format!("{flag}=x")] {
                    assert_eq!(
                        error(id, &text),
                        LaunchError::about("reserved_flag", *flag),
                        "{id:?} {text}"
                    );
                }
            }
        }
        for flag in ["--ws-one", "--startup-one"] {
            for text in [flag.to_string(), format!("{flag}=x")] {
                assert_eq!(
                    error(HarnessId::Codex, &text),
                    LaunchError::about("reserved_flag", flag),
                    "{text}"
                );
            }
        }
    }

    #[test]
    fn claude_remote_control_alias_and_sdk_url_are_reserved() {
        for flag in ["--rc", "--sdk-url"] {
            assert_eq!(
                error(HarnessId::ClaudeCode, flag),
                LaunchError::about("reserved_flag", flag)
            );
        }
    }

    #[test]
    fn clustered_short_flags_are_checked_for_claude_and_codex_only() {
        assert_eq!(
            error(HarnessId::ClaudeCode, "-xp"),
            LaunchError::about("reserved_flag", "-p")
        );
        assert_eq!(
            error(HarnessId::ClaudeCode, "-xc=y"),
            LaunchError::about("reserved_flag", "-c")
        );
        assert_eq!(
            error(HarnessId::Codex, "-xV"),
            LaunchError::about("reserved_flag", "-V")
        );
        assert_eq!(
            error(HarnessId::Codex, "-xh"),
            LaunchError::about("reserved_flag", "-h")
        );
        assert!(check_args(HarnessId::Pi, "-pc").is_ok());
        assert!(check_args(HarnessId::Codex, "-ch").is_ok());
    }

    #[test]
    fn the_new_agents_refuse_a_cluster_with_a_reserved_letter() {
        for (id, text, flag) in [
            (HarnessId::Devin, "-hh", "-h"),
            (HarnessId::Devin, "-xh", "-h"),
            (HarnessId::Fx, "-hV", "-h"),
            (HarnessId::Fx, "-xV", "-V"),
            (HarnessId::Hermes, "-hh", "-h"),
            (HarnessId::Grok, "-xV=1", "-V"),
            (HarnessId::Muse, "-hV", "-h"),
            (HarnessId::Muse, "-xh", "-h"),
        ] {
            assert_eq!(
                error(id, text),
                LaunchError::about("reserved_flag", flag),
                "{id:?} {text}"
            );
        }
        for (id, text) in [
            (HarnessId::Devin, "-xV"),
            (HarnessId::Muse, "-chV"),
            (HarnessId::Muse, "-xchV"),
        ] {
            assert!(check_args(id, text).is_ok(), "{id:?} {text}");
        }
    }

    #[test]
    fn claude_short_flags_that_take_values_end_a_cluster() {
        for text in ["-dapi", "-nchat", "-dc"] {
            assert!(check_args(HarnessId::ClaudeCode, text).is_ok(), "{text}");
        }
        assert_eq!(
            error(HarnessId::ClaudeCode, "-xp"),
            LaunchError::about("reserved_flag", "-p")
        );
    }

    #[test]
    fn codex_refuses_only_reserved_configuration_keys() {
        for (text, flag) in [
            ("-c approval_policy=x", "approval_policy"),
            ("-c sandbox_mode=x", "sandbox_mode"),
            ("-c=approval_policy=x", "approval_policy"),
            ("-capproval_policy=x", "approval_policy"),
            ("--config approval_policy=x", "approval_policy"),
            ("--config=sandbox_mode=x", "sandbox_mode"),
        ] {
            assert_eq!(
                error(HarnessId::Codex, text),
                LaunchError::about("reserved_flag", flag),
                "{text}"
            );
        }
        for text in [
            "-c model=x",
            "--config model=x",
            "--config=model=x",
            "-cmodel=x",
            "-c approval_policy",
        ] {
            assert!(check_args(HarnessId::Codex, text).is_ok(), "{text}");
        }
    }

    #[test]
    fn a_reserved_configuration_key_is_found_however_it_is_spaced() {
        for text in [
            "-c 'approval_policy = \"never\"'",
            "--config 'sandbox_mode =x'",
            "-c '\"sandbox_mode\"=x'",
        ] {
            assert_eq!(error(HarnessId::Codex, text).code, "reserved_flag", "{text}");
        }
    }

    #[test]
    fn input_limits_and_split_errors_have_their_codes() {
        use crate::acp_registry::SplitMode::{Unix, Windows};

        assert_eq!(
            error(HarnessId::ClaudeCode, &"x".repeat(4097)),
            LaunchError::new("too_long")
        );
        let sixty_five = vec!["--x"; 65].join(" ");
        assert_eq!(
            error(HarnessId::ClaudeCode, &sixty_five),
            LaunchError::new("too_long")
        );
        let sixty_four = vec!["--x"; 64].join(" ");
        assert_eq!(
            check_args(HarnessId::ClaudeCode, &sixty_four)
                .unwrap()
                .len(),
            64
        );
        for mode in [Unix, Windows] {
            assert_eq!(
                check_args_with_mode(HarnessId::ClaudeCode, "--x 'open", mode).unwrap_err(),
                LaunchError::new("unclosed_quote"),
                "{mode:?}"
            );
        }
        assert_eq!(
            check_args_with_mode(HarnessId::ClaudeCode, "--x \\", Unix).unwrap_err(),
            LaunchError::new("unclosed_quote")
        );
        for text in ["--x | tee", "--x > out", "--x $HOME"] {
            assert_eq!(
                error(HarnessId::ClaudeCode, text),
                LaunchError::new("shell_syntax"),
                "{text}"
            );
        }
    }

    #[test]
    fn control_characters_in_arguments_are_refused() {
        for text in ["--x\0", "--x 'a\0b'", "--x \u{7}", "--x \u{1b}"] {
            assert_eq!(
                error(HarnessId::ClaudeCode, text),
                LaunchError::new("bad_value"),
                "{text:?}"
            );
        }
        assert_eq!(
            check_args(HarnessId::ClaudeCode, "--x 'a\tb\nc\rd'").unwrap(),
            ["--x", "a\tb\nc\rd"]
        );
    }

    #[test]
    fn non_flag_positions_are_refused() {
        assert_eq!(
            error(HarnessId::ClaudeCode, "run"),
            LaunchError::about("not_a_flag", "run")
        );
        assert_eq!(
            error(HarnessId::ClaudeCode, "--x --"),
            LaunchError::about("not_a_flag", "--")
        );
        assert_eq!(
            error(HarnessId::Codex, "--x=y z"),
            LaunchError::about("not_a_flag", "z")
        );
        assert_eq!(
            error(HarnessId::Codex, "--x y z"),
            LaunchError::about("not_a_flag", "y")
        );
        assert!(check_args(HarnessId::Codex, "--enable -1").is_ok());
        assert_eq!(
            error(HarnessId::Codex, "--strict-config -1"),
            LaunchError::about("not_a_flag", "-1")
        );
        assert_eq!(
            error(HarnessId::Codex, "--enable -1 z"),
            LaunchError::about("not_a_flag", "z")
        );
    }

    #[test]
    fn an_own_agent_takes_any_words_and_a_registry_agent_takes_none() {
        let own = HarnessId::Registry(zeron_proto::RegistryAgent::new("own.args-test").unwrap());
        assert_eq!(
            check_args(own, "serve --model 'big one' -- --print").unwrap(),
            ["serve", "--model", "big one", "--", "--print"]
        );
        assert_eq!(error(own, "a | b"), LaunchError::new("shell_syntax"));
        assert_eq!(error(own, "--x \u{7}"), LaunchError::new("bad_value"));
        let listed = HarnessId::Registry(zeron_proto::RegistryAgent::new("args-test").unwrap());
        assert_eq!(error(listed, "--x"), LaunchError::new("unsupported"));
    }

    #[test]
    fn quoted_reserved_text_inside_a_longer_word_is_not_a_flag() {
        assert_eq!(
            check_args(HarnessId::ClaudeCode, "--agents 'aa--modelzz'").unwrap(),
            ["--agents", "aa--modelzz"]
        );
        assert_eq!(
            check_args(HarnessId::Codex, "--disable 'aa--listenzz'").unwrap(),
            ["--disable", "aa--listenzz"]
        );
    }

    #[test]
    fn unix_and_windows_modes_split_backslashes_differently() {
        use crate::acp_registry::SplitMode::{Unix, Windows};

        let unix_path = "--add-dir C:\\Users\\me\\src";
        assert_eq!(
            check_args_with_mode(HarnessId::ClaudeCode, unix_path, Unix).unwrap(),
            ["--add-dir", "C:Usersmesrc"]
        );
        assert_eq!(
            check_args_with_mode(HarnessId::ClaudeCode, unix_path, Windows).unwrap(),
            ["--add-dir", "C:\\Users\\me\\src"]
        );

        let quoted_path = "--add-dir \"C:\\Users\\me\\src\"";
        assert_eq!(
            check_args_with_mode(HarnessId::ClaudeCode, quoted_path, Unix).unwrap(),
            ["--add-dir", "C:Usersmesrc"]
        );
        assert_eq!(
            check_args_with_mode(HarnessId::ClaudeCode, quoted_path, Windows).unwrap(),
            ["--add-dir", "C:\\Users\\me\\src"]
        );
    }

    #[test]
    fn windows_mode_treats_only_quote_escapes_and_trailing_backslashes_specially() {
        use crate::acp_registry::SplitMode::{Unix, Windows};

        for (mode, text, expected) in [
            (Windows, "--x \\\"name\\\"", vec!["--x", "\"name\""]),
            (Windows, "--x \"a\\\"b\"", vec!["--x", "a\"b"]),
            (Windows, "--x C:\\", vec!["--x", "C:\\"]),
        ] {
            assert_eq!(
                check_args_with_mode(HarnessId::ClaudeCode, text, mode).unwrap(),
                expected,
                "{mode:?} {text}"
            );
        }
        assert_eq!(
            check_args_with_mode(HarnessId::ClaudeCode, "--x \\some", Windows).unwrap(),
            ["--x", "\\some"]
        );
        assert_eq!(
            check_args_with_mode(HarnessId::ClaudeCode, "--x C:\\", Unix).unwrap_err(),
            LaunchError::new("unclosed_quote")
        );
    }

    #[test]
    fn claude_flags_found_in_the_installed_cli_are_reserved() {
        for flag in [
            "--remote",
            "--resume-session-at",
            "--resume-drops-turn",
            "--rewind-files",
            "--attach-serve",
            "--on-branch",
            "--await-claim",
            "--session-args-file",
            "--init",
            "--init-only",
            "--maintenance",
            "--managed-settings",
            "--managed-settings-in-initialize",
            "--await-initialize",
            "--initialize-fields",
            "--messaging-socket-path",
            "--include-hook-events",
            "--forward-subagent-text",
            "--prompt-suggestions",
        ] {
            assert_eq!(
                error(HarnessId::ClaudeCode, flag),
                LaunchError::about("reserved_flag", flag),
                "{flag}"
            );
        }
    }

    #[test]
    fn codex_lets_a_bare_word_follow_only_a_flag_that_takes_a_value() {
        for flag in ["-c", "--config", "--enable", "--disable", "--cloud-skills-snapshot"] {
            assert_eq!(
                check_args(HarnessId::Codex, &format!("{flag} value")).unwrap(),
                [flag, "value"],
                "{flag}"
            );
        }
        for flag in ["--strict-config", "--analytics-default-enabled", "--stdio"] {
            assert_eq!(
                error(HarnessId::Codex, &format!("{flag} daemon")),
                LaunchError::about("not_a_flag", "daemon"),
                "{flag}"
            );
        }
    }

    #[test]
    fn devin_takes_the_acp_flags_zeron_leaves_alone() {
        assert_eq!(
            check_args(
                HarnessId::Devin,
                "--process-model in-process --refusal-fallback opus"
            )
            .unwrap(),
            [
                "--process-model",
                "in-process",
                "--refusal-fallback",
                "opus"
            ]
        );
        assert_eq!(
            check_args(HarnessId::Devin, "--process-model=daemon").unwrap(),
            ["--process-model=daemon"]
        );
        assert_eq!(
            error(HarnessId::Devin, "--cloud x"),
            LaunchError::about("not_a_flag", "x")
        );
        assert_eq!(
            error(HarnessId::Devin, "--process-model=daemon x"),
            LaunchError::about("not_a_flag", "x")
        );
    }

    #[test]
    fn agents_without_a_known_flag_list_take_a_bare_word_only_as_a_flag_value() {
        for id in [
            HarnessId::Fx,
            HarnessId::Hermes,
            HarnessId::Grok,
            HarnessId::Muse,
        ] {
            assert_eq!(
                check_args(id, "--log-level debug --quiet").unwrap(),
                ["--log-level", "debug", "--quiet"],
                "{id:?}"
            );
            assert_eq!(
                error(id, "--log-level debug extra"),
                LaunchError::about("not_a_flag", "extra"),
                "{id:?}"
            );
            assert_eq!(
                error(id, "--log-level=debug extra"),
                LaunchError::about("not_a_flag", "extra"),
                "{id:?}"
            );
            assert_eq!(
                error(id, "run"),
                LaunchError::about("not_a_flag", "run"),
                "{id:?}"
            );
        }
    }

    #[test]
    fn the_subcommands_zeron_passes_are_refused_even_as_a_value() {
        for (id, words) in [
            (HarnessId::Fx, FX_SUBCOMMANDS),
            (HarnessId::Hermes, HERMES_SUBCOMMANDS),
            (HarnessId::Grok, GROK_SUBCOMMANDS),
            (HarnessId::Muse, MUSE_SUBCOMMANDS),
        ] {
            for word in words {
                assert_eq!(
                    error(id, &format!("--x {word}")),
                    LaunchError::about("reserved_flag", *word),
                    "{id:?} {word}"
                );
            }
        }
    }

    #[test]
    fn muse_refuses_only_the_configuration_keys_zeron_sets() {
        for text in [
            "-c run.code_mode=x",
            "--config run.code_mode=x",
            "--config=run.code_mode=x",
            "-crun.code_mode=x",
            "-c 'run.\"code_mode\" = x'",
            "-c run={code_mode=x}",
        ] {
            assert_eq!(error(HarnessId::Muse, text).code, "reserved_flag", "{text}");
        }
        for text in ["-c run.other=x", "--config model=x"] {
            assert!(check_args(HarnessId::Muse, text).is_ok(), "{text}");
        }
    }

    #[test]
    fn unsupported_agents_are_refused() {
        assert_eq!(
            error(HarnessId::Mock, "--x"),
            LaunchError::new("unsupported")
        );
        for id in HarnessId::ALL {
            if !super::super::fields(id).contains(&super::super::Field::Args) {
                assert_eq!(error(id, "--x"), LaunchError::new("unsupported"), "{id:?}");
            }
        }
    }

    #[test]
    fn opencode_takes_flags_and_their_values_but_no_command_or_clustered_reserved_letter() {
        assert_eq!(
            check_args(HarnessId::Opencode, "--log-level DEBUG --print-logs").unwrap(),
            ["--log-level", "DEBUG", "--print-logs"]
        );
        for (text, word) in [
            ("--log-level=DEBUG serve", "serve"),
            ("--log-level DEBUG run", "run"),
        ] {
            assert_eq!(
                error(HarnessId::Opencode, text),
                LaunchError::about("not_a_flag", word),
                "{text}"
            );
        }
        assert_eq!(
            error(HarnessId::Opencode, "serve"),
            LaunchError::about("not_a_flag", "serve")
        );
        for (text, flag) in [("-xh", "-h"), ("-xv", "-v")] {
            assert_eq!(
                error(HarnessId::Opencode, text),
                LaunchError::about("reserved_flag", flag),
                "{text}"
            );
        }
    }
}
