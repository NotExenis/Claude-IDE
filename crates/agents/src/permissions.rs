//! What the agent asked to do but was not allowed to, and the rules that keep removals
//! behind an explicit question.
//!
//! The CLI runs headless, so it cannot ask. It denies what is not allowed and reports the
//! denials when the turn ends; the app then asks the user and resumes the session with the
//! answer. Anything that removes files is always denied up front (see `removal_rules`), so
//! even "allow everything" still asks before a deletion.
use serde_json::Value;

/// One tool call the CLI refused.
#[derive(Debug, Clone, PartialEq)]
pub struct Denial {
    pub tool: String,
    /// The command, URL or path the call was about (empty if unknown).
    pub detail: String,
}

impl Denial {
    /// A shell command (not a file edit or a web request).
    pub fn is_shell(&self) -> bool {
        is_shell_tool(&self.tool)
    }

    /// Whether this call deletes something (shell commands only).
    pub fn is_removal(&self) -> bool {
        self.is_shell() && is_removal(&self.detail)
    }

    /// Rule that allows exactly this call for one turn.
    pub fn once_rule(&self) -> String {
        if self.is_shell() && !self.detail.is_empty() && !self.detail.contains(['(', ')', '\n']) {
            format!("{}({})", self.tool, self.detail.trim())
        } else {
            self.tool.clone()
        }
    }

    /// Rule that allows this kind of command from now on, e.g. `Bash(git status:*)`.
    /// `None` when that would be too broad or unclear: chained commands, removals, and
    /// anything that is not a plain shell command.
    pub fn lasting_rule(&self) -> Option<String> {
        if !self.is_shell() {
            return (!self.tool.is_empty()).then(|| self.tool.clone());
        }
        if self.is_removal() {
            return None;
        }
        let prefix = command_prefix(&self.detail)?;
        Some(format!("{}({prefix}:*)", self.tool))
    }
}

fn is_shell_tool(tool: &str) -> bool {
    matches!(tool, "Bash" | "PowerShell")
}

/// The words a rule should match: the program, plus its subcommand for tools that have them.
fn command_prefix(command: &str) -> Option<String> {
    let c = command.trim();
    if c.is_empty() || c.contains(['\n', ';', '&', '|', '<', '>', '`', '$', '(', ')', '*']) {
        return None;
    }
    let mut words = c.split_whitespace();
    let program = words.next()?;
    if program.starts_with('-') || program.contains(['"', '\'']) {
        return None;
    }
    const SUBCOMMAND_TOOLS: &[&str] = &[
        "git",
        "cargo",
        "npm",
        "pnpm",
        "yarn",
        "docker",
        "kubectl",
        "go",
        "dotnet",
        "pip",
        "gh",
        "rustup",
        "bun",
        "deno",
        "composer",
        "bundle",
        "gradle",
        "mvn",
        "terraform",
    ];
    if SUBCOMMAND_TOOLS.contains(&program) {
        if let Some(sub) = words.next().filter(|w| {
            w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !w.starts_with('-')
        }) {
            return Some(format!("{program} {sub}"));
        }
    }
    Some(program.to_string())
}

/// Whether a shell command removes files or folders (or can). Errs on the side of asking.
pub fn is_removal(command: &str) -> bool {
    const WORDS: &[&str] = &[
        "rm",
        "rmdir",
        "unlink",
        "shred",
        "del",
        "erase",
        "rd",
        "ri",
        "remove-item",
        "trash",
        "trash-put",
        "gio",
    ];
    let words: Vec<String> = command
        .split(|c: char| c.is_whitespace() || ";&|()`<>".contains(c))
        .map(|w| w.trim_matches(['"', '\'']).to_lowercase())
        .filter(|w| !w.is_empty())
        .collect();
    let base = |w: &str| {
        w.rsplit(['/', '\\'])
            .next()
            .unwrap_or(w)
            .trim_end_matches(".exe")
            .to_string()
    };
    words.iter().enumerate().any(|(i, w)| {
        let b = base(w);
        WORDS.contains(&b.as_str())
            || w == "-delete"
            || w.contains("[io.file]::delete")
            || w.contains("[io.directory]::delete")
            || (b == "git" && words.get(i + 1).is_some_and(|n| n == "rm" || n == "clean"))
    })
}

/// Whether an allow rule such as `Bash(rm:*)` would permit removals.
pub fn is_removal_rule(rule: &str) -> bool {
    let Some((tool, inner)) = rule.split_once('(') else {
        return false;
    };
    is_shell_tool(tool)
        && is_removal(
            inner
                .trim_end_matches(')')
                .trim_end_matches(":*")
                .trim_end_matches('*'),
        )
}

/// Deny rules passed to the CLI so removals are never silently allowed.
pub fn removal_rules() -> Vec<String> {
    let mut rules = Vec::new();
    for tool in ["Bash", "PowerShell"] {
        for p in [
            "rm:*",
            "* rm *",
            "* rm",
            "rmdir:*",
            "* rmdir *",
            "unlink:*",
            "shred:*",
            "del:*",
            "erase:*",
            "rd:*",
            "Remove-Item:*",
            "* Remove-Item *",
            "ri:*",
            "*-delete*",
            "git clean:*",
            "git rm:*",
            "trash:*",
            "trash-put:*",
        ] {
            rules.push(format!("{tool}({p})"));
        }
    }
    rules
}

/// The denials listed in a `result` line of the CLI's stream.
pub(crate) fn parse_denials(result: &Value) -> Vec<Denial> {
    result["permission_denials"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let tool = d["tool_name"].as_str()?.to_owned();
            let input = &d["tool_input"];
            let detail = ["command", "url", "file_path", "path", "query"]
                .iter()
                .find_map(|k| input[*k].as_str())
                .unwrap_or("")
                .to_owned();
            Some(Denial { tool, detail })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bash(c: &str) -> Denial {
        Denial {
            tool: "Bash".into(),
            detail: c.into(),
        }
    }

    #[test]
    fn spots_removals() {
        for c in [
            "rm a.txt",
            "rm -rf build",
            "cd x && rm y",
            "/bin/rm a",
            "find . -name '*.o' -delete",
            "git clean -fd",
            "git rm a",
            "Remove-Item -Recurse foo",
            "del foo.txt",
            "sudo rm -r /tmp/x",
            "ls | xargs rm",
        ] {
            assert!(is_removal(c), "{c}");
        }
        for c in [
            "ls -la",
            "cargo build",
            "git status",
            "terraform plan",
            "echo hi",
        ] {
            assert!(!is_removal(c), "{c}");
        }
    }

    #[test]
    fn removal_rules_are_recognised_and_never_lasting() {
        assert!(is_removal_rule("Bash(rm:*)"));
        assert!(is_removal_rule("PowerShell(Remove-Item:*)"));
        assert!(!is_removal_rule("Bash(git status:*)"));
        assert!(!is_removal_rule("WebFetch"));
        assert_eq!(bash("rm a").lasting_rule(), None);
        assert!(bash("rm a").is_removal());
    }

    #[test]
    fn lasting_rules_are_narrow() {
        assert_eq!(
            bash("git status -s").lasting_rule().as_deref(),
            Some("Bash(git status:*)")
        );
        assert_eq!(
            bash("make test").lasting_rule().as_deref(),
            Some("Bash(make:*)")
        );
        assert_eq!(
            bash("cargo build --release").lasting_rule().as_deref(),
            Some("Bash(cargo build:*)")
        );
        assert_eq!(bash("ls && curl x").lasting_rule(), None);
        assert_eq!(bash("echo $(whoami)").lasting_rule(), None);
        let web = Denial {
            tool: "WebFetch".into(),
            detail: "https://x.y".into(),
        };
        assert_eq!(web.lasting_rule().as_deref(), Some("WebFetch"));
    }

    #[test]
    fn once_rule_is_exact() {
        assert_eq!(bash("git status").once_rule(), "Bash(git status)");
        assert_eq!(bash("echo (x)").once_rule(), "Bash");
    }

    #[test]
    fn reads_denials_from_a_result() {
        let v: Value = serde_json::from_str(
            r#"{"type":"result","permission_denials":[{"tool_name":"Bash","tool_use_id":"t","tool_input":{"command":"rm victim.txt","description":"d"}}]}"#,
        )
        .unwrap();
        let d = parse_denials(&v);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].detail, "rm victim.txt");
        assert!(d[0].is_removal());
    }
}
