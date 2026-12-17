//! Recently opened local folders, newest first, kept in one setting (one path per line).

/// Setting key holding the list.
pub const SETTING: &str = "recent_folders";

/// How many folders are remembered.
pub const MAX: usize = 10;

/// Reads the stored list (blank lines dropped).
pub fn parse(raw: &str) -> Vec<String> {
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Moves `path` to the front (adding it if new) and keeps at most `MAX` entries.
pub fn push(list: &mut Vec<String>, path: &str) {
    if path.trim().is_empty() || path.contains('\n') {
        return;
    }
    list.retain(|p| p != path);
    list.insert(0, path.to_owned());
    list.truncate(MAX);
}

/// The text stored for a list.
pub fn to_setting(list: &[String]) -> String {
    list.join("\n")
}

/// Folder name and the folder that holds it, for display (`/a/b/app` -> `app`, `/a/b`).
pub fn split_label(path: &str) -> (String, String) {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(i) if i + 1 < trimmed.len() => (trimmed[i + 1..].to_owned(), trimmed[..i].to_owned()),
        _ => (path.to_owned(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn newest_first_without_duplicates_and_capped() {
        let mut l = parse("/a\n\n/b\n");
        assert_eq!(l, ["/a", "/b"]);
        push(&mut l, "/b");
        assert_eq!(l, ["/b", "/a"]);
        push(&mut l, "");
        push(&mut l, "x\ny");
        assert_eq!(l, ["/b", "/a"]);
        for i in 0..20 {
            push(&mut l, &format!("/p{i}"));
        }
        assert_eq!(l.len(), MAX);
        assert_eq!(l[0], "/p19");
        assert_eq!(parse(&to_setting(&l)), l);
    }

    #[core::prelude::v1::test]
    fn labels_split_name_and_parent() {
        assert_eq!(split_label("/home/u/app"), ("app".into(), "/home/u".into()));
        assert_eq!(
            split_label("/home/u/app/"),
            ("app".into(), "/home/u".into())
        );
        assert_eq!(
            split_label("C:\\code\\app"),
            ("app".into(), "C:\\code".into())
        );
        assert_eq!(split_label("app"), ("app".into(), String::new()));
    }
}
