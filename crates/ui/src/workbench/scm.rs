//! The Source Control panel: what changed, stage and unstage, commit, pull, push, and a
//! look at each file's diff. All of it runs the system `git`. Anything that discards work
//! asks first (`scm_ops::ScmConfirm`), and discarded edits are kept in the stash.
use super::{SidebarMode, Status, Workbench};
use crate::bridge;
use crate::git::{self, Change};
use crate::widgets::{icon_button, section_label};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::diff::{Diff, DiffFile, DiffMode, DiffState};
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;
use store::Provider;

/// The hover card of a Source Control row. It opens at once with "Loading…" and fills in
/// when `git diff` for that one file returns (run off the UI thread, like the diff panel).
fn scm_hover_card(
    root: PathBuf,
    rel: String,
    staged: bool,
    untracked: bool,
    letter: char,
    cx: &mut App,
) -> AnyView {
    use super::change_preview::{git_diff_lines, ChangeKind, ChangePreview};
    let card = cx.new(|_| ChangePreview {
        rel: rel.clone(),
        kind: ChangeKind::from_git(letter),
        note: staged.then_some("Staged"),
        hunks: 0,
        hunks_reverted: 0,
        diff: None,
        error: None,
        hint: "Click to see the full diff.",
    });
    let weak = card.downgrade();
    cx.spawn(async move |cx| {
        let text = bridge::run(async move {
            tokio::task::spawn_blocking(move || git::diff(&root, &rel, staged, untracked))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r)
        })
        .await
        .and_then(|r| r);
        weak.update(cx, |c, cx| {
            match text {
                Ok(t) => {
                    let (lines, hunks) = git_diff_lines(&t);
                    c.diff = Some(lines);
                    c.hunks = hunks;
                }
                Err(e) => c.error = Some(e),
            }
            cx.notify();
        })
        .ok();
    })
    .detach();
    card.into()
}

/// The diff shown under the change lists.
pub struct ScmDiff {
    pub rel: String,
    pub staged: bool,
    pub text: String,
    /// The file header and hunks of a file diff, to stage them one by one.
    pub header: String,
    pub hunks: Vec<git::DiffHunk>,
    /// Showing a whole commit (history), not a working-tree change.
    pub commit: bool,
    /// The side-by-side viewer (syntax highlighted like the editor), when the diff parsed.
    pub view: Option<Entity<DiffState>>,
}

impl ScmDiff {
    /// Builds the diff and its viewer.
    pub fn new(
        rel: String,
        staged: bool,
        text: String,
        (header, hunks): (String, Vec<git::DiffHunk>),
        commit: bool,
        cx: &mut Context<Workbench>,
    ) -> Self {
        let files = DiffFile::parse(&git::viewer_patch(&text, &rel)).unwrap_or_default();
        let view = (!files.is_empty()).then(|| {
            cx.new(|cx| {
                DiffState::new(files, cx)
                    .with_mode(DiffMode::Split)
                    .with_context_lines(Some(5))
            })
        });
        Self {
            rel,
            staged,
            text,
            header,
            hunks,
            commit,
            view,
        }
    }
}

impl Workbench {
    pub(crate) fn show_source_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sidebar(SidebarMode::Git, cx);
        self.git_polling = false;
        self.poll_git(window, cx);
        self.refresh_scm_extras(cx);
    }

    /// Runs a git operation off-thread, then refreshes the status. `ok` is the message shown
    /// on success; failures show git's own error.
    pub(super) fn scm_run(
        &mut self,
        ok: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        op: impl FnOnce(PathBuf) -> Result<String, git::GitFailure> + Send + 'static,
    ) {
        let Some(root) = self.git.as_ref().map(|g| g.root.clone()) else {
            return;
        };
        if self.scm_busy {
            return;
        }
        self.scm_busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = bridge::run(async move {
                tokio::task::spawn_blocking(move || op(root))
                    .await
                    .map_err(|e| git::GitFailure::from(e.to_string()))
                    .and_then(|r| r)
            })
            .await
            .map_err(git::GitFailure::from)
            .and_then(|r| r);
            this.update_in(cx, |this, window, cx| {
                this.scm_busy = false;
                match res {
                    Ok(out) => {
                        this.scm_diff = None;
                        // After staging a hunk the same diff is shown again, updated.
                        if let Some((rel, staged, untracked)) = this.scm_reshow.take() {
                            this.scm_show_diff(rel, staged, untracked, window, cx);
                        }
                        // A remote that was just added or changed is checked, so the user
                        // sees whether its address works.
                        if let Some(name) = this.scm_check_after.take() {
                            this.scm_check_remote(name, true, window, cx);
                        }
                        if !ok.is_empty() {
                            let detail = out.lines().last().unwrap_or("").trim();
                            this.info_notice = if detail.is_empty() || ok == "Committed." {
                                ok.to_string()
                            } else {
                                format!("{ok} {detail}")
                            };
                        }
                    }
                    Err(e) => {
                        this.scm_reshow = None;
                        let git::GitFailure {
                            message,
                            login_command,
                            no_remote,
                        } = e;
                        if no_remote {
                            // Nowhere to push yet: ask for the address, then push for them.
                            this.scm_open.remotes = true;
                            this.scm_push_after_add = true;
                            this.scm_open_prompt(super::scm_ops::ScmPrompt::AddRemote, window, cx);
                            this.info_notice = "This project has no remote yet. Enter its address \
                                (for example the GitHub repository's URL) and it will be pushed."
                                .into();
                            this.git_polling = false;
                            this.poll_git(window, cx);
                            this.refresh_scm_extras(cx);
                            cx.notify();
                            return;
                        }
                        match login_command {
                            // Git needs a login: it asks in a real terminal, never in this app.
                            Some(command) => {
                                this.info_notice =
                                    "Git needs you to sign in. Enter your details in the \
                                    terminal below; they go straight to git, not to this app."
                                        .into();
                                this.run_in_terminal(command, "git".into(), window, cx);
                            }
                            None => this.notice = format!("git: {message}"),
                        }
                    }
                }
                this.git_polling = false;
                this.poll_git(window, cx);
                this.refresh_scm_extras(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn scm_stage(
        &mut self,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scm_run("", window, cx, move |root| {
            git::stage(&root, &paths).map_err(Into::into)
        });
    }

    pub(crate) fn scm_unstage(
        &mut self,
        paths: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scm_run("", window, cx, move |root| {
            git::unstage(&root, &paths).map_err(Into::into)
        });
    }

    pub(crate) fn scm_commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scm_amend {
            return self.scm_amend_commit(window, cx);
        }
        let typed = self.scm_input.read(cx).value().trim().to_string();
        let Some(g) = self.git.as_ref() else {
            return;
        };
        let has_staged = g.changes.iter().any(Change::is_staged);
        let merging = g.merging;
        // Nothing staged but other changes exist: commit them all, like VS Code does.
        let stage_all = !has_staged
            && !merging
            && g.changes
                .iter()
                .any(|c| c.is_unstaged() && !c.is_conflict());
        if !(has_staged || merging || stage_all) {
            return;
        }
        // No message typed: a short one is made from the files being committed.
        let msg = if !typed.is_empty() || merging {
            typed
        } else {
            let included: Vec<Change> = g
                .changes
                .iter()
                .filter(|c| !c.is_conflict() && if has_staged { c.is_staged() } else { true })
                .cloned()
                .collect();
            git::suggest_message(&included)
        };
        if msg.is_empty() {
            return;
        }
        self.scm_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.scm_run("Committed and pushed", window, cx, move |root| {
            if stage_all {
                git::stage(&root, &[".".to_string()])?;
            }
            git::commit(&root, &msg)?;
            git::push_checked(&root).map_err(|mut f| {
                if f.login_command.is_none() && !f.no_remote {
                    f.message = format!("Committed, but the push failed: {}", f.message);
                }
                f
            })
        });
    }

    /// Asks Claude to write the commit message for what is staged. Only the staged diff (cut
    /// to a size limit) is sent, and only because the button was pressed.
    pub(crate) fn scm_write_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.git.as_ref().map(|g| g.root.clone()) else {
            return;
        };
        if self.scm_ai_busy {
            return;
        }
        let account = self
            .selected
            .into_iter()
            .filter_map(|id| self.accounts.iter().find(|r| r.account.id == id))
            .chain(self.accounts.iter())
            .find(|r| r.status == Status::Ready && r.account.provider == Provider::Claude)
            .map(|r| r.account.clone());
        let Some(account) = account else {
            self.notice = "Writing a message needs a signed-in Claude account.".into();
            cx.notify();
            return;
        };
        self.scm_ai_busy = true;
        cx.notify();
        let dir = PathBuf::from(&account.dir);
        cx.spawn_in(window, async move |this, cx| {
            let res = bridge::run(async move {
                let prompt = tokio::task::spawn_blocking(move || git::commit_message_prompt(&root))
                    .await
                    .map_err(|e| e.to_string())??;
                agents::claude::complete(&dir, prompt)
                    .await
                    .map_err(|e| e.to_string())
            })
            .await
            .and_then(|r| r);
            this.update_in(cx, |this, window, cx| {
                this.scm_ai_busy = false;
                match res {
                    Ok(text) => {
                        let msg = git::clean_message(&text);
                        this.scm_input
                            .update(cx, |s, cx| s.set_value(msg, window, cx));
                    }
                    Err(e) => this.notice = format!("Could not write a message: {e}"),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn scm_pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scm_run("Pull:", window, cx, |root| git::pull_checked(&root));
    }

    pub(crate) fn scm_push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Whether there is a remote is decided by git itself (not by the cached list, which
        // may not have caught up with a remote that was just added).
        self.scm_run("Pushed", window, cx, |root| git::push_checked(&root));
    }

    /// Loads the diff of one change into the panel.
    pub(crate) fn scm_show_diff(
        &mut self,
        rel: String,
        staged: bool,
        untracked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.git.as_ref().map(|g| g.root.clone()) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let r = rel.clone();
            let text = bridge::run(async move {
                tokio::task::spawn_blocking(move || git::diff(&root, &r, staged, untracked))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r)
            })
            .await
            .and_then(|r| r)
            .unwrap_or_else(|e| e);
            this.update(cx, |this, cx| {
                // A new (untracked) file has no hunks to pick from.
                let (header, hunks) = if untracked {
                    (String::new(), Vec::new())
                } else {
                    git::split_diff(&text)
                };
                this.scm_diff = Some(ScmDiff::new(rel, staged, text, (header, hunks), false, cx));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn sidebar_git(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let head = div()
            .flex()
            .items_center()
            .h(px(34.))
            .pt_3()
            .child(section_label("Source Control", &theme).flex_1())
            .child(
                icon_button("scm-refresh", IconName::Replace, "Refresh").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.git_polling = false;
                        this.poll_git(window, cx);
                    },
                )),
            );
        let wrap = |body: AnyElement| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap_2()
                .px_3()
                .child(head)
                .child(body)
        };
        let Some(g) = self.git.clone() else {
            let msg = if self.remote.is_some() {
                "Source control works on local folders."
            } else if self.workspace.is_none() {
                "Open a folder first."
            } else {
                "This folder is not a git repository."
            };
            let can_init = self.workspace.is_some() && self.remote.is_none();
            return wrap(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(msg),
                    )
                    .children(self.scm_prompt_view(cx))
                    .children(can_init.then(|| {
                        Button::new("scm-init")
                            .primary()
                            .small()
                            .icon(Icon::new(IconName::GitBranch))
                            .label("Initialize repository")
                            .tooltip("Runs git init in this folder")
                            .on_click(cx.listener(|this, _, w, cx| this.scm_init(w, cx)))
                    }))
                    .child(
                        Button::new("scm-clone")
                            .small()
                            .icon(Icon::new(IconName::CloudDownload))
                            .label("Clone a repository…")
                            .tooltip("Download a project from GitHub or another server")
                            .disabled(self.cloning)
                            .on_click(cx.listener(|this, _, w, cx| this.scm_open_clone(w, cx))),
                    )
                    .into_any_element(),
            );
        };
        let conflicts: Vec<Change> = g
            .changes
            .iter()
            .filter(|c| c.is_conflict())
            .cloned()
            .collect();
        let staged: Vec<Change> = g
            .changes
            .iter()
            .filter(|c| c.is_staged() && !c.is_conflict())
            .cloned()
            .collect();
        let unstaged: Vec<Change> = g
            .changes
            .iter()
            .filter(|c| c.is_unstaged() && !c.is_conflict())
            .cloned()
            .collect();
        let busy = self.scm_busy;
        let has_message = !self.scm_input.read(cx).value().trim().is_empty();
        let amend = self.scm_amend;
        // A merge can be finished without staged changes (git makes the merge commit).
        let stage_all = staged.is_empty() && !g.merging && !unstaged.is_empty();
        // Without a typed message a short one is made automatically (but amending needs one).
        let can_commit = !busy
            && (has_message || (!amend && !g.merging))
            && (amend || g.merging || !staged.is_empty() || stage_all);

        let mut sync = div().flex().flex_wrap().gap_1p5();
        sync = sync
            .child(
                Button::new("scm-commit")
                    .primary()
                    .small()
                    .icon(Icon::new(IconName::Check))
                    .label(if amend {
                        "Amend commit".to_string()
                    } else if stage_all {
                        format!("Commit all & push ({})", unstaged.len())
                    } else {
                        format!("Commit & push ({})", staged.len())
                    })
                    .tooltip(if busy {
                        "Another git operation is still running"
                    } else if !has_message {
                        "No message typed: a short one is made from the file names"
                    } else {
                        "Commit, then push to the remote"
                    })
                    .disabled(!can_commit)
                    .on_click(cx.listener(|this, _, w, cx| this.scm_commit(w, cx))),
            )
            .child(
                Button::new("scm-pull")
                    .small()
                    .icon(Icon::new(IconName::ArrowDown))
                    .label(if g.behind > 0 {
                        format!("Pull {}", g.behind)
                    } else {
                        "Pull".into()
                    })
                    .tooltip("Fast-forward pull")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, w, cx| this.scm_pull(w, cx))),
            )
            .child(
                Button::new("scm-push")
                    .small()
                    .icon(Icon::new(IconName::ArrowUp))
                    .label(if g.ahead > 0 {
                        format!("Push {}", g.ahead)
                    } else {
                        "Push".into()
                    })
                    .tooltip(match g.upstream.as_deref() {
                        Some(u) => format!("Push to {u}"),
                        None => "Push (sets up the remote branch)".to_string(),
                    })
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, w, cx| this.scm_push(w, cx))),
            );

        let mut lists = div()
            .id("scm-lists")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        lists = lists.children(self.scm_conflicts_view(&conflicts, &g, cx));
        lists = lists.child(self.scm_section("Staged changes", &staged, true, &g, cx));
        lists = lists.child(self.scm_section("Changes", &unstaged, false, &g, cx));
        if staged.is_empty() && unstaged.is_empty() && conflicts.is_empty() {
            lists = lists.child(
                div()
                    .pt_2()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("No changes."),
            );
        }
        lists = lists.child(self.scm_extras_view(cx));

        wrap(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_x_hidden()
                .flex()
                .flex_col()
                .gap_2()
                .child(self.scm_branch_bar(&g, cx))
                .children(self.scm_merge_banner(&g, cx))
                .children(self.scm_confirm_view(cx))
                .children(self.scm_prompt_view(cx))
                .child(Textarea::new(&self.scm_input))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1p5()
                        .child(
                            Button::new("scm-ai")
                                .small()
                                .icon(Icon::new(IconName::Wand))
                                .label(if self.scm_ai_busy {
                                    "Writing…"
                                } else {
                                    "Write message with Claude"
                                })
                                .tooltip(
                                    "Sends the staged changes to Claude to draft a commit message",
                                )
                                .disabled(busy || self.scm_ai_busy || staged.is_empty())
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.scm_write_message(w, cx)),
                                ),
                        )
                        .child(
                            Button::new("scm-amend")
                                .small()
                                .ghost()
                                .icon(Icon::new(if amend {
                                    IconName::Check
                                } else {
                                    IconName::GitCommitHorizontal
                                }))
                                .label("Amend last commit")
                                .tooltip("Replace the last commit with what is staged now")
                                .disabled(busy)
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.scm_toggle_amend(w, cx)),
                                ),
                        ),
                )
                .child(sync)
                .child(lists)
                .into_any_element(),
        )
    }

    fn scm_section(
        &self,
        title: &'static str,
        items: &[Change],
        staged: bool,
        g: &git::GitStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let busy = self.scm_busy;
        let all: Vec<String> = items.iter().map(|c| c.rel.clone()).collect();
        let mut col = div().flex().flex_col();
        if items.is_empty() {
            return col.into_any_element();
        }
        col = col.child(
            div()
                .flex()
                .items_center()
                .h(px(28.))
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.muted_foreground)
                        .child(format!("{title} ({})", items.len())),
                )
                .children((!staged).then(|| {
                    let all_items: Vec<(String, bool)> = items
                        .iter()
                        .map(|c| (c.rel.clone(), c.worktree == '?'))
                        .collect();
                    icon_button("discard-all", IconName::Undo2, "Discard all changes…")
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, _w, cx| {
                            this.scm_discard(all_items.clone(), cx)
                        }))
                }))
                .child(
                    icon_button(
                        if staged { "unstage-all" } else { "stage-all" },
                        if staged {
                            IconName::Minus
                        } else {
                            IconName::Plus
                        },
                        if staged { "Unstage all" } else { "Stage all" },
                    )
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        let paths = all.clone();
                        if staged {
                            this.scm_unstage(paths, w, cx)
                        } else {
                            this.scm_stage(paths, w, cx)
                        }
                    })),
                ),
        );
        for (i, c) in items.iter().enumerate() {
            let letter = if staged { c.index } else { c.worktree };
            let color = match letter {
                'D' | 'U' => theme.danger,
                'A' | '?' => theme.success,
                _ => theme.warning,
            };
            let shown = if letter == '?' { 'U' } else { letter };
            let (name, dir) = match c.rel.trim_end_matches('/').rsplit_once('/') {
                Some((d, n)) => (n.to_string(), d.to_string()),
                None => (c.rel.trim_end_matches('/').to_string(), String::new()),
            };
            let rel = c.rel.clone();
            let toggle_rel = c.rel.clone();
            let open_path = g.root.join(c.rel.trim_end_matches('/'));
            let bg_path = open_path.clone();
            // Deleted files and folders have nothing to open.
            let can_open = letter != 'D' && !c.rel.ends_with('/');
            let untracked = c.worktree == '?';
            let selected = self
                .scm_diff
                .as_ref()
                .is_some_and(|d| d.rel == c.rel && d.staged == staged);
            let id = (if staged { "scm-s" } else { "scm-u" }, i);
            // Folders (untracked, shown with a trailing `/`) have no diff to preview.
            let hover = (!c.rel.ends_with('/')).then(|| {
                let (root, rel) = (g.root.clone(), c.rel.clone());
                let diff_untracked = untracked && !staged;
                move |_: &mut Window, cx: &mut App| {
                    scm_hover_card(
                        root.clone(),
                        rel.clone(),
                        staged,
                        diff_untracked,
                        letter,
                        cx,
                    )
                }
            });
            col = col.child(
                div()
                    .id(id)
                    .when_some(hover, |d, hover| {
                        d.tooltip(hover)
                            .tooltip_show_delay(std::time::Duration::from_millis(300))
                    })
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .h(px(26.))
                    .px_1()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(theme.list_active))
                    .hover(|d| d.bg(theme.list_hover))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, w, cx| {
                        if ev.click_count() >= 2 && !open_path.is_dir() {
                            this.open_file(open_path.clone(), w, cx);
                        } else {
                            this.scm_show_diff(rel.clone(), staged, untracked && !staged, w, cx);
                        }
                    }))
                    // Middle click opens the file in a tab behind the current one.
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            if can_open {
                                this.open_file_background(bg_path.clone(), None, w, cx);
                            }
                        }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(12.))
                            .text_xs()
                            .text_color(color)
                            .child(shown.to_string()),
                    )
                    .child(div().min_w_0().truncate().child(name))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(dir),
                    )
                    .children((!staged).then(|| {
                        let item = (c.rel.clone(), untracked);
                        icon_button(("scm-discard", i), IconName::Undo2, "Discard changes…")
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, _w, cx| {
                                cx.stop_propagation();
                                this.scm_discard(vec![item.clone()], cx)
                            }))
                    }))
                    .child(
                        icon_button(
                            (if staged { "scm-un" } else { "scm-st" }, i),
                            if staged {
                                IconName::Minus
                            } else {
                                IconName::Plus
                            },
                            if staged { "Unstage" } else { "Stage" },
                        )
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            let p = vec![toggle_rel.clone()];
                            if staged {
                                this.scm_unstage(p, w, cx)
                            } else {
                                this.scm_stage(p, w, cx)
                            }
                        })),
                    ),
            );
        }
        col.into_any_element()
    }

    /// The open diff as a window over the workbench: click outside it (or X) to close.
    pub(crate) fn view_scm_diff_popup(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.sidebar != SidebarMode::Git {
            return None;
        }
        let d = self.scm_diff.as_ref()?;
        let theme = cx.theme().clone();
        let size = window.viewport_size();
        // Never larger than the window, however small it is.
        let (vw, vh) = (f32::from(size.width), f32::from(size.height));
        let w = (vw - if vw < 700. { 24. } else { 120. }).clamp(200., 1100.);
        let h = (vh - if vh < 500. { 24. } else { 140. }).clamp(150., 800.);
        Some(
            div()
                .id("scm-diff-overlay")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_center()
                .bg(theme.overlay)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.scm_diff = None;
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .w(px(w))
                        .h(px(h))
                        .rounded_xl()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Left, |_, _w, cx| cx.stop_propagation())
                        .child(self.scm_diff_view(d, cx)),
                )
                .into_any_element(),
        )
    }

    fn scm_diff_view(&self, d: &ScmDiff, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        // Stage or unstage one part of the change at a time (working-tree diffs only).
        let parts = (!d.commit && !d.hunks.is_empty()).then(|| {
            let staged = d.staged;
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .px_2()
                .pb_1()
                .children(d.hunks.iter().enumerate().map(|(hi, h)| {
                    let range = h
                        .header
                        .trim_start_matches('@')
                        .trim_start()
                        .split(" @@")
                        .next()
                        .unwrap_or("")
                        .to_string();
                    Button::new(("hunk", hi))
                        .xsmall()
                        .label(format!(
                            "{} part {} ({range})",
                            if staged { "Unstage" } else { "Stage" },
                            hi + 1
                        ))
                        .disabled(self.scm_busy)
                        .on_click(cx.listener(move |this, _, w, cx| this.scm_apply_hunk(hi, w, cx)))
                }))
        });
        let body = match &d.view {
            Some(state) => div()
                .flex_1()
                .min_h_0()
                .child(Diff::new(state).soft_wrap(true).size_full())
                .into_any_element(),
            None => div()
                .flex_1()
                .p_2()
                .text_color(theme.muted_foreground)
                .child(if d.text.trim().is_empty() {
                    "No textual changes."
                } else {
                    "This change cannot be shown side by side (a binary file, perhaps)."
                })
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .px_2()
                    .h(px(28.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{}{}",
                                d.rel,
                                if d.staged { " (staged)" } else { "" }
                            )),
                    )
                    .child(
                        icon_button("scm-diff-close", IconName::X, "Close diff").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.scm_diff = None;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .children(parts)
            .child(body)
            .into_any_element()
    }
}
