use zeron_proto::HarnessId;

use super::LaunchError;

/// Flags that would break how Zeron talks to the agent or what it chose for a
/// run. Matched exactly, with or without `=value`.
fn reserved_flags(id: HarnessId) -> &'static [&'static str] {
    match id {
        HarnessId::ClaudeCode => &[
            "-p",
            "--print",
            "--input-format",
            "--output-format",
            "--verbose",
            "--include-partial-messages",
            "--replay-user-messages",
            "--permission-prompt-tool",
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
            "--no-session-persistence",
            "--bg",
            "--background",
            "--sdk-url",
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
        ],
        HarnessId::Codex => &[
            "--listen",
            "--stdio",
            "--code-mode-host",
            "-h",
            "--help",
            "-V",
            "--version",
        ],
        HarnessId::Pi => &[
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
        ],
        HarnessId::Devin => &[
            "--agent-type",
            "--model",
            "--cloud",
            "-h",
            "--help",
        ],
        HarnessId::Fx => &[
            "-h",
            "--help",
            "-V",
            "--version",
        ],
        HarnessId::Hermes => &[
            "--type",
            "--no-browser",
            "--label",
            "-h",
            "--help",
            "-V",
            "--version",
        ],
        HarnessId::Grok => &[
            "--no-auto-update",
            "--auto-update",
            "--no-leader",
            "--leader",
            "--device-auth",
            "-h",
            "--help",
            "-V",
            "--version",
        ],
        HarnessId::Muse => &[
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
        ],
        HarnessId::Opencode => &[
            "--port",
            "--hostname",
            "--mdns",
            "--cors",
            "-h",
            "--help",
            "-v",
            "-V",
            "--version",
        ],
        _ => &[],
    }
}

pub fn check_args(id: HarnessId, text: &str) -> Result<Vec<String>, LaunchError> {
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
    let words = crate::acp_registry::split_arguments(text).map_err(|error| {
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
        let name = word.split_once('=').map_or(word.as_str(), |(name, _)| name);
        if reserved_flags(id).contains(&name) {
            return Err(LaunchError::about("reserved_flag", name));
        }
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_split_and_only_listed_flags_are_refused() {
        assert!(check_args(HarnessId::ClaudeCode, "  \t\n").unwrap().is_empty());
        assert_eq!(
            check_args(HarnessId::ClaudeCode, "--agents '{\"a\":\"b; c\"}'").unwrap(),
            ["--agents", "{\"a\":\"b; c\"}"]
        );
        assert_eq!(
            check_args(HarnessId::Codex, "--disable foo -c model=x").unwrap(),
            ["--disable", "foo", "-c", "model=x"]
        );
        for (id, text, code, detail) in [
            (HarnessId::ClaudeCode, "--output-format json", "reserved_flag", "--output-format"),
            (HarnessId::ClaudeCode, "--resume=x", "reserved_flag", "--resume"),
            (HarnessId::Codex, "--listen ws://x", "reserved_flag", "--listen"),
            (HarnessId::Pi, "--mode rpc", "reserved_flag", "--mode"),
            (HarnessId::Opencode, "--port=1", "reserved_flag", "--port"),
            (HarnessId::Pi, "word", "not_a_flag", "word"),
            (HarnessId::Pi, "--x -- y", "not_a_flag", "--"),
        ] {
            assert_eq!(
                check_args(id, text),
                Err(LaunchError::about(code, detail)),
                "{id:?} {text}"
            );
        }
        for (text, code) in [
            ("--x 'open", "unclosed_quote"),
            ("--x | y", "shell_syntax"),
            ("--x \u{1}", "bad_value"),
        ] {
            assert_eq!(check_args(HarnessId::Pi, text).unwrap_err().code, code, "{text}");
        }
        let many = "--x ".repeat(65);
        assert_eq!(check_args(HarnessId::Pi, &many).unwrap_err().code, "too_long");
        assert_eq!(
            check_args(HarnessId::Cursor, "--x").unwrap_err().code,
            "unsupported"
        );
    }
}
