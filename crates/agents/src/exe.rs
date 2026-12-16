//! Finding the vendors' CLIs: on Windows they are `.exe` or `.cmd` shims, and
//! `Command::new("claude")` only finds the former.
use std::path::{Path, PathBuf};

/// The file extensions that make a file runnable here (`PATHEXT` on Windows).
fn run_extensions() -> Vec<String> {
    if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(|e| e.to_lowercase())
            .collect()
    } else {
        vec![String::new()]
    }
}

/// The full path of `name` on `PATH` (trying each runnable extension), or in the
/// user's `~/.local/bin` (where installers put per-user CLIs). `None` if not found.
pub fn find_program(name: &str) -> Option<PathBuf> {
    let exts = run_extensions();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Some(home) = std::env::home_dir() {
        dirs.push(home.join(".local").join("bin"));
    }
    dirs.iter().find_map(|d| in_dir(d, name, &exts))
}

fn in_dir(dir: &Path, name: &str, exts: &[String]) -> Option<PathBuf> {
    exts.iter()
        .map(|e| dir.join(format!("{name}{e}")))
        .find(|p| p.is_file())
}

/// Windows flag that stops a console window from opening for a child process.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Keeps a spawned CLI from flashing a console window on Windows (the app has no console of
/// its own). Does nothing elsewhere.
pub fn quiet(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// `quiet` for `std::process::Command`.
pub fn quiet_std(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(cmd, CREATE_NO_WINDOW);
    cmd
}

/// What to pass to `Command::new`: the full path if found, else the bare name.
pub fn program(name: &str) -> PathBuf {
    find_program(name).unwrap_or_else(|| PathBuf::from(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_in_a_folder_with_the_right_extension() {
        let d = std::env::temp_dir().join(format!("exe-find-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let file = if cfg!(windows) { "tool.cmd" } else { "tool" };
        std::fs::write(d.join(file), "x").unwrap();
        let exts = run_extensions();
        assert_eq!(in_dir(&d, "tool", &exts), Some(d.join(file)));
        assert_eq!(in_dir(&d, "other", &exts), None);
        assert_eq!(
            program("definitely-not-installed-xyz"),
            PathBuf::from("definitely-not-installed-xyz")
        );
        let _ = std::fs::remove_dir_all(&d);
    }
}
