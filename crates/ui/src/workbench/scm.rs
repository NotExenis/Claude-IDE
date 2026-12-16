//! The Source Control panel: what changed, stage and unstage, commit, pull, push, and a
//! look at each file's diff. All of it runs the system `git`. Anything that discards work
//! asks first (`scm_ops::ScmConfirm`), and discarded edits are kept in the stash.
use super::{SidebarMode, Status, Workbench};
use crate::bridge;
use crate::git::{self, Change};
use crate::widgets::{icon_button, section_label};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::PathBuf;
use store::Provider;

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
}

/// Longest diff shown line by line (the rest is cut, the file itself is unaffected).
const DIFF_LINES: usize = 400;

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
        let msg = self.scm_input.read(cx).value().trim().to_string();
        let has_staged = self
            .git
            .as_ref()
            .is_some_and(|g| g.changes.iter().any(Change::is_staged));
        let merging = self.git.as_ref().is_some_and(|g| g.merging);
        // Nothing staged but other changes exist: commit them all, like VS Code does.
        let stage_all = !has_staged
            && !merging
            && self.git.as_ref().is_some_and(|g| {
                g.changes
                    .iter()
                    .any(|c| c.is_unstaged() && !c.is_conflict())
            });
        if msg.is_empty() || !(has_staged || merging || stage_all) {
            return;
        }
        self.scm_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.scm_run("Committed.", window, cx, move |root| {
            if stage_all {
                git::stage(&root, &[".".to_string()])?;
            }
            git::commit(&root, &msg).map_err(Into::into)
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
                this.scm_diff = Some(ScmDiff {
                    rel,
                    staged,
                    text,
                    header,
                    hunks,
                    commit: false,
                });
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
        let can_commit =
            !busy && has_message && (amend || g.merging || !staged.is_empty() || stage_all);

        let mut sync = div().flex().gap_1p5();
        sync = sync
            .child(
                Button::new("scm-commit")
                    .primary()
                    .small()
                    .icon(Icon::new(IconName::Check))
                    .label(if amend {
                        "Amend commit".to_string()
                    } else if stage_all {
                        format!("Commit all ({})", unstaged.len())
                    } else {
                        format!("Commit ({})", staged.len())
                    })
                    .tooltip(if busy {
                        "Another git operation is still running"
                    } else if !has_message {
                        "Type a commit message first"
                    } else {
                        "Commit"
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

        let diff = self.scm_diff.as_ref().map(|d| self.scm_diff_view(d, cx));
        wrap(
            div()
                .flex_1()
                .min_h_0()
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
                .children(diff)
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
            let untracked = c.worktree == '?';
            let selected = self
                .scm_diff
                .as_ref()
                .is_some_and(|d| d.rel == c.rel && d.staged == staged);
            let id = (if staged { "scm-s" } else { "scm-u" }, i);
            col = col.child(
                div()
                    .id(id)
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

    fn scm_diff_view(&self, d: &ScmDiff, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let mut body = div()
            .id("scm-diff-body")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .p_2()
            .font_family("monospace")
            .text_xs();
        let line_color = |line: &str| {
            if line.starts_with("+++") || line.starts_with("---") {
                theme.muted_foreground
            } else if line.starts_with('+') {
                theme.success
            } else if line.starts_with('-') {
                theme.danger
            } else if line.starts_with("@@") {
                theme.info
            } else {
                theme.foreground
            }
        };
        if !d.commit && !d.hunks.is_empty() {
            // One block per hunk, each with its own button to stage or unstage just that part.
            for line in d.header.lines() {
                body = body.child(
                    div()
                        .whitespace_nowrap()
                        .text_color(theme.muted_foreground)
                        .child(line.to_string()),
                );
            }
            for (hi, h) in d.hunks.iter().enumerate() {
                let staged = d.staged;
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .pt_1()
                        .child(
                            div()
                                .flex_1()
                                .whitespace_nowrap()
                                .text_color(theme.info)
                                .child(h.header.clone()),
                        )
                        .child(
                            Button::new(("hunk", hi))
                                .xsmall()
                                .label(if staged {
                                    "Unstage this part"
                                } else {
                                    "Stage this part"
                                })
                                .disabled(self.scm_busy)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.scm_apply_hunk(hi, w, cx)
                                })),
                        ),
                );
                for line in h.lines.iter().take(DIFF_LINES) {
                    body = body.child(
                        div()
                            .whitespace_nowrap()
                            .text_color(line_color(line))
                            .child(line.clone()),
                    );
                }
            }
        } else {
            for line in d.text.lines().take(DIFF_LINES) {
                body = body.child(
                    div()
                        .whitespace_nowrap()
                        .text_color(line_color(line))
                        .child(line.to_string()),
                );
            }
        }
        if d.text.lines().count() > DIFF_LINES {
            body = body.child(
                div()
                    .text_color(theme.muted_foreground)
                    .child("… more lines not shown"),
            );
        }
        if d.text.trim().is_empty() {
            body = body.child(
                div()
                    .text_color(theme.muted_foreground)
                    .child("No textual changes."),
            );
        }
        div()
            .h(px(260.))
            .flex_none()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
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
            .child(body)
            .into_any_element()
    }
}
