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

pub fn check_args(id: HarnessId, text: &str) -> Result<Vec<String>, LaunchError> {
    if !super::supports(id) {
        return Err(LaunchError::new("unsupported"));
    }
    let text = text.trim();
    if text.is_empty() {
        return Ok(vec![]);
    }
    if text.chars().count() > 4096 {
        return Err(LaunchError::new("too_long"));
    }
    let words = crate::acp_registry::split_command(text).map_err(|error| {
        if error == "a quote isn't closed" || error == "the command ends in \\" {
            LaunchError::new("unclosed_quote")
        } else {
            LaunchError::new("shell_syntax")
        }
    })?;
    if words.len() > 64 {
        return Err(LaunchError::new("too_long"));
    }
    if !words[0].starts_with('-') {
        return Err(LaunchError::about("not_a_flag", words[0].clone()));
    }
    for word in &words {
        if word == "--" {
            return Err(LaunchError::about("not_a_flag", word.clone()));
        }
    }
    if id == HarnessId::Codex {
        for (index, word) in words.iter().enumerate() {
            if is_flag(word) {
                continue;
            }
            let follows_flag =
                index > 0 && is_flag(&words[index - 1]) && !words[index - 1].contains('=');
            if !follows_flag {
                return Err(LaunchError::about("not_a_flag", word.clone()));
            }
        }
    }
    for (index, word) in words.iter().enumerate() {
        if !is_flag(word) {
            continue;
        }
        let reserved = match id {
            HarnessId::ClaudeCode => reserved_flag(word, CLAUDE_CODE_RESERVED, true),
            HarnessId::Codex => codex_reserved_flag(&words, index),
            HarnessId::Pi => reserved_flag(word, PI_RESERVED, false),
            _ => None,
        };
        if let Some(flag) = reserved {
            return Err(LaunchError::about("reserved_flag", flag));
        }
    }
    Ok(words)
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

fn reserved_flag(word: &str, reserved: &[&str], clusters: bool) -> Option<String> {
    let name = flag_name(word);
    if reserved.contains(&name) {
        return Some(name.to_string());
    }
    if clusters && single_dash(name) {
        for letter in name[1..].chars() {
            let short = format!("-{letter}");
            if reserved.contains(&short.as_str()) {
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
    if codex_config_is_reserved(words, index) {
        return Some(
            if word.starts_with("--config") {
                "--config"
            } else {
                "-c"
            }
            .to_string(),
        );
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

fn codex_config_is_reserved(words: &[String], index: usize) -> bool {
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
    let Some(value) = value else {
        return false;
    };
    let Some((key, _)) = value.split_once('=') else {
        return false;
    };
    matches!(key.trim().trim_matches('"'), "approval_policy" | "sandbox_mode")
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
    fn codex_refuses_only_reserved_configuration_keys() {
        for (text, flag) in [
            ("-c approval_policy=x", "-c"),
            ("-c sandbox_mode=x", "-c"),
            ("-c=approval_policy=x", "-c"),
            ("-capproval_policy=x", "-c"),
            ("--config approval_policy=x", "--config"),
            ("--config=sandbox_mode=x", "--config"),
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
        for text in ["--x 'open", "--x \\"] {
            assert_eq!(
                error(HarnessId::ClaudeCode, text),
                LaunchError::new("unclosed_quote"),
                "{text}"
            );
        }
        for text in ["--x | tee", "--x > out", "--x $HOME"] {
            assert_eq!(
                error(HarnessId::ClaudeCode, text),
                LaunchError::new("shell_syntax"),
                "{text}"
            );
        }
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
            LaunchError::about("not_a_flag", "z")
        );
        assert!(check_args(HarnessId::Codex, "--x -1").is_ok());
        assert_eq!(
            error(HarnessId::Codex, "--x -1 z"),
            LaunchError::about("not_a_flag", "z")
        );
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
    fn unsupported_agents_are_refused() {
        assert_eq!(
            error(HarnessId::Mock, "--x"),
            LaunchError::new("unsupported")
        );
    }
}
