//! Theme files: a shape check only (the app loads them for real and reports what it
//! cannot use). Nothing here can run code; it is colors and names.
use serde_json::Value;

const MAX_FILE: usize = 256 * 1024;

/// Checks a theme file and returns the names of the themes in it.
/// The format is the app's own: `{ "name": "Set", "themes": [ { "name", "mode", "colors": {...} } ] }`.
pub fn validate(json: &str) -> Result<Vec<String>, String> {
    if json.len() > MAX_FILE {
        return Err("the theme file is larger than 256 KB".into());
    }
    let v: Value = serde_json::from_str(json).map_err(|e| format!("not valid JSON: {e}"))?;
    let themes = v
        .get("themes")
        .and_then(Value::as_array)
        .ok_or("a theme file needs a \"themes\" list")?;
    if themes.is_empty() || themes.len() > 10 {
        return Err("a theme file holds 1 to 10 themes".into());
    }
    let mut names = Vec::new();
    for t in themes {
        let name = t
            .get("name")
            .and_then(Value::as_str)
            .filter(|n| (1..=60).contains(&n.chars().count()) && !n.chars().any(char::is_control))
            .ok_or("every theme needs a name of 1 to 60 characters")?;
        match t.get("mode").and_then(Value::as_str) {
            Some("dark" | "light") => {}
            _ => return Err(format!("theme “{name}” needs mode \"dark\" or \"light\"")),
        }
        let colors = t
            .get("colors")
            .and_then(Value::as_object)
            .ok_or_else(|| format!("theme “{name}” needs a \"colors\" object"))?;
        if colors.len() > 400 {
            return Err(format!("theme “{name}” has too many colors"));
        }
        for (k, c) in colors {
            if !c.as_str().is_some_and(is_color) {
                return Err(format!("theme “{name}”: “{k}” is not a color like #1a2b3c"));
            }
        }
        names.push(name.to_string());
    }
    Ok(names)
}

/// `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, or a palette name the app understands:
/// `white`, `black`, `transparent`, or `name-shade` (like `neutral-950`) with an optional
/// `/opacity`.
fn is_color(s: &str) -> bool {
    if let Some(h) = s.strip_prefix('#') {
        return matches!(h.len(), 3 | 4 | 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if matches!(s, "white" | "black" | "transparent") {
        return true;
    }
    let (name, opacity) = match s.split_once('/') {
        Some((n, o)) => (n, Some(o)),
        None => (s, None),
    };
    let named = name.split_once('-').is_some_and(|(n, shade)| {
        !n.is_empty()
            && n.bytes().all(|b| b.is_ascii_lowercase())
            && (2..=3).contains(&shade.len())
            && shade.bytes().all(|b| b.is_ascii_digit())
    });
    named
        && opacity
            .is_none_or(|o| !o.is_empty() && o.len() <= 3 && o.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_theme_and_lists_names() {
        let names = validate(r##"{"name":"Set","themes":[{"name":"Ocean","mode":"dark","colors":{"background":"#0b1220","accent":"#5af","group_box.background":"neutral-950","x":"blue-500/50","y":"white"}}]}"##).unwrap();
        assert_eq!(names, ["Ocean"]);
    }

    #[test]
    fn rejects_bad_themes() {
        for bad in [
            "[]",
            r#"{"themes":[]}"#,
            r##"{"themes":[{"name":"x","mode":"purple","colors":{}}]}"##,
            r##"{"themes":[{"name":"x","mode":"dark","colors":{"a":"red"}}]}"##,
            r##"{"themes":[{"name":"x","mode":"dark","colors":{"a":5}}]}"##,
            r##"{"themes":[{"mode":"dark","colors":{}}]}"##,
            r##"{"themes":[{"name":"x","mode":"dark"}]}"##,
        ] {
            assert!(validate(bad).is_err(), "{bad}");
        }
    }
}
