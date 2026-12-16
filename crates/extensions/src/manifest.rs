//! `extension.toml`: what an extension is, what it adds and what it is allowed to do.
use serde::{Deserialize, Serialize};

/// The extension API version this app implements.
pub const SUPPORTED_API: u32 = 1;

/// A capability an extension's WASM code must ask for. The user approves the list at
/// install time and the host enforces it on every call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    /// Show a short message in the app.
    #[serde(rename = "ui.notify")]
    UiNotify,
    /// Read the text and path of the document being edited.
    #[serde(rename = "editor.read")]
    EditorRead,
    /// Insert text into the document being edited.
    #[serde(rename = "editor.edit")]
    EditorEdit,
    /// Read files inside the open workspace folder.
    #[serde(rename = "workspace.read")]
    WorkspaceRead,
    /// Create or overwrite files inside the open workspace folder.
    #[serde(rename = "workspace.write")]
    WorkspaceWrite,
    /// Offer code completions.
    #[serde(rename = "completions")]
    Completions,
    /// Provide commands (command picker, explorer menu).
    #[serde(rename = "commands")]
    Commands,
}

/// How much trust a permission asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Low,
    Medium,
    High,
}

impl Permission {
    /// The name used in `extension.toml`.
    pub fn name(self) -> &'static str {
        match self {
            Permission::UiNotify => "ui.notify",
            Permission::EditorRead => "editor.read",
            Permission::EditorEdit => "editor.edit",
            Permission::WorkspaceRead => "workspace.read",
            Permission::WorkspaceWrite => "workspace.write",
            Permission::Completions => "completions",
            Permission::Commands => "commands",
        }
    }

    /// Plain-words description for the review screen.
    pub fn describe(self) -> &'static str {
        match self {
            Permission::UiNotify => "Show short messages in the app",
            Permission::EditorRead => "Read the text of the file you are editing",
            Permission::EditorEdit => "Insert text into the file you are editing",
            Permission::WorkspaceRead => "Read any file inside the folder you have open",
            Permission::WorkspaceWrite => {
                "Create and overwrite files inside the folder you have open"
            }
            Permission::Completions => "Offer code completions while you type",
            Permission::Commands => "Add commands to the command picker and the explorer menu",
        }
    }

    pub fn risk(self) -> Risk {
        match self {
            Permission::UiNotify | Permission::Completions | Permission::Commands => Risk::Low,
            Permission::EditorRead | Permission::EditorEdit | Permission::WorkspaceRead => {
                Risk::Medium
            }
            Permission::WorkspaceWrite => Risk::High,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeContribution {
    pub name: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SnippetContribution {
    /// Language name as the editor knows it (`rust`, `python`, ...), or `*` for all.
    pub language: String,
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommandContribution {
    /// Must start with the extension id and a dot.
    pub id: String,
    pub title: String,
    /// Where it appears: `palette` and/or `explorer`.
    #[serde(default)]
    pub menus: Vec<String>,
    /// For the explorer menu: `any` (default), `file`, `dir` or `ext:<extension>`.
    #[serde(default)]
    pub when: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CompletionContribution {
    /// Languages the module completes for (`*` for all).
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Contributes {
    #[serde(default)]
    pub themes: Vec<ThemeContribution>,
    #[serde(default)]
    pub snippets: Vec<SnippetContribution>,
    #[serde(default)]
    pub commands: Vec<CommandContribution>,
    #[serde(default)]
    pub completions: Option<CompletionContribution>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WasmSection {
    /// Path of the `.wasm` file inside the extension folder.
    pub module: String,
    #[serde(default)]
    pub permissions: Vec<Permission>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// `publisher.name`, lowercase letters, digits and hyphens.
    pub id: String,
    pub name: String,
    /// `major.minor.patch`.
    pub version: String,
    #[serde(default)]
    pub description: String,
    pub author: String,
    #[serde(default)]
    pub license: String,
    /// The extension API version it was written for.
    pub api: u32,
    #[serde(default)]
    pub contributes: Contributes,
    #[serde(default)]
    pub wasm: Option<WasmSection>,
}

impl Manifest {
    /// Parses and checks `extension.toml` text. All problems are returned together.
    pub fn parse(text: &str) -> Result<Manifest, Vec<String>> {
        let m: Manifest = toml::from_str(text).map_err(|e| vec![format!("extension.toml: {e}")])?;
        let problems = m.validate();
        if problems.is_empty() {
            Ok(m)
        } else {
            Err(problems)
        }
    }

    /// Permissions the module asks for (none without a module).
    pub fn permissions(&self) -> Vec<Permission> {
        self.wasm
            .as_ref()
            .map(|w| w.permissions.clone())
            .unwrap_or_default()
    }

    /// Everything wrong with the manifest itself (files are checked elsewhere).
    pub fn validate(&self) -> Vec<String> {
        let mut e = Vec::new();
        if !valid_id(&self.id) {
            e.push(format!(
                "id “{}” is not valid: use publisher.name with lowercase letters, digits and hyphens",
                self.id
            ));
        }
        if !text_ok(&self.name, 1, 60) {
            e.push("name must be 1 to 60 characters".into());
        }
        if !valid_version(&self.version) {
            e.push(format!("version “{}” must look like 1.2.3", self.version));
        }
        if !text_ok(&self.author, 1, 80) {
            e.push("author must be 1 to 80 characters".into());
        }
        if self.description.chars().count() > 300 || self.description.chars().any(char::is_control)
        {
            e.push("description must be at most 300 characters on one line".into());
        }
        if self.license.chars().count() > 60 {
            e.push("license is too long".into());
        }
        if self.api != SUPPORTED_API {
            e.push(format!(
                "this extension targets API {}, but this app supports API {SUPPORTED_API}",
                self.api
            ));
        }
        let c = &self.contributes;
        if c.themes.len() > 20 || c.snippets.len() > 50 || c.commands.len() > 50 {
            e.push("too many contributions (max 20 themes, 50 snippet files, 50 commands)".into());
        }
        for t in &c.themes {
            if !text_ok(&t.name, 1, 60) {
                e.push(format!(
                    "theme name “{}” must be 1 to 60 characters",
                    t.name
                ));
            }
        }
        for s in &c.snippets {
            if !valid_language(&s.language) {
                e.push(format!("snippet language “{}” is not valid", s.language));
            }
        }
        let mut seen = std::collections::HashSet::new();
        for cmd in &c.commands {
            if !cmd.id.starts_with(&format!("{}.", self.id)) || !valid_command_id(&cmd.id) {
                e.push(format!(
                    "command id “{}” must start with “{}.” and use only letters, digits, dots, hyphens and underscores",
                    cmd.id, self.id
                ));
            }
            if !seen.insert(cmd.id.clone()) {
                e.push(format!("command id “{}” is used twice", cmd.id));
            }
            if !text_ok(&cmd.title, 1, 80) {
                e.push(format!(
                    "command “{}” needs a title of 1 to 80 characters",
                    cmd.id
                ));
            }
            for m in &cmd.menus {
                if m != "palette" && m != "explorer" {
                    e.push(format!(
                        "command “{}”: unknown menu “{m}” (use palette or explorer)",
                        cmd.id
                    ));
                }
            }
            if let Some(w) = &cmd.when {
                if !valid_when(w) {
                    e.push(format!(
                        "command “{}”: `when` must be any, file, dir or ext:<extension>",
                        cmd.id
                    ));
                }
            }
        }
        if let Some(comp) = &c.completions {
            if comp.languages.is_empty() || comp.languages.iter().any(|l| !valid_language(l)) {
                e.push("completions.languages must list valid language names".into());
            }
        }
        match &self.wasm {
            None => {
                if !c.commands.is_empty() || c.completions.is_some() {
                    e.push("commands and completions need a [wasm] module".into());
                }
            }
            Some(w) => {
                if !relative_name_ok(&w.module) || !w.module.ends_with(".wasm") {
                    e.push(format!(
                        "wasm.module “{}” must be a relative path to a .wasm file",
                        w.module
                    ));
                }
                let mut p = w.permissions.clone();
                p.sort_by_key(|x| x.name());
                p.dedup();
                if p.len() != w.permissions.len() {
                    e.push("wasm.permissions lists a permission twice".into());
                }
                if !c.commands.is_empty() && !w.permissions.contains(&Permission::Commands) {
                    e.push("commands need the `commands` permission".into());
                }
                if c.completions.is_some() && !w.permissions.contains(&Permission::Completions) {
                    e.push("completions need the `completions` permission".into());
                }
            }
        }
        e
    }
}

fn text_ok(s: &str, min: usize, max: usize) -> bool {
    let n = s.chars().count();
    n >= min && n <= max && !s.chars().any(char::is_control) && s.trim() == s
}

fn segment_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 32
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `publisher.name`, both parts lowercase letters, digits and hyphens.
pub fn valid_id(id: &str) -> bool {
    match id.split_once('.') {
        Some((a, b)) => segment_ok(a) && segment_ok(b),
        None => false,
    }
}

fn valid_version(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    v.len() <= 40
        && parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
}

fn valid_language(l: &str) -> bool {
    l == "*"
        || (!l.is_empty()
            && l.len() <= 32
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'))
}

fn valid_command_id(id: &str) -> bool {
    id.len() <= 80
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn valid_when(w: &str) -> bool {
    matches!(w, "any" | "file" | "dir")
        || w.strip_prefix("ext:").is_some_and(|e| {
            !e.is_empty() && e.len() <= 16 && e.bytes().all(|b| b.is_ascii_alphanumeric())
        })
}

/// A relative path with safe characters and no `..` (extension folders are copied verbatim).
pub fn relative_name_ok(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 120
        && !p.starts_with('/')
        && !p.ends_with('/')
        && p.split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != ".." && !seg.starts_with('.'))
        && p.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
id = "acme.ocean"
name = "Ocean"
version = "1.2.0"
author = "Acme"
api = 1
description = "A calm theme."

[contributes]
themes = [{ name = "Ocean Dark", file = "themes/ocean.json" }]
snippets = [{ language = "rust", file = "snippets/rust.json" }]
commands = [{ id = "acme.ocean.hello", title = "Say hello", menus = ["palette", "explorer"], when = "ext:rs" }]
completions = { languages = ["rust"] }

[wasm]
module = "ext.wasm"
permissions = ["ui.notify", "completions", "commands"]
"#;

    #[test]
    fn parses_a_good_manifest() {
        let m = Manifest::parse(GOOD).unwrap();
        assert_eq!(m.id, "acme.ocean");
        assert_eq!(m.permissions().len(), 3);
        assert_eq!(m.contributes.commands[0].when.as_deref(), Some("ext:rs"));
    }

    #[test]
    fn rejects_unknown_fields_and_bad_values() {
        assert!(Manifest::parse(
            "id = \"a.b\"\nname=\"x\"\nversion=\"1.0.0\"\nauthor=\"y\"\napi=1\nsurprise=1"
        )
        .is_err());
        let bad = GOOD
            .replace("acme.ocean\"\nname", "Acme Ocean\"\nname")
            .replace("1.2.0", "one");
        let errs = Manifest::parse(&bad).unwrap_err();
        assert!(
            errs.iter().any(|e| e.contains("id")) && errs.iter().any(|e| e.contains("version")),
            "{errs:?}"
        );
        let future = GOOD.replace("api = 1", "api = 2");
        assert!(Manifest::parse(&future).unwrap_err()[0].contains("API 2"));
    }

    #[test]
    fn commands_and_completions_need_a_module_and_permissions() {
        let no_perm = GOOD.replace(
            "permissions = [\"ui.notify\", \"completions\", \"commands\"]",
            "permissions = [\"ui.notify\"]",
        );
        let errs = Manifest::parse(&no_perm).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("`commands` permission")));
        assert!(errs.iter().any(|e| e.contains("`completions` permission")));
        let no_wasm = GOOD.split("[wasm]").next().unwrap();
        assert!(Manifest::parse(no_wasm)
            .unwrap_err()
            .iter()
            .any(|e| e.contains("need a [wasm]")));
        let wrong_prefix = GOOD.replace("acme.ocean.hello", "other.thing.hello");
        assert!(Manifest::parse(&wrong_prefix).is_err());
    }

    #[test]
    fn ids_paths_and_permissions() {
        assert!(valid_id("acme.ocean") && valid_id("a-b.c1"));
        for bad in ["ocean", "Acme.ocean", "a..b", ".a", "a.", "a.-b", "a.b.c"] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert!(relative_name_ok("themes/ocean.json") && relative_name_ok("a b.wasm"));
        for bad in [
            "../x", "/abs", "a//b", ".hidden", "a/.b", "a\\b", "x/", "", "a/../b", "é.json",
        ] {
            assert!(!relative_name_ok(bad), "{bad:?}");
        }
        assert!(Permission::WorkspaceWrite.risk() > Permission::EditorRead.risk());
        for p in [
            Permission::UiNotify,
            Permission::EditorEdit,
            Permission::Commands,
        ] {
            assert!(!p.describe().is_empty());
            let t = toml::to_string(&WasmSection {
                module: "a.wasm".into(),
                permissions: vec![p],
            })
            .unwrap();
            assert!(t.contains(p.name()), "{t}");
        }
    }
}
