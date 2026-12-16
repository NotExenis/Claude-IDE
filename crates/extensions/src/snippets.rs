//! Snippet files (VS Code's JSON format) and turning a snippet body into plain text.
use serde_json::Value;

/// One snippet: type `prefix`, accept it, and `text` is inserted.
#[derive(Debug, Clone, PartialEq)]
pub struct Snippet {
    pub name: String,
    pub prefix: String,
    pub description: String,
    /// The body with tab stops flattened (`${1:name}` becomes `name`).
    pub text: String,
}

const MAX_FILE: usize = 256 * 1024;
const MAX_SNIPPETS: usize = 500;
const MAX_BODY: usize = 8 * 1024;

/// Parses a snippet file:
/// `{ "Name": { "prefix": "fn" | ["a", "b"], "body": "text" | ["line", ...], "description": "..." } }`.
/// A snippet with several prefixes becomes one entry per prefix.
pub fn parse(json: &str) -> Result<Vec<Snippet>, String> {
    if json.len() > MAX_FILE {
        return Err("the snippet file is larger than 256 KB".into());
    }
    let v: Value = serde_json::from_str(json).map_err(|e| format!("not valid JSON: {e}"))?;
    let obj = v
        .as_object()
        .ok_or("a snippet file must be a JSON object")?;
    let mut out = Vec::new();
    for (name, def) in obj {
        let def = def
            .as_object()
            .ok_or_else(|| format!("“{name}” must be an object"))?;
        let prefixes: Vec<String> = match def.get("prefix") {
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|p| p.as_str().map(str::to_owned))
                .collect(),
            _ => return Err(format!("“{name}” needs a prefix")),
        };
        let body = match def.get("body") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
            _ => return Err(format!("“{name}” needs a body")),
        };
        if body.len() > MAX_BODY {
            return Err(format!("“{name}” has a body over 8 KB"));
        }
        let description = def
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .chars()
            .take(200)
            .collect::<String>();
        for prefix in prefixes {
            let ok = !prefix.is_empty()
                && prefix.chars().count() <= 40
                && !prefix.chars().any(|c| c.is_whitespace() || c.is_control());
            if !ok {
                return Err(format!(
                    "“{name}”: a prefix must be 1 to 40 characters without spaces"
                ));
            }
            out.push(Snippet {
                name: name.chars().take(80).collect(),
                prefix,
                description: description.clone(),
                text: expand(&body),
            });
            if out.len() > MAX_SNIPPETS {
                return Err("more than 500 snippets in one file".into());
            }
        }
    }
    Ok(out)
}

/// Flattens snippet syntax: `$1`, `$0` and `$NAME` disappear; `${1:default}` and
/// `${1|a,b|}` become their default / first choice; `\$` is a literal dollar sign.
pub fn expand(body: &str) -> String {
    let chars: Vec<char> = body.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && matches!(chars[i + 1], '$' | '}' | '\\') {
            out.push(chars[i + 1]);
            i += 2;
        } else if c == '$' && i + 1 < chars.len() {
            let n = chars[i + 1];
            if n.is_ascii_alphanumeric() || n == '_' {
                // `$1` or `$NAME`
                i += 2;
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
            } else if n == '{' {
                // `${...}`: find the matching brace
                let mut depth = 1;
                let mut j = i + 2;
                while j < chars.len() && depth > 0 {
                    match chars[j] {
                        '\\' => j += 1,
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    j += 1;
                }
                // An unclosed `${` runs to the end of the body.
                let end = if depth == 0 { j - 1 } else { j };
                let inner: String = chars[i + 2..end].iter().collect();
                if let Some((_, default)) = inner.split_once(':') {
                    out.push_str(&expand(default));
                } else if let Some((_, rest)) = inner.split_once('|') {
                    out.push_str(rest.trim_end_matches('|').split(',').next().unwrap_or(""));
                }
                i = j;
            } else {
                out.push('$');
                i += 1;
            }
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_tab_stops_and_defaults() {
        assert_eq!(expand("fn ${1:name}($2) {\n\t$0\n}"), "fn name() {\n\t\n}");
        assert_eq!(expand("let ${1:x} = ${2:${3:1} + 1};"), "let x = 1 + 1;");
        assert_eq!(expand("a ${1|one,two|} b"), "a one b");
        assert_eq!(expand("cost \\$5 and $TM_FILENAME"), "cost $5 and ");
        assert_eq!(expand("100$ done $"), "100$ done $");
        assert_eq!(expand("${unclosed:oops"), "oops");
    }

    #[test]
    fn parses_vscode_snippet_files() {
        let s = parse(r#"{
            "Function": { "prefix": ["fn", "func"], "body": ["fn ${1:name}() {", "\t$0", "}"], "description": "A function" },
            "Print": { "prefix": "pl", "body": "println!(\"$1\");" }
        }"#)
        .unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].prefix, "fn");
        assert_eq!(s[0].text, "fn name() {\n\t\n}");
        assert_eq!(s[1].prefix, "func");
        assert_eq!(s[2].text, "println!(\"\");");
    }

    #[test]
    fn rejects_bad_snippet_files() {
        assert!(parse("[]").is_err());
        assert!(parse("not json").is_err());
        assert!(parse(r#"{"A": {"body": "x"}}"#).is_err());
        assert!(parse(r#"{"A": {"prefix": "a b", "body": "x"}}"#).is_err());
        assert!(parse(r#"{"A": {"prefix": "a"}}"#).is_err());
        let huge = format!(
            r#"{{"A": {{"prefix": "a", "body": "{}"}}}}"#,
            "x".repeat(9000)
        );
        assert!(parse(&huge).is_err());
    }
}
