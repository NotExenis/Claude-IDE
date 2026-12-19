//! macOS starts apps from Finder or the Dock with a minimal `PATH` (`/usr/bin:/bin:...`), so
//! the vendor CLIs (`claude`, `codex`, `cursor-agent`) and Homebrew tools (`git`, `sshfs`)
//! would not be found. At startup the app takes the `PATH` the user's login shell sets up,
//! plus the usual install folders. Nothing else from the shell is used.

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// Usual install folders for CLIs, under `home` (or absolute), tried after everything else.
const EXTRA_DIRS: &[&str] = &[
    "/opt/homebrew/bin",
    "/opt/homebrew/sbin",
    "/usr/local/bin",
    "~/.local/bin",
    "~/.npm-global/bin",
    "~/.bun/bin",
    "~/.volta/bin",
    "~/.cargo/bin",
];

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// The `PATH` value from `env` output (one `NAME=value` per line).
fn path_from_env_output(out: &str) -> Option<&str> {
    out.lines()
        .filter_map(|l| l.strip_prefix("PATH="))
        .next_back()
        .filter(|p| !p.is_empty())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// The login shell's folders first, then the current ones, then `extras`; each only once.
fn merge_paths(login: Option<&str>, current: &str, extras: &[String]) -> String {
    let mut out: Vec<&str> = Vec::new();
    let parts = login
        .into_iter()
        .flat_map(|p| p.split(':'))
        .chain(current.split(':'))
        .chain(extras.iter().map(String::as_str));
    for dir in parts {
        if !dir.is_empty() && !out.contains(&dir) {
            out.push(dir);
        }
    }
    out.join(":")
}

/// Runs the login shell once (at most a few seconds) and returns what `env` printed.
#[cfg(target_os = "macos")]
fn login_shell_env() -> Option<String> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    let shell = std::env::var("SHELL")
        .ok()
        .filter(|s| s.starts_with('/'))
        .unwrap_or_else(|| "/bin/zsh".into());
    // Interactive too: many setups (nvm, npm prefixes) only change PATH in ~/.zshrc.
    let mut child = Command::new(shell)
        .args(["-l", "-i", "-c", "/usr/bin/env"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut out = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut out).ok()?;
    Some(out)
}

/// Sets `PATH` as described in the module docs. Must run before any other thread starts.
#[cfg(target_os = "macos")]
pub fn adopt_login_shell_path() {
    // Started from a terminal, the PATH is already the shell's own.
    let env_out = if std::env::var_os("TERM").is_some() {
        None
    } else {
        login_shell_env()
    };
    let login = env_out.as_deref().and_then(path_from_env_output);
    let home = std::env::home_dir().unwrap_or_default();
    let extras: Vec<String> = EXTRA_DIRS
        .iter()
        .map(|d| match d.strip_prefix("~/") {
            Some(rest) => home.join(rest).to_string_lossy().into_owned(),
            None => (*d).to_string(),
        })
        .filter(|d| std::path::Path::new(d).is_dir())
        .collect();
    let current = std::env::var("PATH").unwrap_or_default();
    // Called first thing in `main`, while the process has a single thread.
    std::env::set_var("PATH", merge_paths(login, &current, &extras));
}

#[cfg(not(target_os = "macos"))]
pub fn adopt_login_shell_path() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn reads_path_from_env_output_despite_shell_noise() {
        let out = "Welcome!\nHOME=/Users/u\nPATH=/opt/homebrew/bin:/usr/bin\nX=PATH=no\n";
        assert_eq!(
            path_from_env_output(out),
            Some("/opt/homebrew/bin:/usr/bin")
        );
        assert_eq!(path_from_env_output("nothing"), None);
    }

    #[core::prelude::v1::test]
    fn merges_without_duplicates_login_first() {
        let extras = vec!["/opt/homebrew/bin".to_string(), "/Users/u/.bun/bin".into()];
        assert_eq!(
            merge_paths(Some("/Users/u/.nvm/bin:/usr/bin"), "/usr/bin:/bin", &extras),
            "/Users/u/.nvm/bin:/usr/bin:/bin:/opt/homebrew/bin:/Users/u/.bun/bin"
        );
        assert_eq!(merge_paths(None, "/usr/bin::/bin", &[]), "/usr/bin:/bin");
    }
}
