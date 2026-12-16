//! The skills we ship, embedded in the binary so they work offline.
use crate::{parse_skill, Skill, Source};

const FILES: &[(&str, &str)] = &[
    ("lang-rust", include_str!("../bundled/lang-rust/SKILL.md")),
    (
        "lang-python",
        include_str!("../bundled/lang-python/SKILL.md"),
    ),
    (
        "lang-typescript",
        include_str!("../bundled/lang-typescript/SKILL.md"),
    ),
    ("lang-go", include_str!("../bundled/lang-go/SKILL.md")),
    ("lang-java", include_str!("../bundled/lang-java/SKILL.md")),
    ("lang-cpp", include_str!("../bundled/lang-cpp/SKILL.md")),
    (
        "lang-csharp",
        include_str!("../bundled/lang-csharp/SKILL.md"),
    ),
    ("lang-sql", include_str!("../bundled/lang-sql/SKILL.md")),
    ("lang-shell", include_str!("../bundled/lang-shell/SKILL.md")),
    (
        "review-code",
        include_str!("../bundled/review-code/SKILL.md"),
    ),
    (
        "write-tests",
        include_str!("../bundled/write-tests/SKILL.md"),
    ),
    ("git-commit", include_str!("../bundled/git-commit/SKILL.md")),
    ("write-docs", include_str!("../bundled/write-docs/SKILL.md")),
    (
        "debug-issue",
        include_str!("../bundled/debug-issue/SKILL.md"),
    ),
    (
        "refactor-safely",
        include_str!("../bundled/refactor-safely/SKILL.md"),
    ),
    ("lang-web", include_str!("../bundled/lang-web/SKILL.md")),
    (
        "lang-docker",
        include_str!("../bundled/lang-docker/SKILL.md"),
    ),
];

/// All bundled skills, parsed and validated.
pub fn bundled() -> Vec<Skill> {
    FILES
        .iter()
        .filter_map(|(_, text)| parse_skill(text, Source::Bundled).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bundled_skill_is_valid_and_named_after_its_folder() {
        for (folder, text) in FILES {
            let s = parse_skill(text, Source::Bundled).unwrap_or_else(|e| panic!("{folder}: {e}"));
            assert_eq!(&s.name, folder, "folder and frontmatter name must match");
            assert!(
                s.description.to_lowercase().contains("use when"),
                "{folder}: say when to use it"
            );
        }
        assert_eq!(bundled().len(), FILES.len());
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = bundled().into_iter().map(|s| s.name).collect();
        names.sort();
        let n = names.len();
        names.dedup();
        assert_eq!(names.len(), n);
    }
}
