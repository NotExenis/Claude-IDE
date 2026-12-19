//! The system `git`, wrapped for the app: read the state of a folder (status bar, file tree,
//! Source Control panel) and run the everyday operations. The app never edits a repository's
//! files itself, and never handles credentials: git asks for logins in a real terminal.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// How git sees one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    Modified,
    Added,
    Deleted,
    Untracked,
    Conflicted,
}

impl FileState {
    /// The one letter shown next to the file name.
    pub fn letter(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Untracked => "U",
            Self::Conflicted => "!",
        }
    }
}

/// One changed path with its two git columns (index and working tree).
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// Relative to the repository root, with `/` separators.
    pub rel: String,
    /// Index column: `' '` unchanged, else `M`, `A`, `D`, `R`...
    pub index: char,
    /// Working tree column: `' '` unchanged, `?` untracked, else `M`, `D`...
    pub worktree: char,
}

impl Change {
    pub fn is_staged(&self) -> bool {
        !matches!(self.index, ' ' | '?' | '!')
    }

    pub fn is_unstaged(&self) -> bool {
        self.worktree != ' '
    }

    /// An unresolved merge conflict (git's `U` states, or both sides added or deleted).
    pub fn is_conflict(&self) -> bool {
        matches!(
            (self.index, self.worktree),
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D')
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GitStatus {
    /// The repository's top folder.
    pub root: PathBuf,
    /// The commit HEAD points at (changes after a commit, pull or checkout).
    pub head: String,
    /// A merge is in progress (conflicts to resolve, then commit).
    pub merging: bool,
    /// Every change, in git's order.
    pub changes: Vec<Change>,
    /// Branch name, or `detached`.
    pub branch: String,
    /// The remote branch it tracks (`origin/main`), if any.
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Changed paths (absolute). Untracked folders appear as the folder itself.
    pub files: HashMap<PathBuf, FileState>,
    /// Every folder that contains a change, up to the repository root.
    pub dirty_dirs: HashSet<PathBuf>,
}

impl GitStatus {
    pub fn change_count(&self) -> usize {
        self.files.len()
    }

    /// The state to show for a tree row: its own, or for a folder, whether it holds changes.
    pub fn state_of(&self, path: &Path) -> Option<FileState> {
        if let Some(s) = self.files.get(path) {
            return Some(*s);
        }
        // A file inside an untracked folder is untracked too.
        path.ancestors()
            .skip(1)
            .find_map(|a| self.files.get(a).filter(|s| **s == FileState::Untracked))
            .copied()
    }

    pub fn dir_has_changes(&self, path: &Path) -> bool {
        self.dirty_dirs.contains(path)
    }
}

/// Runs git for reading state: output only on success, never touches locks.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new("git");
    agents::quiet_std(&mut cmd)
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(std::process::Stdio::null());
    let out = cmd.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The status of the repository that contains `dir`, or `None` outside one (or without git).
pub fn read_status(dir: &Path) -> Option<GitStatus> {
    let top = git(dir, &["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(top.trim());
    // `-- .` limits the scan to the open folder, so a folder inside a huge repository (or a
    // repository that spans your whole home folder) does not make every refresh slow.
    let out = git(dir, &["status", "--porcelain=v1", "-b", "-z", "--", "."])?;
    let mut st = parse_status(&root, &out);
    st.head = git(dir, &["rev-parse", "HEAD"])
        .map(|h| h.trim().to_string())
        .unwrap_or_default();
    st.merging = git(dir, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).is_some();
    Some(st)
}

/// Parses `git status --porcelain=v1 -b -z` (paths are relative to the repository root).
pub fn parse_status(root: &Path, out: &str) -> GitStatus {
    let mut st = GitStatus {
        root: root.to_path_buf(),
        ..GitStatus::default()
    };
    let mut parts = out.split('\0');
    while let Some(entry) = parts.next() {
        if let Some(head) = entry.strip_prefix("## ") {
            parse_branch(head, &mut st);
            continue;
        }
        let Some((xy, path)) = entry.split_at_checked(3) else {
            continue;
        };
        let (x, y) = (xy.as_bytes()[0] as char, xy.as_bytes()[1] as char);
        // Renames and copies carry the old name as the next entry.
        if x == 'R' || x == 'C' || y == 'R' || y == 'C' {
            parts.next();
        }
        let state = match (x, y) {
            ('?', '?') => FileState::Untracked,
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => FileState::Conflicted,
            ('D', _) | (_, 'D') => FileState::Deleted,
            ('A', _) | ('R', _) | ('C', _) => FileState::Added,
            ('!', '!') => continue,
            _ => FileState::Modified,
        };
        st.changes.push(Change {
            rel: path.to_string(),
            index: x,
            worktree: y,
        });
        let abs = root.join(path.trim_end_matches('/'));
        for a in abs.ancestors().skip(1) {
            if !a.starts_with(root) {
                break;
            }
            st.dirty_dirs.insert(a.to_path_buf());
        }
        st.files.insert(abs, state);
    }
    st
}

fn parse_branch(head: &str, st: &mut GitStatus) {
    if let Some(rest) = head.strip_prefix("No commits yet on ") {
        st.branch = rest.to_string();
        return;
    }
    if head.starts_with("HEAD (no branch)") {
        st.branch = "detached".into();
        return;
    }
    let (names, counts) = match head.split_once(" [") {
        Some((n, c)) => (n, c.trim_end_matches(']')),
        None => (head, ""),
    };
    let mut names_it = names.split("...");
    st.branch = names_it.next().unwrap_or(names).to_string();
    st.upstream = names_it.next().map(str::to_string);
    for part in counts.split(", ") {
        if let Some(n) = part.strip_prefix("ahead ") {
            st.ahead = n.parse().unwrap_or(0);
        } else if let Some(n) = part.strip_prefix("behind ") {
            st.behind = n.parse().unwrap_or(0);
        }
    }
}

/// Runs git for an operation: output on success, git's own error text on failure. It never
/// waits for a password or a host-key question: those come back as errors (`needs_login`).
fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    run_raw(dir, args).map(|out| out.trim().to_string())
}

/// `run`, with stdout exactly as git wrote it (diffs: trailing whitespace is content).
fn run_raw(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    agents::quiet_std(&mut cmd)
        .arg("-C")
        .arg(dir)
        .args(args)
        // Never wait for a password: credentials are handled by the user's own git setup.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(std::process::Stdio::null());
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        cmd.env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=15",
        );
    }
    let out = cmd
        .output()
        .map_err(|e| format!("could not run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        // Some commands (merge) explain a failure on stdout.
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let err = if err.is_empty() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            err
        };
        Err(if err.is_empty() {
            "git failed".to_string()
        } else {
            err
        })
    }
}

fn with_paths(base: &[&str], paths: &[String]) -> Vec<String> {
    base.iter()
        .map(|s| s.to_string())
        .chain(std::iter::once("--".to_string()))
        .chain(paths.iter().cloned())
        .collect()
}

fn run_owned(dir: &Path, args: &[String]) -> Result<String, String> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    run(dir, &refs)
}

/// `git add` for the given repository-relative paths.
pub fn stage(root: &Path, paths: &[String]) -> Result<String, String> {
    run_owned(root, &with_paths(&["add"], paths))
}

/// Takes paths out of the index, keeping the files as they are.
pub fn unstage(root: &Path, paths: &[String]) -> Result<String, String> {
    run_owned(root, &with_paths(&["restore", "--staged"], paths)).or_else(|_| {
        // A repository without commits has no HEAD to restore from.
        run_owned(root, &with_paths(&["rm", "--cached", "-r", "-q"], paths))
    })
}

/// Commits what is staged.
pub fn commit(root: &Path, message: &str) -> Result<String, String> {
    run(root, &["commit", "-m", message])
}

// ---- branches, upstream, push and pull -----------------------------------------------

/// The branch HEAD is on, or `None` when HEAD is detached.
pub fn current_branch(root: &Path) -> Option<String> {
    run(root, &["symbolic-ref", "--short", "-q", "HEAD"])
        .ok()
        .filter(|b| !b.is_empty())
}

/// Whether the current branch tracks a remote branch.
fn has_upstream(root: &Path) -> bool {
    run(
        root,
        &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"],
    )
    .is_ok()
}

const NO_REMOTE: &str = "This repository has no remote to push to yet.";
const NOTHING_TO_PUSH: &str = "There is nothing to push yet: make a first commit, then push.";

/// Whether the current branch has any commit (a fresh `git init` has none).
pub fn has_commits(root: &Path) -> bool {
    run(root, &["rev-parse", "-q", "--verify", "HEAD"]).is_ok()
}

/// The remote a first push goes to: `origin`, else the only remote there is.
fn default_remote(root: &Path) -> Result<String, String> {
    let list = run(root, &["remote"])?;
    let remotes: Vec<&str> = list
        .lines()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .collect();
    match remotes.as_slice() {
        [] => Err(NO_REMOTE.into()),
        r if r.contains(&"origin") => Ok("origin".into()),
        [only] => Ok((*only).to_string()),
        _ => Err("This repository has several remotes and none is called origin. Open Remotes and press the up-arrow on the one to push to.".into()),
    }
}

/// Fast-forward only, so a pull never creates a merge or rewrites anything by surprise.
#[cfg(test)]
pub fn pull(root: &Path) -> Result<String, String> {
    pull_precheck(root)?;
    run(root, &["pull", "--ff-only"])
}

fn pull_precheck(root: &Path) -> Result<(), String> {
    if current_branch(root).is_none() {
        return Err("You are not on a branch (detached HEAD), so there is nothing to pull.".into());
    }
    if !has_upstream(root) {
        return Err(
            "This branch has not been pushed yet, so there is nothing to pull. Push it first."
                .into(),
        );
    }
    Ok(())
}

/// The arguments of the push to run: a branch that was never pushed gets its upstream set
/// up (`--set-upstream`), so the first push from a new branch just works.
pub fn push_args(root: &Path) -> Result<Vec<String>, String> {
    if current_branch(root).is_none() {
        return Err("You are not on a branch (detached HEAD), so there is nothing to push.".into());
    }
    if !has_commits(root) {
        return Err(NOTHING_TO_PUSH.into());
    }
    if has_upstream(root) {
        return Ok(vec!["push".into()]);
    }
    let remote = default_remote(root)?;
    Ok(["push", "--set-upstream", &remote, "HEAD"]
        .map(String::from)
        .to_vec())
}

/// Pushes the current branch (see `push_args`). The app uses `push_checked`.
#[cfg(test)]
pub fn push(root: &Path) -> Result<String, String> {
    run_owned(root, &push_args(root)?)
}

/// A git failure, with the command to run in a terminal when the cause is that git wanted
/// a login (a password or token, an SSH host key or passphrase). The app never handles
/// those itself: git asks in a real terminal.
#[derive(Debug, Clone)]
pub struct GitFailure {
    pub message: String,
    pub login_command: Option<Vec<String>>,
    /// The push failed only because there is no remote yet: the app asks for one.
    pub no_remote: bool,
}

impl From<String> for GitFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            login_command: None,
            no_remote: false,
        }
    }
}

/// Whether git's error means it needed a login it could not ask for.
pub fn needs_login(error: &str) -> bool {
    let e = error.to_lowercase();
    [
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "authentication failed",
        "permission denied (publickey",
        "host key verification failed",
        "no such device or address",
    ]
    .iter()
    .any(|m| e.contains(m))
}

fn with_login_hint(error: String, args: Vec<String>) -> GitFailure {
    let login_command =
        needs_login(&error).then(|| std::iter::once("git".to_string()).chain(args).collect());
    GitFailure {
        message: error,
        login_command,
        no_remote: false,
    }
}

/// `push`, but a failure that needs a login says how to retry it in a terminal, and a push
/// that fails only for want of a remote says so (the app then asks for one).
pub fn push_checked(root: &Path) -> Result<String, GitFailure> {
    let args = match push_args(root) {
        Ok(a) => a,
        Err(e) => {
            return Err(GitFailure {
                no_remote: e == NO_REMOTE,
                message: e,
                login_command: None,
            })
        }
    };
    let target = push_target(root);
    let out = run_owned(root, &args).map_err(|e| with_login_hint(explain_push_error(e), args))?;
    if out.to_lowercase().contains("up-to-date") {
        return Err("Nothing new to push. Commit your changes first, then push."
            .to_string()
            .into());
    }
    Ok(match target {
        Some(t) => format!("{out}\nto {t}").trim().to_string(),
        None => out,
    })
}

/// Where a push goes: the tracked branch (`origin/main`), else the default remote.
pub fn push_target(root: &Path) -> Option<String> {
    if has_upstream(root) {
        return run(root, &["rev-parse", "--abbrev-ref", "@{u}"]).ok();
    }
    default_remote(root).ok()
}

/// Pushes the current branch to a chosen remote and makes it the branch's upstream.
pub fn push_to(root: &Path, remote: &str) -> Result<String, GitFailure> {
    valid_remote_name(remote).map_err(|e| GitFailure::from(e.to_string()))?;
    if current_branch(root).is_none() {
        return Err(
            "You are not on a branch (detached HEAD), so there is nothing to push."
                .to_string()
                .into(),
        );
    }
    if !has_commits(root) {
        return Err(NOTHING_TO_PUSH.to_string().into());
    }
    let args: Vec<String> = ["push", "--set-upstream", remote, "HEAD"]
        .map(String::from)
        .to_vec();
    run_owned(root, &args)
        .map(|out| format!("{out}\nto {remote}").trim().to_string())
        .map_err(|e| with_login_hint(explain_push_error(e), args))
}

/// Adds what to do next to the push errors people actually run into.
pub fn explain_push_error(e: String) -> String {
    let lower = e.to_lowercase();
    if lower.contains("fetch first")
        || lower.contains("non-fast-forward")
        || lower.contains("[rejected]")
    {
        let first_line = e
            .lines()
            .find(|l| l.contains("rejected"))
            .unwrap_or("The push was rejected.")
            .trim();
        return format!(
            "{first_line}\nThe remote has commits you do not have here (a new GitHub repository \
             often starts with a README). Fetch, then merge the remote branch from the branch \
             menu (Merge origin/…), then push again."
        );
    }
    e
}

/// `pull`, but a failure that needs a login says how to retry it in a terminal.
pub fn pull_checked(root: &Path) -> Result<String, GitFailure> {
    let args = vec!["pull".to_string(), "--ff-only".to_string()];
    pull_precheck(root)?;
    run_owned(root, &args).map_err(|e| with_login_hint(e, args))
}

// ---- diffs and commit messages -------------------------------------------------------

/// Diffs longer than this are shown cut off (and offer no single hunks).
const DIFF_SHOW_MAX: usize = 200_000;

fn cut_diff(text: String) -> String {
    const MAX: usize = DIFF_SHOW_MAX;
    if text.len() <= MAX {
        return text;
    }
    let cut = (0..=MAX)
        .rev()
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(0);
    format!("{}\n… (diff cut off)", &text[..cut])
}

/// The diff of one path as text, cut off at about 200 KB.
pub fn diff(root: &Path, rel: &str, staged: bool, untracked: bool) -> Result<String, String> {
    raw_diff(root, rel, staged, untracked).map(|t| cut_diff(t.trim_end().to_string()))
}

/// `diff` for showing, plus the file header and hunks that can be staged one by one. The
/// hunks come from git's exact output (never trimmed or cut), and there are none when the
/// diff is too long to show whole or the file is untracked.
pub fn diff_with_hunks(
    root: &Path,
    rel: &str,
    staged: bool,
    untracked: bool,
) -> Result<(String, (String, Vec<DiffHunk>)), String> {
    let raw = raw_diff(root, rel, staged, untracked)?;
    let parts = if untracked || raw.len() > DIFF_SHOW_MAX {
        (String::new(), Vec::new())
    } else {
        split_diff(&raw)
    };
    Ok((cut_diff(raw.trim_end().to_string()), parts))
}

fn raw_diff(root: &Path, rel: &str, staged: bool, untracked: bool) -> Result<String, String> {
    Ok(if untracked {
        let body = std::fs::read(root.join(rel.trim_end_matches('/')))
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .map_err(|_| "This is a new folder or an unreadable file.".to_string())?;
        let mut t = format!("New file {rel}\n");
        t.extend(body.lines().map(|l| format!("+{l}\n")));
        t
    } else if staged {
        run_raw(root, &["diff", "--cached", "--no-color", "--", rel])?
    } else {
        run_raw(root, &["diff", "--no-color", "--", rel])?
    })
}

/// Most diff text sent when asking for a commit message.
const MESSAGE_DIFF_MAX: usize = 30_000;

/// The request for a commit message: recent subjects (for style), the change summary and the
/// staged diff, cut to a sensible size. Lock files are left out, they are noise.
pub fn commit_message_prompt(root: &Path) -> Result<String, String> {
    let skip = [
        ":(exclude)*.lock",
        ":(exclude)package-lock.json",
        ":(exclude)pnpm-lock.yaml",
    ];
    let mut stat = vec!["diff", "--cached", "--no-color", "--stat", "--", "."];
    stat.extend(skip);
    let mut full = vec!["diff", "--cached", "--no-color", "--", "."];
    full.extend(skip);
    let stat = run(root, &stat)?;
    let mut diff = run(root, &full)?;
    if stat.is_empty() && diff.is_empty() {
        return Err("Nothing is staged.".into());
    }
    let cut = (0..=MESSAGE_DIFF_MAX.min(diff.len()))
        .rev()
        .find(|i| diff.is_char_boundary(*i))
        .unwrap_or(0);
    if cut < diff.len() {
        diff.truncate(cut);
        diff.push_str("\n… (diff cut off)");
    }
    let recent = run(root, &["log", "-8", "--pretty=%s"]).unwrap_or_default();
    Ok(build_message_prompt(&recent, &stat, &diff))
}

fn build_message_prompt(recent: &str, stat: &str, diff: &str) -> String {
    let style = if recent.trim().is_empty() {
        String::new()
    } else {
        format!("Recent commit subjects in this repository (match their style):\n{recent}\n\n")
    };
    format!(
        "Write a git commit message for the staged changes below.\n\
         Rules: a subject line of at most 72 characters in the imperative mood without a trailing \
         period; then, only if the change needs it, a blank line and a short body explaining what \
         and why (wrapped near 72 columns). Describe only what the diff shows. Answer with the \
         commit message alone: no quotes, no markdown, no code fences, no preamble.\n\n\
         {style}Changed files:\n{stat}\n\nDiff:\n{diff}\n"
    )
}

/// Strips what a model sometimes wraps around the message: code fences and quotes.
pub fn clean_message(raw: &str) -> String {
    let mut t = raw.trim();
    if let Some(rest) = t.strip_prefix("```") {
        // Drop the fence line (it may carry a language name) and a closing fence.
        t = rest.split_once('\n').map_or("", |(_, body)| body);
        t = t.trim_end().trim_end_matches("```").trim();
    }
    let t = t
        .strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .unwrap_or(t);
    t.trim().to_string()
}

// ---- remotes -------------------------------------------------------------------------

/// A configured remote.
#[derive(Debug, Clone, PartialEq)]
pub struct Remote {
    pub name: String,
    pub url: String,
}

/// The repository's remotes (fetch URLs).
pub fn remotes(root: &Path) -> Vec<Remote> {
    let out = run(root, &["remote", "-v"]).unwrap_or_default();
    let mut list: Vec<Remote> = Vec::new();
    for line in out.lines().filter(|l| l.ends_with("(fetch)")) {
        let mut parts = line.split_whitespace();
        if let (Some(name), Some(url)) = (parts.next(), parts.next()) {
            list.push(Remote {
                name: name.to_string(),
                url: url.to_string(),
            });
        }
    }
    list
}

/// A remote name git will accept and that cannot be mistaken for an option.
pub fn valid_remote_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        Err("Enter a name for the remote, for example origin.")
    } else if name.starts_with('-') || name.starts_with('.') {
        Err("A remote name cannot start with - or .")
    } else if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        Err("Use letters, digits, - _ and . in a remote name.")
    } else {
        Ok(())
    }
}

/// A remote address: a URL (`https://`, `ssh://`, `git://`, `file://`) or the scp form
/// `user@host:path`, or a local path. Never something that looks like an option.
pub fn valid_remote_url(url: &str) -> Result<(), &'static str> {
    let u = url.trim();
    if u.is_empty() {
        Err("Enter the remote's address, for example https://github.com/you/project.git")
    } else if u.starts_with('-') || u.chars().any(char::is_whitespace) {
        Err("That is not a valid address.")
    } else {
        Ok(())
    }
}

pub fn add_remote(root: &Path, name: &str, url: &str) -> Result<String, String> {
    valid_remote_name(name).map_err(str::to_owned)?;
    valid_remote_url(url).map_err(str::to_owned)?;
    if let Some(r) = remotes(root).iter().find(|r| r.url == url.trim()) {
        return Err(format!(
            "That address is already the remote “{}”. Use it, or change its address.",
            r.name
        ));
    }
    run(root, &["remote", "add", name, url.trim()])
}

pub fn set_remote_url(root: &Path, name: &str, url: &str) -> Result<String, String> {
    valid_remote_name(name).map_err(str::to_owned)?;
    valid_remote_url(url).map_err(str::to_owned)?;
    run(root, &["remote", "set-url", name, url.trim()])
}

/// Removes a remote from the configuration (the remote repository itself is untouched).
pub fn remove_remote(root: &Path, name: &str) -> Result<String, String> {
    valid_remote_name(name).map_err(str::to_owned)?;
    run(root, &["remote", "remove", name])
}

/// What `git ls-remote` found out about a remote.
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteCheck {
    /// The address works. The number is how many branches the remote has (0 = empty).
    Reachable(usize),
    /// Git needs a login to look; a push will ask for it in the terminal.
    NeedsLogin,
    Unreachable(String),
}

/// Tries to reach a remote without changing anything (`git ls-remote --heads`). Gives up
/// after about 15 seconds of silence.
pub fn check_remote(root: &Path, name: &str) -> RemoteCheck {
    if valid_remote_name(name).is_err() {
        return RemoteCheck::Unreachable("That is not a remote name.".into());
    }
    let args = [
        "-c",
        "http.lowSpeedLimit=1000",
        "-c",
        "http.lowSpeedTime=15",
        "ls-remote",
        "--heads",
        name,
    ];
    match run(root, &args) {
        Ok(out) => RemoteCheck::Reachable(out.lines().filter(|l| !l.trim().is_empty()).count()),
        Err(e) if needs_login(&e) => RemoteCheck::NeedsLogin,
        Err(e) => RemoteCheck::Unreachable(
            e.lines()
                .find(|l| {
                    l.starts_with("fatal:") || l.starts_with("ssh:") || l.starts_with("error:")
                })
                .unwrap_or(&e)
                .trim_start_matches("fatal: ")
                .to_string(),
        ),
    }
}

// ---- branches ------------------------------------------------------------------------

/// A local or remote-tracking branch.
#[derive(Debug, Clone, PartialEq)]
pub struct Branch {
    /// `main`, or `origin/main` for a remote-tracking one.
    pub name: String,
    pub current: bool,
    pub remote: bool,
}

/// Local branches first (current one marked), then remote-tracking ones.
pub fn branches(root: &Path) -> Vec<Branch> {
    let fmt = "%(HEAD)\u{1f}%(refname)\u{1f}%(refname:short)";
    let out = run(
        root,
        &[
            "for-each-ref",
            &format!("--format={fmt}"),
            "refs/heads",
            "refs/remotes",
        ],
    )
    .unwrap_or_default();
    let mut list: Vec<Branch> = out
        .lines()
        .filter_map(|l| {
            let mut p = l.split('\u{1f}');
            let (head, full, short) = (p.next()?, p.next()?, p.next()?);
            // `origin/HEAD` is a pointer, not a branch.
            if full.ends_with("/HEAD") {
                return None;
            }
            Some(Branch {
                name: short.to_string(),
                current: head.trim() == "*",
                remote: full.starts_with("refs/remotes/"),
            })
        })
        .collect();
    list.sort_by_key(|b| (b.remote, !b.current, b.name.to_lowercase()));
    list
}

/// Whether `name` is a branch name git accepts.
pub fn valid_branch_name(root: &Path, name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Enter a branch name.".into());
    }
    if name.starts_with('-') {
        return Err("A branch name cannot start with -".into());
    }
    run(root, &["check-ref-format", "--branch", name])
        .map(|_| ())
        .map_err(|_| {
            "That is not a valid branch name (no spaces, no .., no ~ ^ : ? * [ or \\).".to_string()
        })
}

/// Switches to an existing branch (a remote-tracking one gets a local branch that tracks it).
pub fn switch_branch(root: &Path, name: &str) -> Result<String, String> {
    if name.starts_with('-') {
        return Err("That is not a branch.".into());
    }
    let local = name
        .split_once('/')
        .map(|(_, b)| b)
        .filter(|_| branches(root).iter().any(|b| b.remote && b.name == name));
    match local {
        Some(b) if !branches(root).iter().any(|x| !x.remote && x.name == b) => {
            run(root, &["switch", "--track", name])
        }
        Some(b) => run(root, &["switch", b]),
        None => run(root, &["switch", name]),
    }
}

/// Creates a branch from the current commit and switches to it.
pub fn create_branch(root: &Path, name: &str) -> Result<String, String> {
    valid_branch_name(root, name)?;
    run(root, &["switch", "-c", name])
}

/// Deletes a branch only if it is fully merged (`git branch -d`), so no commit is lost.
pub fn delete_branch(root: &Path, name: &str) -> Result<String, String> {
    valid_branch_name(root, name)?;
    run(root, &["branch", "-d", name])
}

// ---- stash and discard ---------------------------------------------------------------

/// A saved stash.
#[derive(Debug, Clone, PartialEq)]
pub struct Stash {
    /// `stash@{0}`
    pub id: String,
    pub message: String,
}

pub fn stashes(root: &Path) -> Vec<Stash> {
    run(root, &["stash", "list", "--format=%gd\u{1f}%gs"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let (id, msg) = l.split_once('\u{1f}')?;
            Some(Stash {
                id: id.to_string(),
                message: msg.to_string(),
            })
        })
        .collect()
}

/// `stash@{N}` and nothing else, so an id can never be read as an option.
fn valid_stash_id(id: &str) -> Result<(), String> {
    let ok = id
        .strip_prefix("stash@{")
        .and_then(|r| r.strip_suffix('}'))
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    if ok {
        Ok(())
    } else {
        Err("That is not a stash.".into())
    }
}

/// Saves all changes (untracked files too) and cleans the working tree.
pub fn stash_save(root: &Path, message: &str) -> Result<String, String> {
    let fallback = format!("Saved from {}", crate::brand::APP_NAME);
    let msg = if message.trim().is_empty() {
        fallback.as_str()
    } else {
        message.trim()
    };
    run(root, &["stash", "push", "--include-untracked", "-m", msg])
}

/// Re-applies a stash and keeps it in the list (so nothing is lost if it conflicts).
pub fn stash_apply(root: &Path, id: &str) -> Result<String, String> {
    valid_stash_id(id)?;
    run(root, &["stash", "apply", id])
}

/// Forgets a stash for good.
pub fn stash_drop(root: &Path, id: &str) -> Result<String, String> {
    valid_stash_id(id)?;
    run(root, &["stash", "drop", id])
}

/// Discards the changes to tracked files by stashing them with a clear label, so they are
/// gone from the working tree but can still be brought back from the stash list.
pub fn discard_tracked(root: &Path, paths: &[String]) -> Result<String, String> {
    if paths.is_empty() {
        return Ok(String::new());
    }
    let label = format!("Discarded from {}", crate::brand::APP_NAME);
    run_owned(
        root,
        &with_paths(&["stash", "push", "-m", label.as_str()], paths),
    )
}

// ---- fetch, amend, history ----------------------------------------------------------

/// `git fetch --prune`; a failure that needs a login says how to retry in a terminal.
pub fn fetch_checked(root: &Path) -> Result<String, GitFailure> {
    let args = vec!["fetch".to_string(), "--prune".to_string()];
    run_owned(root, &args).map_err(|e| with_login_hint(e, args))
}

/// `fetch_checked` as a boxed operation for the panel.
pub fn fetch_checked_boxed(root: PathBuf) -> Result<String, GitFailure> {
    fetch_checked(&root)
}

/// The message of the latest commit (to start an amend from).
pub fn last_commit_message(root: &Path) -> Option<String> {
    run(root, &["log", "-1", "--pretty=%B"])
        .ok()
        .filter(|m| !m.is_empty())
}

/// Replaces the latest commit with what is staged now (and `message`, if given).
pub fn amend(root: &Path, message: Option<&str>) -> Result<String, String> {
    match message.map(str::trim).filter(|m| !m.is_empty()) {
        Some(m) => run(root, &["commit", "--amend", "-m", m]),
        None => run(root, &["commit", "--amend", "--no-edit"]),
    }
}

/// One commit of the history list.
#[derive(Debug, Clone, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub short: String,
    pub author: String,
    pub when: String,
    pub subject: String,
}

/// The newest `n` commits of the current branch.
pub fn log(root: &Path, n: usize) -> Vec<Commit> {
    let fmt = "--pretty=format:%H\u{1f}%h\u{1f}%an\u{1f}%ar\u{1f}%s";
    run(root, &["log", &format!("-{n}"), fmt])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut p = l.split('\u{1f}');
            Some(Commit {
                hash: p.next()?.to_string(),
                short: p.next()?.to_string(),
                author: p.next()?.to_string(),
                when: p.next()?.to_string(),
                subject: p.next()?.to_string(),
            })
        })
        .collect()
}

/// A commit's summary and diff as text, cut off at about 200 KB.
pub fn show_commit(root: &Path, hash: &str) -> Result<String, String> {
    if hash.is_empty() || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("That is not a commit.".into());
    }
    let text = run(root, &["show", "--stat", "--patch", "--no-color", hash])?;
    Ok(cut_diff(text))
}

// ---- merge ---------------------------------------------------------------------------

/// Whether a merge is waiting for conflicts to be resolved and committed.
pub fn merge_in_progress(root: &Path) -> bool {
    run(root, &["rev-parse", "-q", "--verify", "MERGE_HEAD"]).is_ok()
}

/// Merges `name` into the current branch. Fast-forwards when it can, else makes a merge
/// commit with git's own message. If it stops on conflicts that is not an error: the merge
/// stays in progress and the conflicting files are listed for the user to resolve.
pub fn merge_branch(root: &Path, name: &str) -> Result<String, String> {
    valid_branch_name(root, name.trim_start_matches("origin/")).or_else(|_| {
        // A remote-tracking name such as origin/main is fine too.
        if branches(root).iter().any(|b| b.name == name) {
            Ok(())
        } else {
            Err("That is not a branch.".to_string())
        }
    })?;
    if current_branch(root).is_none() {
        return Err(
            "You are not on a branch (detached HEAD), so there is nothing to merge into.".into(),
        );
    }
    if merge_in_progress(root) {
        return Err("A merge is already in progress. Finish or abort it first.".into());
    }
    let mut result = run(root, &["merge", "--no-edit", name]);
    // A project that started here and a repository created elsewhere (for example with a
    // README) have no common history. Joining them is what the user asked for by merging.
    if matches!(&result, Err(e) if e.contains("unrelated histories")) {
        result = run(
            root,
            &["merge", "--no-edit", "--allow-unrelated-histories", name],
        );
    }
    match result {
        Ok(out) => Ok(out.lines().next().unwrap_or("Merged.").to_string()),
        Err(_) if merge_in_progress(root) => {
            Ok("Stopped on conflicts. Resolve them below, then commit.".into())
        }
        Err(e) => Err(e),
    }
}

/// The message git prepared for the merge commit.
pub fn merge_message(root: &Path) -> Option<String> {
    let path = run(root, &["rev-parse", "--git-path", "MERGE_MSG"]).ok()?;
    let path = PathBuf::from(path.trim());
    let path = if path.is_absolute() {
        path
    } else {
        root.join(path)
    };
    let text = std::fs::read_to_string(path).ok()?;
    // Drop git's `#` comment lines (the conflict list).
    let msg: Vec<&str> = text.lines().take_while(|l| !l.starts_with('#')).collect();
    let msg = msg.join("\n").trim().to_string();
    (!msg.is_empty()).then_some(msg)
}

/// Gives up the merge in progress and puts the files back as they were before it.
pub fn merge_abort(root: &Path) -> Result<String, String> {
    run(root, &["merge", "--abort"])
}

// ---- clone ---------------------------------------------------------------------------

/// The folder name a clone of `url` should get: the last part of the address without `.git`.
pub fn repo_name_from_url(url: &str) -> Option<String> {
    let u = url.trim().trim_end_matches('/');
    let last = u.rsplit(['/', ':', '\\']).next()?;
    let name = last.strip_suffix(".git").unwrap_or(last).trim();
    let ok = !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    ok.then(|| name.to_string())
}

/// Checks that a clone into `dest` can go ahead: it must not exist, or be an empty folder.
pub fn check_clone_target(dest: &Path) -> Result<(), String> {
    match std::fs::read_dir(dest) {
        Ok(d) => {
            if d.count() == 0 {
                Ok(())
            } else {
                Err(format!(
                    "“{}” already exists and is not empty.",
                    dest.display()
                ))
            }
        }
        Err(_) if dest.exists() => Err(format!("“{}” already exists.", dest.display())),
        Err(_) => Ok(()),
    }
}

/// The `git clone` arguments (after `git`) for a validated address and destination.
pub fn clone_args(url: &str, dest: &Path) -> Result<Vec<String>, String> {
    valid_remote_url(url).map_err(str::to_owned)?;
    check_clone_target(dest)?;
    Ok(vec![
        "clone".into(),
        "--".into(),
        url.trim().to_string(),
        dest.to_string_lossy().into_owned(),
    ])
}

/// Clones a repository. A failure that needs a login says how to retry in a terminal.
pub fn clone_checked(url: &str, dest: &Path) -> Result<String, GitFailure> {
    let args = clone_args(url, dest)?;
    let parent = dest
        .parent()
        .filter(|p| p.is_dir())
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    run_owned(&parent, &args).map_err(|e| with_login_hint(e, args))
}

// ---- conflicts, init -----------------------------------------------------------------

/// Resolves a merge conflict in `rel` by taking our version or theirs, and stages it.
pub fn resolve_conflict(root: &Path, rel: &str, ours: bool) -> Result<String, String> {
    let side = if ours { "--ours" } else { "--theirs" };
    run(root, &["checkout", side, "--", rel])?;
    run(root, &["add", "--", rel])
}

/// `git init` in `dir`.
pub fn init(dir: &Path) -> Result<String, String> {
    run(dir, &["init"])
}

// ---- staging single hunks -------------------------------------------------------------

/// One hunk of a file's diff, ready to be applied on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffHunk {
    /// `@@ -1,3 +1,4 @@ ...`
    pub header: String,
    pub lines: Vec<String>,
}

/// Splits a single file's `git diff` text into its header and hunks.
pub fn split_diff(diff: &str) -> (String, Vec<DiffHunk>) {
    let mut header = String::new();
    let mut hunks: Vec<DiffHunk> = Vec::new();
    // Split on `\n` only: a `\r` at the end of a line is part of a CRLF file's content.
    let body = diff.strip_suffix('\n').unwrap_or(diff);
    for line in body.split('\n').filter(|_| !body.is_empty()) {
        if line.starts_with("@@") {
            hunks.push(DiffHunk {
                header: line.to_string(),
                lines: Vec::new(),
            });
        } else if let Some(h) = hunks.last_mut() {
            h.lines.push(line.to_string());
        } else {
            header.push_str(line);
            header.push('\n');
        }
    }
    (header, hunks)
}

/// The text of a diff as the viewer wants it: a real patch. An untracked file is shown as
/// all additions, and anything before the first `diff --git` line (a commit's author and
/// message, from `git show`) is dropped.
pub fn viewer_patch(text: &str, rel: &str) -> String {
    if let Some(body) = text.strip_prefix("New file ") {
        let lines: Vec<&str> = body.lines().skip(1).collect();
        let name = rel.trim_end_matches('/');
        let mut p = format!(
            "diff --git a/{name} b/{name}\nnew file mode 100644\n--- /dev/null\n+++ b/{name}\n"
        );
        if !lines.is_empty() {
            p.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
            for l in lines {
                p.push_str(l);
                p.push('\n');
            }
        }
        return p;
    }
    match text.find("diff --git ") {
        Some(0) | None => text.to_string(),
        Some(i) if text[..i].ends_with('\n') => text[i..].to_string(),
        Some(_) => text.to_string(),
    }
}

/// A short commit message made on this machine from what is being committed, for when
/// none was typed (nothing is sent anywhere): `Update a.rs and b.rs`, `Add notes.md`.
pub fn suggest_message(changes: &[Change]) -> String {
    let added = |c: &Change| c.index == 'A' || c.worktree == '?';
    let deleted = |c: &Change| c.index == 'D' || (c.index == ' ' && c.worktree == 'D');
    let verb = if changes.iter().all(added) {
        "Add"
    } else if changes.iter().all(deleted) {
        "Remove"
    } else {
        "Update"
    };
    let names: Vec<&str> = changes
        .iter()
        .map(|c| {
            let rel = c.rel.trim_end_matches('/');
            rel.rsplit('/').next().unwrap_or(rel)
        })
        .collect();
    match names.as_slice() {
        [] => "Update files".to_string(),
        [a] => format!("{verb} {a}"),
        [a, b] => format!("{verb} {a} and {b}"),
        [a, b, c] => format!("{verb} {a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{verb} {a}, {b} and {} other files", rest.len()),
    }
}

/// The patch text for one hunk.
pub fn hunk_patch(file_header: &str, hunk: &DiffHunk) -> String {
    let mut p = String::from(file_header);
    p.push_str(&hunk.header);
    p.push('\n');
    for l in &hunk.lines {
        p.push_str(l);
        p.push('\n');
    }
    p
}

/// Stages (or, with `reverse`, unstages) a patch in the index only; the files are untouched.
pub fn apply_to_index(root: &Path, patch: &str, reverse: bool) -> Result<String, String> {
    use std::io::Write;
    let mut cmd = Command::new("git");
    agents::quiet_std(&mut cmd)
        .arg("-C")
        .arg(root)
        // `nowarn`: stage the lines exactly, whatever `apply.whitespace` the user configured.
        .args([
            "apply",
            "--cached",
            "--recount",
            "--unidiff-zero",
            "--whitespace=nowarn",
        ])
        .args(reverse.then_some("--reverse"))
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("could not run git: {e}"))?;
    if let Some(mut si) = child.stdin.take() {
        si.write_all(patch.as_bytes())
            .map_err(|e| format!("could not send the change to git: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("could not run git: {e}"))?;
    if out.status.success() {
        Ok(String::new())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

// ---- gutter markers ------------------------------------------------------------------

/// What happened to a line, as the editor's gutter shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    Added,
    Modified,
    /// Lines were removed just above this row.
    Deleted,
}

/// A marked line (zero-based row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineMark {
    pub row: usize,
    pub kind: MarkKind,
}

/// Turns `git diff -U0` output into marked rows.
pub fn parse_hunks(diff: &str) -> Vec<LineMark> {
    fn range(s: &str) -> Option<(usize, usize)> {
        let s = s.trim_start_matches(['-', '+']);
        match s.split_once(',') {
            Some((a, b)) => Some((a.parse().ok()?, b.parse().ok()?)),
            None => Some((s.parse().ok()?, 1)),
        }
    }
    let mut marks = Vec::new();
    for line in diff.lines().filter(|l| l.starts_with("@@ ")) {
        let mut parts = line.split_whitespace().skip(1);
        let (Some(old), Some(new)) = (parts.next(), parts.next()) else {
            continue;
        };
        let (Some((_, old_len)), Some((start, new_len))) = (range(old), range(new)) else {
            continue;
        };
        if new_len == 0 {
            // `start` is the line before the removal (1-based), so the next row is `start`.
            marks.push(LineMark {
                row: start,
                kind: MarkKind::Deleted,
            });
            continue;
        }
        for i in 0..new_len {
            let kind = if i < old_len {
                MarkKind::Modified
            } else {
                MarkKind::Added
            };
            marks.push(LineMark {
                row: start - 1 + i,
                kind,
            });
        }
    }
    marks
}

/// Lines of `path` that differ from the last commit. A file git does not know yet has no
/// diff; the caller marks all of it as added.
pub fn file_marks(root: &Path, path: &Path) -> Vec<LineMark> {
    let p = path.to_string_lossy();
    run(
        root,
        &[
            "diff",
            "HEAD",
            "-U0",
            "--no-color",
            "--no-ext-diff",
            "--",
            &p,
        ],
    )
    .map(|d| parse_hunks(&d))
    .unwrap_or_default()
}

#[cfg(test)]
mod tests;
