/** Model options for automated pull request reviews. */

export interface ModelOption {
  readonly id: string;
  readonly label: string;
  readonly choices: readonly { readonly id: string; readonly label: string }[];
  readonly defaultChoice: string;
}

export interface AdminModel {
  readonly id: string;
  readonly label: string;
  readonly description: string;
  readonly reasoningLevels: readonly string[];
  readonly options: readonly ModelOption[];
}

export type AdminHarness = "claude-code" | "codex";

const CLAUDE_FULL = ["low", "medium", "high", "xhigh", "max", "ultracode", "ultrathink"];
const CLAUDE_XHIGH = ["low", "medium", "high", "xhigh", "max", "ultrathink"];
const CODEX_PERSISTENT = ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
const CODEX_ULTRA = ["low", "medium", "high", "xhigh", "max", "ultra"];
const CODEX_MAX = ["low", "medium", "high", "xhigh", "max"];

const toggle = (id: string, label: string): ModelOption => ({
  id,
  label,
  choices: [
    { id: "off", label: "Off" },
    { id: "on", label: "On" },
  ],
  defaultChoice: "off",
});

const contextWindow: ModelOption = {
  id: "contextWindow",
  label: "Context Window",
  choices: [
    { id: "200k", label: "200K" },
    { id: "1m", label: "1M" },
  ],
  defaultChoice: "200k",
};

const serviceTier: ModelOption = {
  id: "serviceTier",
  label: "Service Tier",
  choices: [
    { id: "default", label: "Standard" },
    { id: "fast", label: "Fast" },
  ],
  defaultChoice: "default",
};

const serviceTierUltrafast: ModelOption = {
  id: "serviceTier",
  label: "Service Tier",
  choices: [
    { id: "default", label: "Standard" },
    { id: "fast", label: "Fast" },
    { id: "ultrafast", label: "Ultrafast" },
  ],
  defaultChoice: "default",
};

const model = (
  id: string,
  label: string,
  description: string,
  reasoningLevels: readonly string[],
  options: readonly ModelOption[] = []
): AdminModel => ({ id, label, description, reasoningLevels, options });

export const ADMIN_MODELS: Readonly<Record<AdminHarness, readonly AdminModel[]>> = {
  "claude-code": [
    model("claude-opus-5-6", "Opus 5.6", "Best for everyday, complex tasks", CLAUDE_FULL, [contextWindow]),
    model("claude-fable-5-1", "Fable 5.1", "Most intelligent model for building agents", CLAUDE_FULL, [contextWindow]),
    model("claude-sonnet-5-6", "Sonnet 5.6", "Most efficient for simpler tasks", CLAUDE_FULL),
    model("claude-haiku-5-5", "Haiku 5.5", "Fastest for quick answers", CLAUDE_FULL),
    model("claude-fable-5", "Fable 5", "Previous generation Fable", CLAUDE_FULL, [contextWindow]),
    model("claude-opus-5-5", "Opus 5.5", "Previous generation Opus", CLAUDE_FULL, [contextWindow, toggle("fastMode", "Fast Mode")]),
    model("claude-sonnet-5-5", "Sonnet 5.5", "Previous generation Sonnet", CLAUDE_FULL),
    model("claude-opus-5", "Opus 5", "Older generation Opus", CLAUDE_FULL),
    model("claude-opus-4-8", "Opus 4.8", "Older generation Opus", CLAUDE_FULL, [toggle("fastMode", "Fast Mode")]),
    model("claude-sonnet-5", "Sonnet 5", "Older generation Sonnet", CLAUDE_XHIGH, [contextWindow]),
    model("claude-haiku-4-5", "Haiku 4.5", "Previous generation Haiku", [], [toggle("thinking", "Thinking")]),
  ],
  codex: [
    model("gpt-6.3-astra", "GPT-6.3-Astra", "Our most capable model for complex coding and professional work.", CODEX_PERSISTENT, [serviceTier]),
    model("gpt-6.2-sol", "GPT-6.2-Sol", "Fast, go-to model for coding and everyday work.", CODEX_ULTRA, [serviceTierUltrafast]),
    model("gpt-6.2-astra", "GPT-6.2-Astra", "Our most capable model for complex coding and professional work.", CODEX_ULTRA, [serviceTier]),
    model("gpt-6.1-terra", "GPT-6.1 Terra", "Efficient model that excels at visual understanding and computer use.", CODEX_ULTRA, [serviceTier]),
    model("gpt-6.1-sol", "GPT-6.1-Sol", "Previous generation model for coding and everyday work.", CODEX_ULTRA, [serviceTier]),
    model("gpt-6-astra", "GPT-6-Astra", "Previous generation model for complex coding and professional work.", CODEX_ULTRA, [serviceTier]),
    model("gpt-6-sol", "GPT-6-Sol", "Legacy model for coding and everyday work.", CODEX_ULTRA, [serviceTier]),
    model("gpt-6-luna", "GPT-6-Luna", "Fast and affordable model for easier tasks.", CODEX_MAX, [serviceTier]),
    model("gpt-5.6-luna", "GPT-5.6-Luna", "Legacy fast model for simpler tasks.", CODEX_MAX, [serviceTier]),
  ],
};
