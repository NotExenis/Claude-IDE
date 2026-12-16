//! The skills library: a skill is a folder with a `SKILL.md` that the Claude CLI
//! discovers in an account's config dir (`<config dir>/skills/<name>/SKILL.md`).
//!
//! This crate has no UI code. It parses and validates skills, ships a bundled set,
//! imports skills from a folder, and syncs the enabled ones into each account's
//! config dir without ever touching skills it did not install.
mod bundled;
mod git;
mod import;
mod suggest;
mod sync;

pub use bundled::bundled;
pub use git::{clone_repo, fetch_skills, find_skill_folders, validate_git_url};
pub use import::{
    import_folder, load_library, read_source, remove_from_library, save_source, save_to_library,
};
pub use suggest::{suggest, Suggestion};
pub use sync::{sync_account, SyncReport};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Written by us and embedded in the binary.
    Bundled,
    /// Added by the user from a folder.
    Imported,
}

/// A parsed, validated skill.
#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub source: Source,
    /// The full `SKILL.md` text.
    pub content: String,
}

impl Skill {
    /// The instructions after the frontmatter block.
    pub fn body(&self) -> &str {
        let text = self.content.trim_start_matches('\u{feff}');
        let Some(rest) = text
            .strip_prefix("---\n")
            .or_else(|| text.strip_prefix("---\r\n"))
        else {
            return text;
        };
        let mut offset = 0;
        for line in rest.split_inclusive('\n') {
            offset += line.len();
            if line.trim_end() == "---" {
                return rest[offset..].trim_start_matches(['\r', '\n']);
            }
        }
        text
    }
}

/// If `text` starts with `/<skill name>`, returns the skill and the rest of the message.
pub fn find_invocation<'a>(skills: &'a [Skill], text: &'a str) -> Option<(&'a Skill, &'a str)> {
    let rest = text.trim_start().strip_prefix('/')?;
    let (name, args) = match rest.split_once(char::is_whitespace) {
        Some((n, a)) => (n, a.trim()),
        None => (rest, ""),
    };
    skills.iter().find(|s| s.name == name).map(|s| (s, args))
}

/// Rewrites a `/skill args` message into a plain prompt that carries the skill's
/// instructions. Needed when the message cannot start the prompt (e.g. it follows a
/// replayed transcript), because the CLI only recognizes slash commands at the start.
pub fn expand_invocation(skills: &[Skill], text: &str) -> Option<String> {
    let (skill, args) = find_invocation(skills, text)?;
    let task = if args.is_empty() {
        "Apply the skill to the current conversation."
    } else {
        args
    };
    Some(format!(
        "Use the following skill (“{}”) for this request.\n\n<skill name=\"{}\">\n{}\n</skill>\n\nRequest: {}",
        skill.name,
        skill.name,
        skill.body().trim(),
        task
    ))
}

#[derive(Debug, thiserror::Error)]
pub enum SkillError {
    #[error("SKILL.md must start with a `---` frontmatter block")]
    NoFrontmatter,
    #[error("frontmatter is missing `{0}`")]
    Missing(&'static str),
    #[error("invalid skill name “{0}”: use lowercase letters, digits and single hyphens (max 64)")]
    BadName(String),
    #[error("the description is too long ({0} characters, max 1024)")]
    LongDescription(usize),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("no SKILL.md found in that folder")]
    NoSkillFile,
    #[error("SKILL.md is too large (max 100 KB)")]
    TooLarge,
}

/// Largest `SKILL.md` we accept.
pub const MAX_SKILL_BYTES: usize = 100 * 1024;

/// Parses and validates a `SKILL.md`, returning the skill with the given source.
pub fn parse_skill(content: &str, source: Source) -> Result<Skill, SkillError> {
    if content.len() > MAX_SKILL_BYTES {
        return Err(SkillError::TooLarge);
    }
    let (name, description) = parse_frontmatter(content)?;
    validate_name(&name)?;
    let n = description.chars().count();
    if n > 1024 {
        return Err(SkillError::LongDescription(n));
    }
    Ok(Skill {
        name,
        description,
        source,
        content: content.to_string(),
    })
}

/// Skill names are folder names, so they must be safe path components.
pub fn validate_name(name: &str) -> Result<(), SkillError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(())
    } else {
        Err(SkillError::BadName(name.to_string()))
    }
}

/// Reads `name` and `description` from the YAML frontmatter. Supports plain scalars,
/// quoted scalars and folded/literal blocks (`>` / `|`), which is all skills use.
fn parse_frontmatter(content: &str) -> Result<(String, String), SkillError> {
    let text = content.trim_start_matches('\u{feff}');
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
        .ok_or(SkillError::NoFrontmatter)?;
    let mut lines = rest.lines().peekable();
    let (mut name, mut description) = (None, None);
    let mut closed = false;
    while let Some(line) = lines.next() {
        if line.trim_end() == "---" {
            closed = true;
            break;
        }
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if line.starts_with(' ') || line.starts_with('\t') {
            continue;
        }
        let key = key.trim();
        let mut value = value.trim().to_string();
        if value == ">" || value == "|" || value == ">-" || value == "|-" {
            let folded = value.starts_with('>');
            let mut parts = Vec::new();
            while let Some(next) = lines.peek() {
                if next.starts_with(' ') || next.starts_with('\t') || next.trim().is_empty() {
                    parts.push(next.trim().to_string());
                    lines.next();
                } else {
                    break;
                }
            }
            value = parts
                .join(if folded { " " } else { "\n" })
                .trim()
                .to_string();
        } else {
            value = unquote(&value);
        }
        match key {
            "name" => name = Some(value),
            "description" => description = Some(value),
            _ => {}
        }
    }
    if !closed {
        return Err(SkillError::NoFrontmatter);
    }
    let name = name
        .filter(|n| !n.is_empty())
        .ok_or(SkillError::Missing("name"))?;
    let description = description
        .filter(|d| !d.is_empty())
        .ok_or(SkillError::Missing("description"))?;
    Ok((name, description))
}

fn unquote(v: &str) -> String {
    let b = v.as_bytes();
    if b.len() >= 2 && (b[0] == b'"' || b[0] == b'\'') && b[b.len() - 1] == b[0] {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

/// Stable 64-bit FNV-1a hash (hex). Used only to detect local edits; the std hasher is
/// not guaranteed stable across Rust versions.
pub(crate) fn content_hash(text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str =
        "---\nname: my-skill\ndescription: Does a thing. Use when asked.\n---\n\n# Body\n";

    #[test]
    fn parses_valid_skill() {
        let s = parse_skill(GOOD, Source::Imported).unwrap();
        assert_eq!(s.name, "my-skill");
        assert_eq!(s.description, "Does a thing. Use when asked.");
    }

    #[test]
    fn parses_quoted_and_folded_values() {
        let t =
            "---\nname: \"a-b\"\ndescription: >\n  first line\n  second line\nother: x\n---\nbody";
        let s = parse_skill(t, Source::Imported).unwrap();
        assert_eq!(s.name, "a-b");
        assert_eq!(s.description, "first line second line");
    }

    #[test]
    fn rejects_bad_input() {
        assert!(matches!(
            parse_skill("# no frontmatter", Source::Imported),
            Err(SkillError::NoFrontmatter)
        ));
        assert!(matches!(
            parse_skill("---\nname: x\n", Source::Imported),
            Err(SkillError::NoFrontmatter)
        ));
        assert!(matches!(
            parse_skill("---\nname: x\n---\n", Source::Imported),
            Err(SkillError::Missing("description"))
        ));
        assert!(parse_skill(
            "---\nname: ../evil\ndescription: d\n---\n",
            Source::Imported
        )
        .is_err());
        assert!(parse_skill("---\nname: Upper\ndescription: d\n---\n", Source::Imported).is_err());
        let long = format!("---\nname: x\ndescription: {}\n---\n", "a".repeat(1025));
        assert!(matches!(
            parse_skill(&long, Source::Imported),
            Err(SkillError::LongDescription(1025))
        ));
    }

    #[test]
    fn name_rules() {
        for ok in ["a", "lang-rust", "x9", "a-b-c"] {
            assert!(validate_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "-a",
            "a-",
            "a--b",
            "A",
            "a_b",
            "a/b",
            "..",
            &"x".repeat(65),
        ] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn body_and_invocation() {
        let s = parse_skill(GOOD, Source::Bundled).unwrap();
        assert_eq!(s.body().trim(), "# Body");
        let skills = vec![s];
        let (found, args) = find_invocation(&skills, "  /my-skill do it now ").unwrap();
        assert_eq!((found.name.as_str(), args), ("my-skill", "do it now"));
        assert!(find_invocation(&skills, "/other x").is_none());
        assert!(find_invocation(&skills, "no slash").is_none());
        let p = expand_invocation(&skills, "/my-skill fix the bug").unwrap();
        assert!(p.contains("# Body") && p.ends_with("Request: fix the bug"));
        assert!(!p.contains("description:"), "frontmatter is not repeated");
        assert!(expand_invocation(&skills, "/my-skill")
            .unwrap()
            .contains("Apply the skill"));
    }

    #[test]
    fn hash_is_stable() {
        assert_eq!(content_hash(""), "cbf29ce484222325");
        assert_ne!(content_hash("a"), content_hash("b"));
    }
}
