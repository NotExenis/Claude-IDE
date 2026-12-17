//! MCP servers the user added in the app, and the config file handed to the Claude CLI.
//!
//! The app never talks to an MCP server itself: it writes the servers into a JSON file in
//! the format of `claude --mcp-config` and the CLI starts and calls them. Servers an account
//! set up on its own (`claude mcp add`) keep working; this list comes on top of them.
use serde_json::{json, Map, Value};
use std::path::Path;

pub mod discover;

/// How the CLI reaches a server.
#[derive(Debug, Clone, PartialEq)]
pub enum Transport {
    /// A local program spoken to over stdin/stdout.
    Stdio {
        command: String,
        args: Vec<String>,
        /// Extra environment variables for the program.
        env: Vec<(String, String)>,
    },
    /// A server reached over HTTP (streamable HTTP, or SSE for older servers).
    Http {
        url: String,
        sse: bool,
        headers: Vec<(String, String)>,
    },
}

/// One MCP server in the app's list.
#[derive(Debug, Clone, PartialEq)]
pub struct McpServer {
    /// Unique name; Claude calls its tools `mcp__<name>__<tool>`.
    pub name: String,
    pub transport: Transport,
    pub enabled: bool,
    /// Let the agent use every tool of this server without asking.
    pub trusted: bool,
}

impl McpServer {
    /// The allow rule that covers every tool of this server.
    pub fn allow_rule(&self) -> String {
        format!("mcp__{}", self.name)
    }

    /// Short description for lists: the command line or the URL.
    pub fn summary(&self) -> String {
        match &self.transport {
            Transport::Stdio { command, args, .. } => std::iter::once(command.as_str())
                .chain(args.iter().map(String::as_str))
                .map(quote_word)
                .collect::<Vec<_>>()
                .join(" "),
            Transport::Http { url, sse, .. } => {
                if *sse {
                    format!("{url} (SSE)")
                } else {
                    url.clone()
                }
            }
        }
    }
}

/// Checks a server name: letters, digits, `-` and `_`, up to 48 characters.
pub fn validate_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        Err("Give the server a name.")
    } else if name.len() > 48 {
        Err("Use a name of at most 48 characters.")
    } else if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Err("Use only letters, digits, - and _ in the name.")
    } else {
        Ok(())
    }
}

/// Checks a server's details before it is added.
pub fn validate(server: &McpServer) -> Result<(), &'static str> {
    validate_name(&server.name)?;
    match &server.transport {
        Transport::Stdio { command, env, .. } => {
            if command.is_empty() {
                return Err("Enter the command that starts the server.");
            }
            if command.starts_with('-') {
                return Err("The command cannot start with '-'.");
            }
            if env.iter().any(|(k, _)| !valid_env_key(k)) {
                return Err("Environment variable names use letters, digits and _ only.");
            }
        }
        Transport::Http { url, headers, .. } => {
            if !(url.starts_with("https://") || url.starts_with("http://")) || url.contains(' ') {
                return Err("Enter an http:// or https:// address.");
            }
            if headers
                .iter()
                .any(|(k, _)| k.is_empty() || !k.chars().all(|c| c.is_ascii_graphic() && c != ':'))
            {
                return Err("Header names cannot contain spaces or ':'.");
            }
        }
    }
    Ok(())
}

fn valid_env_key(k: &str) -> bool {
    !k.is_empty()
        && !k.starts_with(|c: char| c.is_ascii_digit())
        && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The `{"mcpServers": {...}}` document for `claude --mcp-config`, with the enabled servers.
pub fn claude_config(servers: &[McpServer]) -> String {
    let mut map = Map::new();
    for s in servers.iter().filter(|s| s.enabled) {
        map.insert(s.name.clone(), entry(&s.transport));
    }
    json!({ "mcpServers": map }).to_string()
}

/// One server in the shape both Claude's config and our saved list use.
fn entry(t: &Transport) -> Value {
    match t {
        Transport::Stdio { command, args, env } => json!({
            "type": "stdio",
            "command": command,
            "args": args,
            "env": pairs(env),
        }),
        Transport::Http { url, sse, headers } => {
            let kind = if *sse { "sse" } else { "http" };
            json!({ "type": kind, "url": url, "headers": pairs(headers) })
        }
    }
}

/// Writes the config for `--mcp-config`, readable by the owner only (it may hold tokens the
/// user put in environment variables or headers). Atomic: a run never reads half a file.
pub fn write_claude_config(path: &Path, servers: &[McpServer]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    // The mode only applies to a new file, so never reuse a leftover one.
    let _ = std::fs::remove_file(&tmp);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    {
        use std::io::Write;
        let mut f = opts.open(&tmp)?;
        f.write_all(claude_config(servers).as_bytes())?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

fn pairs(list: &[(String, String)]) -> Value {
    Value::Object(
        list.iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect(),
    )
}

fn pairs_from(v: &Value) -> Vec<(String, String)> {
    v.as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default()
}

/// The list as JSON, for saving in the app's settings.
pub fn to_json(servers: &[McpServer]) -> String {
    let list: Vec<Value> = servers
        .iter()
        .map(|s| {
            let mut v = entry(&s.transport);
            v["name"] = json!(s.name);
            v["enabled"] = json!(s.enabled);
            v["trusted"] = json!(s.trusted);
            v
        })
        .collect();
    Value::Array(list).to_string()
}

/// Reads a list saved by `to_json`. Entries that are malformed or fail `validate` are
/// skipped, as are repeated names.
pub fn from_json(text: &str) -> Vec<McpServer> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut out: Vec<McpServer> = Vec::new();
    for v in items {
        let str_of = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        let transport = match v["type"].as_str() {
            Some("stdio") => Transport::Stdio {
                command: str_of("command"),
                args: v["args"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default(),
                env: pairs_from(&v["env"]),
            },
            Some(t @ ("http" | "sse")) => Transport::Http {
                url: str_of("url"),
                sse: t == "sse",
                headers: pairs_from(&v["headers"]),
            },
            _ => continue,
        };
        let server = McpServer {
            name: str_of("name"),
            transport,
            enabled: v["enabled"].as_bool().unwrap_or(true),
            trusted: v["trusted"].as_bool().unwrap_or(false),
        };
        if validate(&server).is_ok() && !out.iter().any(|s| s.name == server.name) {
            out.push(server);
        }
    }
    out
}

/// Splits a command line into words: whitespace separates, single and double quotes group,
/// a backslash escapes the next character (outside single quotes). Nothing is expanded.
pub fn split_command(line: &str) -> Result<Vec<String>, &'static str> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(x) => cur.push(x),
                        None => return Err("A quote is not closed."),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(x @ ('"' | '\\')) => cur.push(x),
                            Some(x) => {
                                cur.push('\\');
                                cur.push(x);
                            }
                            None => return Err("A quote is not closed."),
                        },
                        Some(x) => cur.push(x),
                        None => return Err("A quote is not closed."),
                    }
                }
            }
            '\\' => {
                in_word = true;
                if let Some(x) = chars.next() {
                    cur.push(x);
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    Ok(words)
}

/// Parses `KEY=value` (or, with `sep = ':'`, `Name: value`) lines; blank lines are skipped.
pub fn parse_pairs(text: &str, sep: char) -> Result<Vec<(String, String)>, &'static str> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((k, v)) = line.split_once(sep) else {
            return Err(if sep == '=' {
                "Write one KEY=value per line."
            } else {
                "Write one Name: value per line."
            });
        };
        out.push((k.trim().to_owned(), v.trim().to_owned()));
    }
    Ok(out)
}

fn quote_word(w: &str) -> String {
    if !w.is_empty() && !w.contains(|c: char| c.is_whitespace() || "'\"\\".contains(c)) {
        w.to_owned()
    } else {
        format!("'{}'", w.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio(name: &str) -> McpServer {
        McpServer {
            name: name.into(),
            transport: Transport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@scope/server".into(), "/a b".into()],
                env: vec![("TOKEN".into(), "x".into())],
            },
            enabled: true,
            trusted: false,
        }
    }

    #[test]
    fn names_are_checked() {
        assert!(validate_name("github_2-x").is_ok());
        let long = "x".repeat(49);
        for bad in ["", "a b", "a.b", "ä", long.as_str()] {
            assert!(validate_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn details_are_checked() {
        let mut s = stdio("a");
        assert!(validate(&s).is_ok());
        s.transport = Transport::Stdio {
            command: "--evil".into(),
            args: vec![],
            env: vec![],
        };
        assert!(validate(&s).is_err());
        s.transport = Transport::Stdio {
            command: "x".into(),
            args: vec![],
            env: vec![("1A".into(), "v".into())],
        };
        assert!(validate(&s).is_err());
        s.transport = Transport::Http {
            url: "ftp://x".into(),
            sse: false,
            headers: vec![],
        };
        assert!(validate(&s).is_err());
        s.transport = Transport::Http {
            url: "https://x/mcp".into(),
            sse: false,
            headers: vec![("Bad Name".into(), "v".into())],
        };
        assert!(validate(&s).is_err());
    }

    #[test]
    fn claude_config_has_only_enabled_servers() {
        let mut off = stdio("off");
        off.enabled = false;
        let web = McpServer {
            name: "web".into(),
            transport: Transport::Http {
                url: "https://example.com/mcp".into(),
                sse: true,
                headers: vec![("Authorization".into(), "Bearer t".into())],
            },
            enabled: true,
            trusted: true,
        };
        let v: Value = serde_json::from_str(&claude_config(&[stdio("fs"), off, web])).unwrap();
        let m = v["mcpServers"].as_object().unwrap();
        assert_eq!(m.len(), 2);
        assert_eq!(m["fs"]["command"], "npx");
        assert_eq!(m["fs"]["args"][2], "/a b");
        assert_eq!(m["fs"]["env"]["TOKEN"], "x");
        assert_eq!(m["web"]["type"], "sse");
        assert_eq!(m["web"]["headers"]["Authorization"], "Bearer t");
    }

    #[test]
    fn list_round_trips_and_skips_bad_entries() {
        let mut web = stdio("web");
        web.transport = Transport::Http {
            url: "http://localhost:3000/mcp".into(),
            sse: false,
            headers: vec![],
        };
        web.trusted = true;
        web.enabled = false;
        let list = vec![stdio("fs"), web];
        assert_eq!(from_json(&to_json(&list)), list);
        let messy = r#"[{"type":"stdio","name":"ok","command":"x"},
            {"type":"stdio","name":"ok","command":"y"},
            {"type":"pipe","name":"p"},
            {"type":"stdio","name":"bad name","command":"x"}, 7]"#;
        let got = from_json(messy);
        assert_eq!(got.len(), 1);
        assert!(got[0].enabled && !got[0].trusted);
        assert!(from_json("not json").is_empty());
    }

    #[test]
    fn splits_command_lines() {
        assert_eq!(
            split_command(r#"npx -y "@a/b c" 'd "e"' f\ g"#).unwrap(),
            ["npx", "-y", "@a/b c", "d \"e\"", "f g"]
        );
        assert_eq!(split_command(r#"a "" b"#).unwrap(), ["a", "", "b"]);
        assert!(split_command("a 'b").is_err());
        assert!(split_command("  ").unwrap().is_empty());
    }

    #[test]
    fn summary_quotes_words_that_need_it() {
        assert_eq!(stdio("x").summary(), "npx -y @scope/server '/a b'");
        let words = split_command(&stdio("x").summary()).unwrap();
        assert_eq!(words[3], "/a b");
    }

    #[test]
    fn parses_pairs() {
        assert_eq!(
            parse_pairs("A=1\n\n B = x=y \n", '=').unwrap(),
            [("A".into(), "1".into()), ("B".into(), "x=y".into())]
        );
        assert_eq!(
            parse_pairs("Authorization: Bearer a:b", ':').unwrap(),
            [("Authorization".into(), "Bearer a:b".into())]
        );
        assert!(parse_pairs("nope", '=').is_err());
    }

    #[cfg(unix)]
    #[test]
    fn config_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("mcp-test-{}", std::process::id()));
        let path = dir.join("claude.json");
        write_claude_config(&path, &[stdio("fs")]).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(std::fs::read_to_string(&path)
            .unwrap()
            .contains("mcpServers"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
