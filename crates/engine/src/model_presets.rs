use std::collections::HashSet;

use zeron_proto::{HarnessId, ModelOption, ModelOptionChoice, ReasoningLevel};

pub const MAX_EFFORTS: usize = 8;
pub const MAX_OPTIONS: usize = 8;

const EFFORT_PRESETS: &[(&str, &str)] = &[
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra high"),
    ("max", "Max"),
];

const CLAUDE_OPTION_PRESETS: &[(&str, &str)] = &[
    ("fastMode", "Fast Mode"),
    ("thinking", "Thinking"),
    ("contextWindow", "200K Context Window"),
    ("contextWindow1m", "1M Context Window"),
];

const CODEX_OPTION_PRESETS: &[(&str, &str)] = &[("serviceTier", "Service Tier")];

pub fn effort(name: &str) -> Option<ReasoningLevel> {
    Some(match name {
        "low" => ReasoningLevel::Low,
        "medium" => ReasoningLevel::Medium,
        "high" => ReasoningLevel::High,
        "xhigh" => ReasoningLevel::XHigh,
        "max" => ReasoningLevel::Max,
        _ => return None,
    })
}

fn select(id: &str, label: &str, choices: [(&str, &str); 2], default: &str) -> ModelOption {
    ModelOption {
        id: id.into(),
        label: label.into(),
        choices: choices
            .into_iter()
            .map(|(id, label)| ModelOptionChoice {
                id: id.into(),
                label: label.into(),
            })
            .collect(),
        default_choice: default.into(),
    }
}

pub fn option(name: &str) -> Option<ModelOption> {
    let toggle = |id, label| select(id, label, [("off", "Off"), ("on", "On")], "off");
    let window = |default| {
        select(
            "contextWindow",
            "Context Window",
            [("200k", "200K"), ("1m", "1M")],
            default,
        )
    };
    Some(match name {
        "fastMode" => toggle("fastMode", "Fast Mode"),
        "thinking" => toggle("thinking", "Thinking"),
        "contextWindow" => window("200k"),
        "contextWindow1m" => window("1m"),
        "serviceTier" => select(
            "serviceTier",
            "Service Tier",
            [("default", "Standard"), ("fast", "Fast")],
            "default",
        ),
        _ => return None,
    })
}

pub fn effort_presets() -> &'static [(&'static str, &'static str)] {
    EFFORT_PRESETS
}

pub fn option_presets(id: HarnessId) -> &'static [(&'static str, &'static str)] {
    match id {
        HarnessId::ClaudeCode => CLAUDE_OPTION_PRESETS,
        HarnessId::Codex => CODEX_OPTION_PRESETS,
        _ => &[],
    }
}

pub fn supports_option(id: HarnessId, name: &str) -> bool {
    option_presets(id).iter().any(|(preset, _)| *preset == name)
}

pub fn canonical_efforts(names: &[String]) -> Vec<String> {
    EFFORT_PRESETS
        .iter()
        .filter(|(preset, _)| names.iter().any(|name| name.as_str() == *preset))
        .map(|(preset, _)| (*preset).to_string())
        .collect()
}

pub fn canonical_options(id: HarnessId, names: &[String]) -> Vec<String> {
    let mut option_ids = HashSet::new();
    option_presets(id)
        .iter()
        .filter(|(preset, _)| names.iter().any(|name| name.as_str() == *preset))
        .filter(|(preset, _)| {
            option(*preset).is_some_and(|mapped| option_ids.insert(mapped.id))
        })
        .map(|(preset, _)| (*preset).to_string())
        .collect()
}
