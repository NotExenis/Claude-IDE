//! Suggesting bundled skills from the file names found in a project.

/// A suggested skill and how many files pointed at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub skill: &'static str,
    pub files: usize,
}

/// Skill for a file name, by extension or well-known name.
fn skill_for(name: &str) -> Option<&'static str> {
    let lower = name.to_lowercase();
    if lower == "dockerfile" || lower.starts_with("dockerfile.") || lower.ends_with(".dockerfile") {
        return Some("lang-docker");
    }
    if lower == "docker-compose.yml" || lower == "docker-compose.yaml" || lower == "compose.yaml" {
        return Some("lang-docker");
    }
    let ext = lower.rsplit_once('.')?.1;
    Some(match ext {
        "rs" => "lang-rust",
        "py" | "pyi" => "lang-python",
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => "lang-typescript",
        "go" => "lang-go",
        "java" => "lang-java",
        "c" | "cc" | "cpp" | "cxx" | "h" | "hpp" => "lang-cpp",
        "cs" => "lang-csharp",
        "sql" => "lang-sql",
        "sh" | "bash" | "zsh" => "lang-shell",
        "html" | "htm" | "css" | "scss" => "lang-web",
        _ => return None,
    })
}

/// Bundled skills that fit the given file names, most files first. A skill needs at
/// least two matching files (one stray script does not make a project of that language).
pub fn suggest<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<Suggestion> {
    let mut counts: Vec<Suggestion> = Vec::new();
    for n in names {
        if let Some(skill) = skill_for(n) {
            match counts.iter_mut().find(|s| s.skill == skill) {
                Some(s) => s.files += 1,
                None => counts.push(Suggestion { skill, files: 1 }),
            }
        }
    }
    counts.retain(|s| s.files >= 2 || s.skill == "lang-docker");
    counts.sort_by(|a, b| b.files.cmp(&a.files).then(a.skill.cmp(b.skill)));
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_by_extension_and_name() {
        let s = suggest([
            "main.rs",
            "lib.rs",
            "mod.rs",
            "app.py",
            "x.py",
            "index.html",
            "style.css",
            "Dockerfile",
            "notes.txt",
            "README.md",
            "one.go",
        ]);
        let got: Vec<_> = s.iter().map(|s| (s.skill, s.files)).collect();
        assert_eq!(
            got,
            [
                ("lang-rust", 3),
                ("lang-python", 2),
                ("lang-web", 2),
                ("lang-docker", 1)
            ]
        );
    }

    #[test]
    fn a_single_stray_file_is_not_enough() {
        assert!(suggest(["only.go", "README.md"]).is_empty());
        assert!(suggest(Vec::<&str>::new()).is_empty());
    }

    #[test]
    fn every_suggestable_skill_is_bundled() {
        let bundled: Vec<String> = crate::bundled().into_iter().map(|s| s.name).collect();
        for n in [
            "a.rs",
            "a.py",
            "a.ts",
            "a.go",
            "a.java",
            "a.cpp",
            "a.cs",
            "a.sql",
            "a.sh",
            "a.html",
            "Dockerfile",
        ] {
            let skill = skill_for(n).unwrap();
            assert!(bundled.iter().any(|b| b == skill), "{skill} is not bundled");
        }
    }
}
