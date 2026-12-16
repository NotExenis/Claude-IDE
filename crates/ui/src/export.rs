//! Exporting a chat as a Markdown file.
use store::{Message, Role};

/// The chat as Markdown: a title, then each turn under a bold speaker name. Tool calls
/// are listed as short bullet lines and account switches as quoted notes.
pub fn chat_to_markdown(title: &str, messages: &[Message]) -> String {
    let mut out = format!("# {}\n", title.trim().replace('\n', " "));
    let mut in_tools = false;
    for m in messages {
        if m.role != Role::Tool {
            in_tools = false;
        }
        match m.role {
            Role::User => out.push_str(&format!("\n**You**\n\n{}\n", m.content.trim())),
            Role::Assistant => {
                let who = m.account_name.as_deref().unwrap_or("Assistant");
                out.push_str(&format!("\n**{who}**\n\n{}\n", m.content.trim()));
            }
            Role::Note => out.push_str(&format!("\n> {}\n", m.content.trim())),
            Role::Tool => {
                if !in_tools {
                    out.push('\n');
                    in_tools = true;
                }
                out.push_str(&format!("- `{}`\n", m.content.trim().replace('`', "'")));
            }
        }
    }
    out
}

/// A file name for a chat: letters, digits, spaces, `-` and `_` only; at most 60
/// characters; never empty.
pub fn export_file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                ' '
            }
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let mut name: String = words.join("-").chars().take(60).collect();
    if name.is_empty() {
        name = "chat".into();
    }
    format!("{name}.md")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(role: Role, content: &str, account: Option<&str>) -> Message {
        Message {
            id: 0,
            chat_id: 1,
            role,
            content: content.into(),
            account_id: None,
            account_name: account.map(str::to_owned),
        }
    }

    #[core::prelude::v1::test]
    fn renders_turns_notes_and_tools() {
        let md = chat_to_markdown(
            "Fix the bug",
            &[
                msg(Role::User, "why does it crash?", None),
                msg(Role::Tool, "Read src/main.rs", None),
                msg(Role::Tool, "Edit src/main.rs", None),
                msg(Role::Assistant, "A null pointer.", Some("work")),
                msg(Role::Note, "Continued on “home” (previously “work”)", None),
            ],
        );
        assert_eq!(
            md,
            "# Fix the bug\n\n**You**\n\nwhy does it crash?\n\n- `Read src/main.rs`\n- `Edit src/main.rs`\n\n**work**\n\nA null pointer.\n\n> Continued on “home” (previously “work”)\n"
        );
    }

    #[core::prelude::v1::test]
    fn file_names_are_safe() {
        assert_eq!(export_file_name("Fix the bug!"), "Fix-the-bug.md");
        assert_eq!(export_file_name("../../etc/passwd"), "etc-passwd.md");
        assert_eq!(export_file_name("???"), "chat.md");
        assert!(export_file_name(&"x".repeat(200)).len() <= 63);
    }
}
