use serde_json::Value;

use super::LaunchError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    Text(TextRule),
    Select(&'static [&'static str]),
    Offered,
    Switch,
}

impl OptionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OptionKind::Text(_) => "text",
            OptionKind::Select(_) | OptionKind::Offered => "select",
            OptionKind::Switch => "switch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRule {
    WholeNumber { min: u64, max: u64 },
    Directory,
}

#[derive(Debug, PartialEq, Eq)]
pub struct AgentOption {
    pub key: &'static str,
    pub kind: OptionKind,
}

pub const AUTO_COMPACT_WINDOW: AgentOption = AgentOption {
    key: "auto_compact_window",
    kind: OptionKind::Text(TextRule::WholeNumber {
        min: 100_000,
        max: 1_000_000,
    }),
};

pub const CONFIG_DIR: AgentOption = AgentOption {
    key: "config_dir",
    kind: OptionKind::Text(TextRule::Directory),
};

pub const SIGN_IN_METHOD: AgentOption = AgentOption {
    key: "sign_in_method",
    kind: OptionKind::Offered,
};

impl AgentOption {
    pub fn check(&self, value: &Value) -> Result<Value, LaunchError> {
        let value = self.normalize(value)?;
        if self.kind == OptionKind::Text(TextRule::Directory)
            && let Some(text) = value.as_str()
        {
            let path = std::path::Path::new(text);
            if !path.exists() {
                return Err(LaunchError::new("dir_not_found"));
            }
            if !path.is_dir() {
                return Err(LaunchError::new("not_a_dir"));
            }
        }
        Ok(value)
    }

    /// Check syntax and expand paths without requiring the directory to exist yet.
    pub fn normalize(&self, value: &Value) -> Result<Value, LaunchError> {
        match self.kind {
            OptionKind::Text(rule) => {
                let Some(text) = value.as_str() else {
                    return Err(LaunchError::new("bad_value"));
                };
                let text = text.trim();
                if super::has_bad_control(text) || text.len() > 4096 {
                    return Err(LaunchError::new("bad_value"));
                }
                match rule {
                    TextRule::WholeNumber { min, max } => {
                        if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
                            return Err(LaunchError::new("not_a_number"));
                        }
                        match text.parse::<u64>() {
                            Ok(number) if (min..=max).contains(&number) => {
                                Ok(Value::String(number.to_string()))
                            }
                            _ => Err(LaunchError::new("out_of_range")),
                        }
                    }
                    TextRule::Directory => super::binary_path(text)
                        .ok_or_else(|| LaunchError::new("not_absolute_dir"))?
                        .into_os_string()
                        .into_string()
                        .map(Value::String)
                        .map_err(|_| LaunchError::new("bad_value")),
                }
            }
            OptionKind::Select(choices) => match value.as_str() {
                Some(choice) if choices.contains(&choice) => Ok(Value::String(choice.to_owned())),
                Some(_) => Err(LaunchError::new("not_a_choice")),
                None => Err(LaunchError::new("bad_value")),
            },
            OptionKind::Offered => match value.as_str().map(str::trim) {
                Some(choice)
                    if !choice.is_empty()
                        && choice.len() <= 128
                        && !choice.chars().any(char::is_control) =>
                {
                    Ok(Value::String(choice.to_owned()))
                }
                _ => Err(LaunchError::new("bad_value")),
            },
            OptionKind::Switch => match value {
                Value::Bool(on) => Ok(Value::Bool(*on)),
                _ => Err(LaunchError::new("bad_value")),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn code(option: &AgentOption, value: Value) -> &'static str {
        option.check(&value).unwrap_err().code
    }

    #[test]
    fn auto_compact_window_takes_whole_numbers_in_range() {
        let option = &AUTO_COMPACT_WINDOW;
        assert_eq!(option.check(&json!("100000")).unwrap(), json!("100000"));
        assert_eq!(option.check(&json!(" 1000000 ")).unwrap(), json!("1000000"));
        assert_eq!(option.check(&json!("0300000")).unwrap(), json!("300000"));
        assert_eq!(code(option, json!("99999")), "out_of_range");
        assert_eq!(code(option, json!("1000001")), "out_of_range");
        assert_eq!(
            code(option, json!("99999999999999999999999")),
            "out_of_range"
        );
        for text in ["", "300k", "-100000", "1e6", "300 000", "300000.0"] {
            assert_eq!(code(option, json!(text)), "not_a_number", "{text}");
        }
        assert_eq!(code(option, json!(300000)), "bad_value");
        assert_eq!(code(option, json!(true)), "bad_value");
    }

    #[test]
    fn config_dir_takes_an_existing_absolute_directory() {
        let option = &CONFIG_DIR;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().to_str().unwrap();
        assert_eq!(
            option.check(&json!(format!("  {dir}  "))).unwrap(),
            json!(dir)
        );
        for text in ["", "claude", ".claude", "./claude"] {
            assert_eq!(code(option, json!(text)), "not_absolute_dir", "{text}");
        }
        let missing = temp.path().join("missing");
        assert_eq!(
            code(option, json!(missing.to_str().unwrap())),
            "dir_not_found"
        );
        let file = temp.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert_eq!(code(option, json!(file.to_str().unwrap())), "not_a_dir");
        assert_eq!(code(option, json!(format!("{dir}\u{1}"))), "bad_value");
        assert_eq!(code(option, json!(true)), "bad_value");
    }

    #[test]
    fn select_and_switch_take_only_their_own_values() {
        let select = AgentOption {
            key: "mode",
            kind: OptionKind::Select(&["one", "two"]),
        };
        assert_eq!(select.check(&json!("two")).unwrap(), json!("two"));
        assert_eq!(code(&select, json!("three")), "not_a_choice");
        assert_eq!(code(&select, json!(2)), "bad_value");
        let switch = AgentOption {
            key: "flag",
            kind: OptionKind::Switch,
        };
        assert_eq!(switch.check(&json!(false)).unwrap(), json!(false));
        assert_eq!(code(&switch, json!("true")), "bad_value");
    }

    #[test]
    fn a_sign_in_method_takes_any_short_method_id() {
        let option = &SIGN_IN_METHOD;
        assert_eq!(option.kind.as_str(), "select");
        assert_eq!(option.check(&json!(" oauth ")).unwrap(), json!("oauth"));
        let long = "m".repeat(129);
        for value in [json!(""), json!("a\u{7}b"), json!(long), json!(1)] {
            assert_eq!(code(option, value.clone()), "bad_value", "{value}");
        }
    }
}
