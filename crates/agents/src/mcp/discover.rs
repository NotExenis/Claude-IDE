//! Finds MCP servers other programs on this computer are set up with (Claude Desktop, Claude
//! Code, Cursor, VS Code, Windsurf, Gemini CLI), so the user can pick some to add.
//!
//! Read-only: only the MCP part of each file is looked at, nothing is changed, and nothing is
//! added without the user choosing it. Credential files are never opened.
use super::{validate, McpServer, Transport};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// A server found in another program's config.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub server: McpServer,
    /// Which program it came from, e.g. "Cursor".
    pub source: &'static str,
    pub path: PathBuf,
}

/// Where each program keeps its MCP servers: (label, file, JSON key holding the servers).
/// `home` is the user's home folder, `config` the platform config folder (`~/.config` on
/// Linux, `~/Library/Application Support` on macOS, `%APPDATA%` on Windows), `project` the
/// open local folder.
pub fn candidates(
    home: &Path,
    config: &Path,
    project: Option<&Path>,
) -> Vec<(&'static str, PathBuf, &'static str)> {
    let mut list = vec![
        (
            "Claude Desktop",
            config.join("Claude").join("claude_desktop_config.json"),
            "mcpServers",
        ),
        ("Claude Code", home.join(".claude.json"), "mcpServers"),
        (
            "Cursor",
            home.join(".cursor").join("mcp.json"),
            "mcpServers",
        ),
        (
            "VS Code",
            config.join("Code").join("User").join("mcp.json"),
            "servers",
        ),
        (
            "Windsurf",
            home.join(".codeium")
                .join("windsurf")
                .join("mcp_config.json"),
            "mcpServers",
        ),
        (
            "Gemini CLI",
            home.join(".gemini").join("settings.json"),
            "mcpServers",
        ),
    ];
    if let Some(p) = project {
        list.push(("This project", p.join(".mcp.json"), "mcpServers"));
        list.push((
            "This project (Cursor)",
            p.join(".cursor").join("mcp.json"),
            "mcpServers",
        ));
        list.push((
            "This project (VS Code)",
            p.join(".vscode").join("mcp.json"),
            "servers",
        ));
    }
    list
}

/// Files bigger than this are skipped (`~/.claude.json` can grow, but not this much).
const MAX_BYTES: u64 = 8 * 1024 * 1024;

/// Reads every candidate file that exists and returns the servers in them. Blocking file I/O:
/// call it off the UI thread.
pub fn discover(home: &Path, config: &Path, project: Option<&Path>) -> Vec<Found> {
    let mut out = Vec::new();
    for (source, path, key) in candidates(home, config, project) {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_BYTES {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for server in parse_servers(&text, key) {
            out.push(Found {
                server,
                source,
                path: path.clone(),
            });
        }
    }
    out
}

/// The servers under `key` in another program's config. Unknown shapes are skipped.
pub fn parse_servers(text: &str, key: &str) -> Vec<McpServer> {
    let Ok(doc) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(map) = doc.get(key).and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, v) in map {
        let Some(transport) = parse_transport(v) else {
            continue;
        };
        let server = McpServer {
            name: clean_name(name),
            transport,
            enabled: v["disabled"].as_bool() != Some(true),
            trusted: false,
        };
        if validate(&server).is_ok() {
            out.push(server);
        }
    }
    out
}

fn parse_transport(v: &Value) -> Option<Transport> {
    let s = |k: &str| v[k].as_str().map(str::to_owned);
    let pairs = |k: &str| super::pairs_from(&v[k]);
    if let Some(command) = s("command") {
        let args = v["args"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        return Some(Transport::Stdio {
            command,
            args,
            env: pairs("env"),
        });
    }
    // `url` (most), `serverUrl` (Windsurf), `httpUrl` (Gemini, streamable HTTP).
    let url = s("url")
        .or_else(|| s("serverUrl"))
        .or_else(|| s("httpUrl"))?;
    let sse = v["type"].as_str() == Some("sse")
        || (s("httpUrl").is_none()
            && v["type"].is_null()
            && url.trim_end_matches('/').ends_with("/sse"));
    Some(Transport::Http {
        url,
        sse,
        headers: pairs("headers"),
    })
}

/// Makes another program's server name fit ours: other characters become `-`.
fn clean_name(name: &str) -> String {
    let n: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(48)
        .collect();
    n.trim_matches('-').to_owned()
}

/// Whether `found` is already in `list` (the same command or URL, whatever its name).
pub fn already_added(found: &McpServer, list: &[McpServer]) -> bool {
    list.iter().any(|s| s.transport == found.transport)
}

/// `name`, or `name-2`, `name-3`... if that is taken in `list`.
pub fn free_name(name: &str, list: &[McpServer]) -> String {
    let taken = |n: &str| list.iter().any(|s| s.name == n);
    if !taken(name) {
        return name.to_owned();
    }
    (2..)
        .map(|i| {
            let suffix = format!("-{i}");
            let keep = name.len().min(48 - suffix.len());
            format!("{}{suffix}", &name[..keep])
        })
        .find(|n| !taken(n))
        .unwrap_or_else(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_common_shapes() {
        let text = r#"{
          "mcpServers": {
            "fs": {"command": "npx", "args": ["-y", "server-fs", "/tmp"], "env": {"A": "1"}},
            "remote": {"url": "https://x.example/mcp", "headers": {"Authorization": "Bearer t"}},
            "old": {"type": "sse", "url": "https://x.example/events"},
            "guess": {"url": "https://x.example/sse"},
            "wind": {"serverUrl": "https://w.example/mcp"},
            "gem": {"httpUrl": "https://g.example/sse"},
            "my server.v2": {"command": "srv", "disabled": true},
            "broken": {"args": []},
            "bad": 5
          },
          "oauthAccount": {"emailAddress": "ignored"}
        }"#;
        let got = parse_servers(text, "mcpServers");
        let by = |n: &str| got.iter().find(|s| s.name == n).unwrap();
        assert_eq!(got.len(), 7);
        assert!(
            matches!(&by("fs").transport, Transport::Stdio { args, env, .. }
            if args.len() == 3 && env[0] == ("A".into(), "1".into()))
        );
        assert!(
            matches!(&by("remote").transport, Transport::Http { sse: false, headers, .. }
            if headers.len() == 1)
        );
        assert!(matches!(
            by("old").transport,
            Transport::Http { sse: true, .. }
        ));
        assert!(matches!(
            by("guess").transport,
            Transport::Http { sse: true, .. }
        ));
        assert!(matches!(
            by("wind").transport,
            Transport::Http { sse: false, .. }
        ));
        assert!(matches!(
            by("gem").transport,
            Transport::Http { sse: false, .. }
        ));
        let renamed = by("my-server-v2");
        assert!(!renamed.enabled && !renamed.trusted);
    }

    #[test]
    fn vs_code_uses_servers_and_junk_is_empty() {
        let text = r#"{"servers": {"gh": {"type": "http", "url": "https://api.example/mcp/"}}}"#;
        assert_eq!(parse_servers(text, "servers").len(), 1);
        assert!(parse_servers(text, "mcpServers").is_empty());
        assert!(parse_servers("not json", "servers").is_empty());
        assert!(parse_servers("[]", "servers").is_empty());
    }

    #[test]
    fn finds_files_and_skips_missing_ones() {
        let root = std::env::temp_dir().join(format!("mcp-discover-{}", std::process::id()));
        let (home, config, proj) = (root.join("home"), root.join("config"), root.join("proj"));
        std::fs::create_dir_all(home.join(".cursor")).unwrap();
        std::fs::create_dir_all(config.join("Code").join("User")).unwrap();
        std::fs::create_dir_all(&proj).unwrap();
        std::fs::write(
            home.join(".cursor").join("mcp.json"),
            r#"{"mcpServers":{"a":{"command":"x"}}}"#,
        )
        .unwrap();
        std::fs::write(
            config.join("Code").join("User").join("mcp.json"),
            r#"{"servers":{"b":{"url":"http://localhost:9/mcp"}}}"#,
        )
        .unwrap();
        std::fs::write(
            proj.join(".mcp.json"),
            r#"{"mcpServers":{"c":{"command":"y"}}}"#,
        )
        .unwrap();
        let found = discover(&home, &config, Some(&proj));
        let names: Vec<(&str, &str)> = found
            .iter()
            .map(|f| (f.source, f.server.name.as_str()))
            .collect();
        assert_eq!(
            names,
            [("Cursor", "a"), ("VS Code", "b"), ("This project", "c")]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn spots_servers_already_added() {
        let text = r#"{"mcpServers":{"a":{"command":"x"},"b":{"command":"y"}}}"#;
        let found = parse_servers(text, "mcpServers");
        let mut mine = found[0].clone();
        mine.name = "other".into();
        assert!(already_added(&found[0], &[mine]));
        assert!(!already_added(&found[1], &[found[0].clone()]));
        assert_eq!(free_name("b", &found), "b-2");
        assert_eq!(free_name("c", &found), "c");
        let long = "x".repeat(48);
        let mut taken = found[0].clone();
        taken.name = long.clone();
        let n = free_name(&long, &[taken]);
        assert_eq!(n.len(), 48);
        assert!(n.ends_with("-2"));
    }
}

/// Manual check against this computer's real files. Prints names and sources only, never
/// commands' environment or headers: `cargo test -p agents live_scan -- --ignored --nocapture`.
#[cfg(test)]
#[test]
#[ignore]
fn live_scan() {
    let home = std::env::home_dir().unwrap_or_default();
    let config = home.join(".config");
    for f in discover(&home, &config, None) {
        let kind = match f.server.transport {
            Transport::Stdio { .. } => "stdio",
            Transport::Http { sse: true, .. } => "sse",
            Transport::Http { .. } => "http",
        };
        println!("{:<16} {:<28} {kind}", f.source, f.server.name);
    }
}
