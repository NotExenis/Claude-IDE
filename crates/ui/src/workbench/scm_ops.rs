//! What the Source Control panel can do beyond staging and committing: branches, remotes,
//! stashes, history, discarding, amending, conflicts and single hunks. Everything that
//! deletes or overwrites goes through `ScmConfirm` first, and discarded changes are kept in
//! the stash so they can be brought back.
use super::scm::ScmDiff;
use super::{SidebarMode, Workbench};
use crate::bridge;
use crate::git::{self, GitFailure};
use gpui_kit::*;
use std::path::PathBuf;

/// Which of the collapsible sections are open.
#[derive(Default, Clone, Copy)]
pub struct ScmOpen {
    pub stashes: bool,
    pub remotes: bool,
    pub history: bool,
}

/// The inline form at the top of the panel.
#[derive(Clone, PartialEq)]
pub enum ScmPrompt {
    /// Clone a repository: address and the folder to put it in.
    Clone,
    NewBranch,
    AddRemote,
    EditRemote(String),
    StashSave,
}

/// Something that needs an explicit yes before it happens.
#[derive(Clone, PartialEq)]
pub enum ScmConfirm {
    /// Discard changes: tracked files go to the stash, untracked ones to the trash.
    Discard {
        tracked: Vec<String>,
        untracked: Vec<String>,
    },
    /// Merge this branch into the current one.
    Merge {
        branch: String,
        into: String,
    },
    /// Give up the merge in progress.
    AbortMerge,
    DeleteBranch(String),
    RemoveRemote(String),
    DropStash(String),
    /// Amending a commit that is already on the remote rewrites published history.
    AmendPublished,
}

impl ScmConfirm {
    /// The question shown to the user, and the label of the yes button.
    pub fn question(&self) -> (String, &'static str) {
        match self {
            Self::Discard { tracked, untracked } => {
                let n = tracked.len() + untracked.len();
                let what = if n == 1 {
                    tracked
                        .iter()
                        .chain(untracked)
                        .next()
                        .cloned()
                        .unwrap_or_default()
                } else {
                    format!("{n} files")
                };
                let mut text = format!("Discard all changes to {what}?");
                if !tracked.is_empty() {
                    text.push_str(
                        " Edits to tracked files are put in the stash, so you can get them back.",
                    );
                }
                if !untracked.is_empty() {
                    text.push_str(" New (untracked) files are moved to the trash.");
                }
                (text, "Discard")
            }
            Self::Merge { branch, into } => (
                format!(
                    "Merge “{branch}” into “{into}”? If some files conflict, the merge stays open \
                     so you can resolve them here."
                ),
                "Merge",
            ),
            Self::AbortMerge => (
                "Abort the merge? The files go back to how they were before it started, and any \
                 conflict fixes you made are lost."
                    .into(),
                "Abort merge",
            ),
            Self::DeleteBranch(b) => (
                format!("Delete the branch “{b}”? Git refuses if it has commits that are not merged."),
                "Delete branch",
            ),
            Self::RemoveRemote(r) => (
                format!("Remove the remote “{r}” from this repository? The remote itself is not touched."),
                "Remove",
            ),
            Self::DropStash(_) => (
                "Delete this stash for good? Its changes cannot be brought back afterwards.".into(),
                "Delete stash",
            ),
            Self::AmendPublished => (
                "This commit is already on the remote. Amending it rewrites history there, and \
                 the next push will be refused unless it is forced."
                    .into(),
                "Amend anyway",
            ),
        }
    }
}

type Op = Box<dyn FnOnce(PathBuf) -> Result<String, GitFailure> + Send>;

/// Where a clone goes by default: the user's Documents folder if there is one, else home.
fn default_clone_parent() -> String {
    let home = std::env::home_dir().unwrap_or_default();
    let docs = home.join("Documents");
    if docs.is_dir() { docs } else { home }
        .to_string_lossy()
        .into_owned()
}

impl Workbench {
    /// Reloads branches, remotes, stashes and history (only while the panel is on screen).
    pub(crate) fn refresh_scm_extras(&mut self, cx: &mut Context<Self>) {
        if self.sidebar != SidebarMode::Git {
            return;
        }
        let Some(root) = self.git.as_ref().map(|g| g.root.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let data = bridge::run(async move {
                tokio::task::spawn_blocking(move || {
                    (
                        git::branches(&root),
                        git::remotes(&root),
                        git::stashes(&root),
                        git::log(&root, 30),
                    )
                })
                .await
                .unwrap_or_default()
            })
            .await
            .unwrap_or_default();
            this.update(cx, |this, cx| {
                let (b, r, s, h) = data;
                if (&b, &r, &s, &h)
                    != (
                        &this.scm_branches,
                        &this.scm_remotes,
                        &this.scm_stashes,
                        &this.scm_history,
                    )
                {
                    this.scm_branches = b;
                    this.scm_remotes = r;
                    this.scm_stashes = s;
                    this.scm_history = h;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Runs one git operation through the panel's usual busy/refresh/error handling.
    fn scm_do(&mut self, ok: &'static str, window: &mut Window, cx: &mut Context<Self>, op: Op) {
        self.scm_run(ok, window, cx, op);
    }

    // ---- prompts and confirmations ----

    pub(crate) fn scm_open_prompt(
        &mut self,
        prompt: ScmPrompt,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (a, b) = match &prompt {
            ScmPrompt::NewBranch | ScmPrompt::StashSave => (String::new(), String::new()),
            ScmPrompt::Clone => (String::new(), default_clone_parent()),
            ScmPrompt::AddRemote => (
                if self.scm_remotes.iter().any(|r| r.name == "origin") {
                    String::new()
                } else {
                    "origin".into()
                },
                String::new(),
            ),
            ScmPrompt::EditRemote(name) => (
                name.clone(),
                self.scm_remotes
                    .iter()
                    .find(|r| &r.name == name)
                    .map(|r| r.url.clone())
                    .unwrap_or_default(),
            ),
        };
        self.scm_prompt_a
            .update(cx, |s, cx| s.set_value(a, window, cx));
        self.scm_prompt_b
            .update(cx, |s, cx| s.set_value(b, window, cx));
        self.scm_prompt = Some(prompt);
        self.scm_confirm = None;
        let first = self.scm_prompt_a.clone();
        first.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn scm_cancel_prompt(&mut self, cx: &mut Context<Self>) {
        self.scm_prompt = None;
        self.scm_push_after_add = false;
        cx.notify();
    }

    pub(crate) fn scm_submit_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.scm_prompt.clone() else {
            return;
        };
        let a = self.scm_prompt_a.read(cx).value().trim().to_string();
        let b = self.scm_prompt_b.read(cx).value().trim().to_string();
        self.scm_prompt = None;
        match prompt {
            ScmPrompt::Clone => self.start_clone(a, b, window, cx),
            ScmPrompt::NewBranch => self.scm_do(
                "Branch created.",
                window,
                cx,
                Box::new(move |root| git::create_branch(&root, &a).map_err(Into::into)),
            ),
            ScmPrompt::AddRemote => {
                if std::mem::take(&mut self.scm_push_after_add) {
                    // The push was what asked for a remote: add it, then push.
                    self.scm_check_after = Some(a.clone());
                    self.scm_do(
                        "Remote added and pushed.",
                        window,
                        cx,
                        Box::new(move |root| {
                            git::add_remote(&root, &a, &b)?;
                            git::push_checked(&root).map_err(|mut f| {
                                if f.login_command.is_none() {
                                    f.message = format!(
                                        "The remote “{a}” was added, but the push failed: {}",
                                        f.message
                                    );
                                }
                                f
                            })
                        }),
                    );
                } else {
                    self.scm_check_after = Some(a.clone());
                    self.scm_do(
                        "",
                        window,
                        cx,
                        Box::new(move |root| git::add_remote(&root, &a, &b).map_err(Into::into)),
                    );
                }
            }
            ScmPrompt::EditRemote(name) => {
                self.scm_check_after = Some(name.clone());
                self.scm_do(
                    "",
                    window,
                    cx,
                    Box::new(move |root| git::set_remote_url(&root, &name, &b).map_err(Into::into)),
                );
            }
            ScmPrompt::StashSave => self.scm_do(
                "Changes stashed.",
                window,
                cx,
                Box::new(move |root| git::stash_save(&root, &a).map_err(Into::into)),
            ),
        }
    }

    pub(crate) fn scm_ask(&mut self, confirm: ScmConfirm, cx: &mut Context<Self>) {
        self.scm_confirm = Some(confirm);
        self.scm_prompt = None;
        cx.notify();
    }

    pub(crate) fn scm_cancel_confirm(&mut self, cx: &mut Context<Self>) {
        self.scm_confirm = None;
        cx.notify();
    }

    /// The user said yes.
    pub(crate) fn scm_confirmed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.scm_confirm.take() else {
            return;
        };
        match confirm {
            ScmConfirm::Discard { tracked, untracked } => self.scm_do(
                "Changes discarded.",
                window,
                cx,
                Box::new(move |root| {
                    git::discard_tracked(&root, &tracked)?;
                    for rel in &untracked {
                        let path = root.join(rel.trim_end_matches('/'));
                        trash::delete(&path)
                            .map_err(|e| format!("Could not move {rel} to the trash: {e}"))?;
                    }
                    Ok(String::new())
                }),
            ),
            ScmConfirm::Merge { branch, .. } => self.scm_do(
                "Merge:",
                window,
                cx,
                Box::new(move |root| git::merge_branch(&root, &branch).map_err(Into::into)),
            ),
            ScmConfirm::AbortMerge => self.scm_do(
                "Merge aborted.",
                window,
                cx,
                Box::new(move |root| git::merge_abort(&root).map_err(Into::into)),
            ),
            ScmConfirm::DeleteBranch(name) => self.scm_do(
                "Branch deleted.",
                window,
                cx,
                Box::new(move |root| git::delete_branch(&root, &name).map_err(Into::into)),
            ),
            ScmConfirm::RemoveRemote(name) => self.scm_do(
                "Remote removed.",
                window,
                cx,
                Box::new(move |root| git::remove_remote(&root, &name).map_err(Into::into)),
            ),
            ScmConfirm::DropStash(id) => self.scm_do(
                "Stash deleted.",
                window,
                cx,
                Box::new(move |root| git::stash_drop(&root, &id).map_err(Into::into)),
            ),
            ScmConfirm::AmendPublished => self.scm_amend_now(window, cx),
        }
    }

    // ---- plain operations ----

    pub(crate) fn scm_switch_branch(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scm_do(
            "",
            window,
            cx,
            Box::new(move |root| git::switch_branch(&root, &name).map_err(Into::into)),
        );
    }

    pub(crate) fn scm_fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scm_do("Fetched.", window, cx, Box::new(git::fetch_checked_boxed));
    }

    pub(crate) fn scm_init(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = self.workspace.clone().filter(|_| self.remote.is_none()) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let d = dir.clone();
            let res = bridge::run(async move {
                tokio::task::spawn_blocking(move || git::init(&d))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
            })
            .await
            .and_then(|r| r);
            this.update_in(cx, |this, window, cx| {
                match res {
                    Ok(_) => this.info_notice = "Repository created.".into(),
                    Err(e) => this.notice = format!("git: {e}"),
                }
                this.git_polling = false;
                this.poll_git(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn scm_stash_apply(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scm_do(
            "Stash applied (it is still in the list).",
            window,
            cx,
            Box::new(move |root| git::stash_apply(&root, &id).map_err(Into::into)),
        );
    }

    /// Asks before discarding the given changes (relative paths and whether each is untracked).
    pub(crate) fn scm_discard(&mut self, items: Vec<(String, bool)>, cx: &mut Context<Self>) {
        let (untracked, tracked): (Vec<_>, Vec<_>) = items.into_iter().partition(|(_, u)| *u);
        if tracked.is_empty() && untracked.is_empty() {
            return;
        }
        self.scm_ask(
            ScmConfirm::Discard {
                tracked: tracked.into_iter().map(|(p, _)| p).collect(),
                untracked: untracked.into_iter().map(|(p, _)| p).collect(),
            },
            cx,
        );
    }

    pub(crate) fn scm_resolve(
        &mut self,
        rel: String,
        ours: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scm_do(
            "Conflict resolved.",
            window,
            cx,
            Box::new(move |root| git::resolve_conflict(&root, &rel, ours).map_err(Into::into)),
        );
    }

    /// Marks a conflicted file as resolved as it is (after editing it by hand).
    pub(crate) fn scm_mark_resolved(
        &mut self,
        rel: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scm_stage(vec![rel], window, cx);
    }

    // ---- amend ----

    /// Turns "amend the last commit" on or off; on, the message box starts from that commit's.
    pub(crate) fn scm_toggle_amend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scm_amend = !self.scm_amend;
        if self.scm_amend {
            if let Some(root) = self.git.as_ref().map(|g| g.root.clone()) {
                cx.spawn_in(window, async move |this, cx| {
                    let msg = bridge::run(async move {
                        tokio::task::spawn_blocking(move || git::last_commit_message(&root))
                            .await
                            .ok()
                            .flatten()
                    })
                    .await
                    .ok()
                    .flatten();
                    this.update_in(cx, |this, window, cx| {
                        if let (true, Some(m)) = (this.scm_amend, msg) {
                            this.scm_input
                                .update(cx, |s, cx| s.set_value(m, window, cx));
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// The commit button while amending: asks first if the commit is already on the remote.
    pub(crate) fn scm_amend_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let published = self
            .git
            .as_ref()
            .is_some_and(|g| g.upstream.is_some() && g.ahead == 0);
        if published {
            self.scm_ask(ScmConfirm::AmendPublished, cx);
        } else {
            self.scm_amend_now(window, cx);
        }
    }

    fn scm_amend_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let msg = self.scm_input.read(cx).value().trim().to_string();
        self.scm_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.scm_amend = false;
        self.scm_do(
            "Commit amended.",
            window,
            cx,
            Box::new(move |root| git::amend(&root, Some(&msg)).map_err(Into::into)),
        );
    }

    // ---- history and hunks ----

    pub(crate) fn scm_show_commit(
        &mut self,
        hash: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.git.as_ref().map(|g| g.root.clone()) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let h = hash.clone();
            let text = bridge::run(async move {
                tokio::task::spawn_blocking(move || git::show_commit(&root, &h))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
            })
            .await
            .and_then(|r| r)
            .unwrap_or_else(|e| e);
            this.update(cx, |this, cx| {
                this.scm_diff = Some(ScmDiff {
                    rel: title,
                    staged: false,
                    text,
                    header: String::new(),
                    hunks: Vec::new(),
                    commit: true,
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Stages (or, for a staged diff, unstages) one hunk of the diff on screen.
    pub(crate) fn scm_apply_hunk(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.scm_diff.as_ref().filter(|d| !d.commit) else {
            return;
        };
        let Some(hunk) = d.hunks.get(index) else {
            return;
        };
        let patch = git::hunk_patch(&d.header, hunk);
        let (rel, staged) = (d.rel.clone(), d.staged);
        self.scm_reshow = Some((rel, staged, false));
        self.scm_do(
            "",
            window,
            cx,
            Box::new(move |root| git::apply_to_index(&root, &patch, staged).map_err(Into::into)),
        );
    }

    // ---- merge ----

    /// Asks before merging `branch` into the current branch.
    pub(crate) fn scm_merge(&mut self, branch: String, cx: &mut Context<Self>) {
        let Some(into) = self.git.as_ref().map(|g| g.branch.clone()) else {
            return;
        };
        self.scm_ask(ScmConfirm::Merge { branch, into }, cx);
    }

    /// While a merge is open, puts git's prepared message in the empty message box (once).
    pub(crate) fn prefill_merge_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let merging = self.git.as_ref().is_some_and(|g| g.merging);
        if !merging {
            self.scm_merge_prefilled = false;
            return;
        }
        if self.scm_merge_prefilled || !self.scm_input.read(cx).value().trim().is_empty() {
            return;
        }
        let Some(root) = self.git.as_ref().map(|g| g.root.clone()) else {
            return;
        };
        self.scm_merge_prefilled = true;
        cx.spawn_in(window, async move |this, cx| {
            let msg = bridge::run(async move {
                tokio::task::spawn_blocking(move || git::merge_message(&root))
                    .await
                    .ok()
                    .flatten()
            })
            .await
            .ok()
            .flatten();
            this.update_in(cx, |this, window, cx| {
                if let Some(m) = msg {
                    if this.scm_input.read(cx).value().trim().is_empty() {
                        this.scm_input
                            .update(cx, |s, cx| s.set_value(m, window, cx));
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    // ---- clone ----

    /// Opens the clone form (the panel is shown, whether or not a folder is open).
    pub(crate) fn scm_open_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar(SidebarMode::Git, cx);
        self.scm_open_prompt(ScmPrompt::Clone, window, cx);
    }

    /// The "Browse…" button of the clone form: pick the folder to clone into.
    pub(crate) fn scm_browse_clone_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Clone into".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(dir) = paths.into_iter().next() {
                    this.update_in(cx, |this, window, cx| {
                        let text = dir.to_string_lossy().into_owned();
                        this.scm_prompt_b
                            .update(cx, |s, cx| s.set_value(text, window, cx));
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    /// Clones `url` into `<parent>/<name of the repository>` and opens it. If git needs a
    /// login, the clone runs in the terminal instead (git asks there) and the folder is
    /// opened as soon as it appears.
    fn start_clone(
        &mut self,
        url: String,
        parent: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cloning {
            return;
        }
        let Some(name) = git::repo_name_from_url(&url) else {
            self.notice = "Could not tell the repository's name from that address.".into();
            cx.notify();
            return;
        };
        let parent = PathBuf::from(parent);
        if !parent.is_dir() {
            self.notice = format!("“{}” is not a folder.", parent.display());
            cx.notify();
            return;
        }
        let dest = parent.join(name);
        self.cloning = true;
        self.info_notice = format!("Cloning into {}…", dest.display());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (u, d) = (url.clone(), dest.clone());
            let res = bridge::run(async move {
                tokio::task::spawn_blocking(move || git::clone_checked(&u, &d))
                    .await
                    .map_err(|e| GitFailure::from(e.to_string()))
                    .and_then(|r| r)
            })
            .await
            .map_err(GitFailure::from)
            .and_then(|r| r);
            this.update_in(cx, |this, window, cx| {
                this.cloning = false;
                match res {
                    Ok(_) => {
                        this.info_notice = format!("Cloned into {}.", dest.display());
                        this.set_workspace(dest, window, cx);
                    }
                    Err(f) => match f.login_command {
                        Some(command) => {
                            this.info_notice = "Git needs you to sign in. Enter your details in \
                                the terminal below; the folder opens when the clone finishes."
                                .into();
                            this.pending_clone = Some(dest);
                            this.run_in_terminal(command, "git clone".into(), window, cx);
                        }
                        None => {
                            this.info_notice.clear();
                            this.notice = format!("git: {}", f.message);
                        }
                    },
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Opens a clone that finished in the terminal (called from the 2-second tick).
    pub(crate) fn check_pending_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dest) = self.pending_clone.clone() else {
            return;
        };
        if dest.join(".git").exists() {
            self.pending_clone = None;
            self.info_notice = format!("Cloned into {}.", dest.display());
            self.set_workspace(dest, window, cx);
        }
    }

    // ---- remote checks ----

    /// Looks whether a remote's address works (`git ls-remote`, which changes nothing) and
    /// shows the result next to the remote. With `announce`, also as a message: this is what
    /// tells you a remote you just added is right.
    pub(crate) fn scm_check_remote(
        &mut self,
        name: String,
        announce: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.git.as_ref().map(|g| g.root.clone()) else {
            return;
        };
        self.scm_remote_checks.insert(name.clone(), None);
        self.scm_open.remotes = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let n = name.clone();
            let result = bridge::run(async move {
                tokio::task::spawn_blocking(move || git::check_remote(&root, &n))
                    .await
                    .unwrap_or(git::RemoteCheck::Unreachable(
                        "the check did not finish".into(),
                    ))
            })
            .await
            .unwrap_or(git::RemoteCheck::Unreachable(
                "the check did not finish".into(),
            ));
            this.update(cx, |this, cx| {
                if announce {
                    let (text, bad) = describe_check(&name, &result);
                    if bad {
                        this.notice = text;
                    } else {
                        this.info_notice = text;
                    }
                }
                this.scm_remote_checks.insert(name, Some(result));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// One sentence about a remote check, and whether it is bad news.
pub fn describe_check(name: &str, check: &git::RemoteCheck) -> (String, bool) {
    match check {
        git::RemoteCheck::Reachable(0) => (
            format!("Remote “{name}” works and is empty. Push to publish this branch there."),
            false,
        ),
        git::RemoteCheck::Reachable(n) => (
            format!("Remote “{name}” works ({n} branch(es) there)."),
            false,
        ),
        git::RemoteCheck::NeedsLogin => (
            format!(
                "Remote “{name}” is added. GitHub and similar servers ask you to sign in; \
                 pushing will open the terminal for that."
            ),
            false,
        ),
        git::RemoteCheck::Unreachable(why) => (
            format!(
                "Remote “{name}” is added, but git cannot reach it: {why}. Check the address \
                 (the pencil button changes it)."
            ),
            true,
        ),
    }
}
