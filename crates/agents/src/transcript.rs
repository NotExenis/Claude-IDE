//! Builds the context prompt used when a chat continues on a different account.
//!
//! The new account's CLI session has no memory of the chat, so we replay it.
//! To keep that cheap, recent turns are kept (nearly) verbatim and older ones
//! are abridged to a line each, all within a character budget (~4 chars/token).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub speaker: Speaker,
    pub text: String,
}

#[derive(Debug, Clone, Copy)]
pub struct Budget {
    /// Total characters of recent turns kept in full.
    pub recent_chars: usize,
    /// Cap for one message; longer ones keep their head and tail.
    pub per_message_chars: usize,
    /// Total characters for the abridged older turns.
    pub older_chars: usize,
    /// Characters kept per abridged older turn.
    pub abridged_chars: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            recent_chars: 16_000,
            per_message_chars: 6_000,
            older_chars: 4_000,
            abridged_chars: 200,
        }
    }
}

/// Keeps the head and tail of `text` when it exceeds `max` characters.
pub fn trim_middle(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_string();
    }
    let head_len = max * 2 / 3;
    let tail_len = max - head_len;
    let head: String = text.chars().take(head_len).collect();
    let tail: String = text.chars().skip(total - tail_len).collect();
    format!(
        "{head}\n[… {} characters omitted …]\n{tail}",
        total - head_len - tail_len
    )
}

fn abridge(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = flat.chars().take(max).collect();
    if flat.chars().count() > max {
        out.push('…');
    }
    out
}

fn label(s: Speaker) -> &'static str {
    match s {
        Speaker::User => "User",
        Speaker::Assistant => "Assistant",
    }
}

/// Builds the prompt for `new_message`, replaying `turns` within `budget`.
pub fn build_prompt(turns: &[Turn], new_message: &str, budget: &Budget) -> String {
    // Recent turns, newest first, until the budget is spent (always keep the latest).
    let mut used = 0;
    let mut split = turns.len();
    for (i, t) in turns.iter().enumerate().rev() {
        let len = t.text.chars().count().min(budget.per_message_chars);
        if split != turns.len() && used + len > budget.recent_chars {
            break;
        }
        used += len;
        split = i;
    }
    let (older, recent) = turns.split_at(split);

    // Abridged older turns, newest first within budget, then restored to order.
    let mut lines = Vec::new();
    let mut spent = 0;
    for t in older.iter().rev() {
        let line = format!(
            "- {}: {}",
            label(t.speaker),
            abridge(&t.text, budget.abridged_chars)
        );
        if spent + line.chars().count() > budget.older_chars {
            break;
        }
        spent += line.chars().count();
        lines.push(line);
    }
    let omitted = older.len() - lines.len();
    lines.reverse();

    let mut s = String::from(
        "Below is the earlier part of this conversation, carried over from a different \
         assistant session. Older turns may be abridged. Continue naturally.\n\n<conversation>\n",
    );
    if omitted > 0 {
        s.push_str(&format!("[{omitted} earlier messages omitted]\n"));
    }
    if !lines.is_empty() {
        s.push_str("[Earlier, abridged:]\n");
        for l in &lines {
            s.push_str(l);
            s.push('\n');
        }
        s.push('\n');
    }
    for t in recent {
        s.push_str(&format!(
            "{}: {}\n\n",
            label(t.speaker),
            trim_middle(&t.text, budget.per_message_chars)
        ));
    }
    s.push_str("</conversation>\n\nUser's new message:\n");
    s.push_str(new_message);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(speaker: Speaker, text: &str) -> Turn {
        Turn {
            speaker,
            text: text.into(),
        }
    }

    #[test]
    fn short_history_is_verbatim() {
        let turns = [t(Speaker::User, "hi"), t(Speaker::Assistant, "hello")];
        let p = build_prompt(&turns, "next", &Budget::default());
        assert!(p.contains("User: hi"));
        assert!(p.contains("Assistant: hello"));
        assert!(!p.contains("Earlier, abridged"));
        assert!(p.ends_with("next"));
    }

    #[test]
    fn long_history_abridges_old_and_keeps_recent() {
        let big = "word ".repeat(1000); // 5000 chars
        let turns: Vec<_> = (0..20)
            .map(|i| {
                t(
                    if i % 2 == 0 {
                        Speaker::User
                    } else {
                        Speaker::Assistant
                    },
                    &format!("m{i} {big}"),
                )
            })
            .collect();
        let b = Budget::default();
        let p = build_prompt(&turns, "now", &b);
        assert!(p.contains("m19 "), "latest turn must be kept");
        assert!(p.contains("Earlier, abridged"));
        assert!(p.chars().count() < b.recent_chars + b.older_chars + 2_000);
        assert!(p.ends_with("now"));
    }

    #[test]
    fn tiny_budget_still_keeps_latest_and_reports_omitted() {
        let turns: Vec<_> = (0..10)
            .map(|i| t(Speaker::User, &format!("msg{i}")))
            .collect();
        let b = Budget {
            recent_chars: 1,
            per_message_chars: 100,
            older_chars: 1,
            abridged_chars: 10,
        };
        let p = build_prompt(&turns, "n", &b);
        assert!(p.contains("msg9"));
        assert!(p.contains("9 earlier messages omitted"));
    }

    #[test]
    fn trim_middle_is_char_safe() {
        let s = "é".repeat(100);
        let out = trim_middle(&s, 30);
        assert!(out.contains("omitted"));
        assert!(out.starts_with('é') && out.ends_with('é'));
        assert_eq!(trim_middle("short", 30), "short");
    }
}
