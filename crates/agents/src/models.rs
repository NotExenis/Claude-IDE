//! Model and effort choices offered for each CLI.

/// A model the user can pick.
#[derive(Debug, Clone, PartialEq)]
pub struct Model {
    pub id: String,
    pub label: String,
}

/// Claude Code model aliases; each follows the newest model of its family. Any full
/// model name is accepted as well.
pub const CLAUDE_MODELS: &[(&str, &str)] = &[
    ("fable", "Fable (latest)"),
    ("opus", "Opus (latest)"),
    ("sonnet", "Sonnet (latest)"),
    ("haiku", "Haiku (latest)"),
];

/// Suggested Codex models. Which ones work depends on the plan and the CLI version, so
/// any other model id is accepted as well.
pub const CODEX_MODELS: &[(&str, &str)] = &[
    ("gpt-5.5", "GPT-5.5"),
    ("gpt-5.4", "GPT-5.4"),
    ("gpt-5.4-mini", "GPT-5.4 mini"),
];

/// Effort levels of `claude --effort`.
pub const CLAUDE_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// Values of Codex's `model_reasoning_effort` setting.
pub const CODEX_EFFORTS: &[&str] = &["minimal", "low", "medium", "high", "xhigh"];

/// Whether `id` is safe to pass to a CLI as a model id or effort level: short, no
/// whitespace or quotes, and not starting with a dash (so it can never be read as a flag).
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 100
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-:/[]@".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_ids() {
        for id in [
            "opus",
            "claude-opus-5-5",
            "opus[1m]",
            "gpt-5.4-mini",
            "a/b:c@d",
        ] {
            assert!(is_valid_id(id), "{id}");
        }
        for id in [
            "",
            "-x",
            "--help",
            "a b",
            "a\"b",
            "a\nb",
            "x=y",
            &"a".repeat(101),
        ] {
            assert!(!is_valid_id(id), "{id:?}");
        }
    }

    #[test]
    fn listed_choices_are_valid() {
        let ids = CLAUDE_MODELS.iter().chain(CODEX_MODELS).map(|(id, _)| *id);
        for id in ids
            .chain(CLAUDE_EFFORTS.iter().copied())
            .chain(CODEX_EFFORTS.iter().copied())
        {
            assert!(is_valid_id(id), "{id}");
        }
    }
}
