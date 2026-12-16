//! Importing skills from a git repository (system `git`, shallow clone, no credentials
//! handled here: prompts are disabled, so private repos only work through the user's
//! own ssh agent or credential helper).
use crate::{import_folder, Skill, SkillError};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Most skill folders we look at in one repository.
const MAX_FOUND: usize = 40;
const MAX_DEPTH: usize = 3;
const CLONE_TIMEOUT: Duration = Duration::from_secs(90);

/// Accepts `https://…`, `ssh://…` and `git@host:path` URLs only. Rejects anything git
/// could treat as an option or a local/exotic transport (`ext::`, `file://`, `-x`).
pub fn validate_git_url(url: &str) -> Result<(), String> {
    let u = url.trim();
    let bad_chars = u.is_empty()
        || u.len() > 300
        || u.chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '\\' || c == '\'' || c == '"');
    let scheme_ok = u.starts_with("https://")
        || u.starts_with("ssh://")
        || (u.starts_with("git@") && u.contains(':') && !u.contains("::"));
    if bad_chars || u.starts_with('-') || !scheme_ok {
        return Err(
            "Use a git URL like https://github.com/user/skills or git@github.com:user/skills.git"
                .into(),
        );
    }
    Ok(())
}

/// Folders under `root` that hold a `SKILL.md` (the root itself, then up to three levels
/// down, skipping `.git`). Sorted, at most `MAX_FOUND`.
pub fn find_skill_folders(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if dir.join("SKILL.md").is_file() {
            out.push(dir.clone());
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir && name != ".git" {
                stack.push((e.path(), depth + 1));
            }
        }
    }
    out.sort();
    out.truncate(MAX_FOUND);
    out
}

/// Shallow-clones `url` into `dest` (which must not exist), with the same safety settings
/// as skill imports. Used by anything that installs from a git URL.
pub fn clone_repo(url: &str, dest: &Path) -> Result<(), String> {
    validate_git_url(url)?;
    clone(url, dest, &[])
}

/// Shallow-clones `url` into a fresh temporary folder under `work_dir`, reads every
/// valid skill in it, and removes the clone again. Skills that fail validation are skipped.
pub fn fetch_skills(url: &str, work_dir: &Path) -> Result<Vec<Skill>, String> {
    validate_git_url(url)?;
    fetch_with(url, work_dir, &[])
}

fn fetch_with(url: &str, work_dir: &Path, extra_config: &[&str]) -> Result<Vec<Skill>, String> {
    std::fs::create_dir_all(work_dir).map_err(|e| format!("cannot create a work folder: {e}"))?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dest = work_dir.join(format!("clone-{nonce}"));
    let result = clone(url, &dest, extra_config).map(|()| {
        find_skill_folders(&dest)
            .iter()
            .filter_map(|d| import_folder(d).ok())
            .collect::<Vec<_>>()
    });
    let _ = std::fs::remove_dir_all(&dest);
    let skills = result?;
    if skills.is_empty() {
        return Err(SkillError::NoSkillFile.to_string());
    }
    Ok(skills)
}

fn clone(url: &str, dest: &Path, extra_config: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new("git");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
    cmd.args([
        "-c",
        "protocol.ext.allow=never",
        "-c",
        "core.symlinks=false",
        "-c",
        "core.hooksPath=/dev/null",
    ]);
    for c in extra_config {
        cmd.args(["-c", c]);
    }
    let mut child = cmd
        .args(["clone", "--depth", "1", "--quiet", "--no-tags", "--", url])
        .arg(dest)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not run git: {e}"))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => {
                let mut err = String::new();
                if let Some(mut s) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut s, &mut err);
                }
                let line = err.trim().lines().last().unwrap_or("git clone failed");
                return Err(line.to_string());
            }
            Ok(None) if start.elapsed() > CLONE_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("git clone timed out".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("skills-git-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn skill_md(name: &str) -> String {
        format!("---\nname: {name}\ndescription: Test skill. Use when testing.\n---\n\nBody.\n")
    }

    #[test]
    fn url_validation() {
        for ok in [
            "https://github.com/u/skills",
            "https://example.com/a/b.git",
            "ssh://git@host/u/r.git",
            "git@github.com:u/r.git",
        ] {
            assert!(validate_git_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "-oProxyCommand=x",
            "--upload-pack=evil",
            "ext::sh -c evil",
            "file:///etc",
            "/local/path",
            "http://insecure.example",
            "https://a b",
            "git@host::x",
            "https://x'y",
        ] {
            assert!(validate_git_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn finds_skill_folders_at_any_shallow_depth() {
        let d = tmp("find");
        fs::create_dir_all(d.join("skills/a")).unwrap();
        fs::create_dir_all(d.join("skills/b")).unwrap();
        fs::create_dir_all(d.join(".git/x")).unwrap();
        fs::create_dir_all(d.join("a/b/c/d/e")).unwrap();
        fs::write(d.join("skills/a/SKILL.md"), skill_md("a")).unwrap();
        fs::write(d.join("skills/b/SKILL.md"), skill_md("b")).unwrap();
        fs::write(d.join(".git/x/SKILL.md"), skill_md("hidden")).unwrap();
        fs::write(d.join("a/b/c/d/e/SKILL.md"), skill_md("too-deep")).unwrap();
        let found: Vec<_> = find_skill_folders(&d)
            .iter()
            .map(|p| {
                p.strip_prefix(&d)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(found, ["skills/a", "skills/b"]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn fetches_skills_from_a_real_repository_and_cleans_up() {
        let git = |dir: &Path, args: &[&str]| {
            Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .current_dir(dir)
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        };
        if Command::new("git").arg("--version").output().is_err() {
            return;
        }
        let repo = tmp("repo");
        fs::create_dir_all(repo.join("skills/one")).unwrap();
        fs::create_dir_all(repo.join("skills/two")).unwrap();
        fs::write(repo.join("skills/one/SKILL.md"), skill_md("one")).unwrap();
        fs::write(repo.join("skills/two/SKILL.md"), "not a skill").unwrap();
        assert!(git(&repo, &["init", "-q"]));
        assert!(git(&repo, &["add", "."]));
        assert!(git(&repo, &["commit", "-q", "-m", "init"]));
        let work = tmp("work");
        // The product only allows https/ssh URLs; the test uses a local path with the
        // file transport enabled just for this call.
        let skills = fetch_with(
            &repo.to_string_lossy(),
            &work,
            &["protocol.file.allow=always"],
        )
        .unwrap();
        assert_eq!(skills.len(), 1, "the invalid skill is skipped");
        assert_eq!(skills[0].name, "one");
        assert_eq!(
            fs::read_dir(&work).unwrap().count(),
            0,
            "the clone is removed"
        );
        assert!(fetch_skills("file:///nope", &work).is_err());
        let _ = fs::remove_dir_all(&repo);
        let _ = fs::remove_dir_all(&work);
    }
}
