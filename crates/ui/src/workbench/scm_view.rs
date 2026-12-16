//! The extra parts of the Source Control panel: branch bar and menus, the inline form, the
//! confirmation bar, merge conflicts, and the Stashes / Remotes / History sections.
use super::scm_ops::{ScmConfirm, ScmPrompt};
use super::Workbench;
use crate::git::{self, Change, GitStatus};
use crate::widgets::icon_button;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::Size;
use gpui_kit::component::*;
use gpui_kit::*;

/// Longest branch lists put in a menu (the rest can be reached from the terminal).
const MENU_BRANCHES: usize = 40;

impl Workbench {
    /// The branch switcher, fetch, and the "more" menu.
    pub(crate) fn scm_branch_bar(&self, g: &GitStatus, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let busy = self.scm_busy;
        let me = cx.entity().downgrade();
        let branches = self.scm_branches.clone();
        let current_branch = g.branch.clone();
        let mut label = g.branch.clone();
        if g.ahead > 0 {
            label.push_str(&format!(" ↑{}", g.ahead));
        }
        if g.behind > 0 {
            label.push_str(&format!(" ↓{}", g.behind));
        }
        let switcher = Button::new("scm-branch")
            .ghost()
            .small()
            .icon(Icon::new(IconName::GitBranch))
            .label(label)
            .tooltip("Switch branch")
            .disabled(busy)
            .dropdown_menu({
                let me = me.clone();
                move |mut menu, _w, _cx| {
                    let local: Vec<_> = branches.iter().filter(|b| !b.remote).collect();
                    for b in local.iter().take(MENU_BRANCHES) {
                        let (me, name) = (me.clone(), b.name.clone());
                        menu = menu.item(
                            PopupMenuItem::new(b.name.clone())
                                .checked(b.current)
                                .on_click(move |_, window, cx| {
                                    let n = name.clone();
                                    me.update(cx, |this, cx| this.scm_switch_branch(n, window, cx))
                                        .ok();
                                }),
                        );
                    }
                    let remote_only: Vec<_> = branches
                        .iter()
                        .filter(|b| b.remote)
                        .filter(|b| {
                            let short = b.name.split_once('/').map_or(&b.name[..], |(_, s)| s);
                            !local.iter().any(|l| l.name == short)
                        })
                        .take(MENU_BRANCHES)
                        .collect();
                    if !remote_only.is_empty() {
                        menu = menu
                            .separator()
                            .item(PopupMenuItem::label("From the remote"));
                        for b in remote_only {
                            let (me, name) = (me.clone(), b.name.clone());
                            menu = menu.item(PopupMenuItem::new(b.name.clone()).on_click(
                                move |_, window, cx| {
                                    let n = name.clone();
                                    me.update(cx, |this, cx| this.scm_switch_branch(n, window, cx))
                                        .ok();
                                },
                            ));
                        }
                    }
                    let meb = me.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new("New branch…")
                            .icon(Icon::new(IconName::Plus))
                            .on_click(move |_, window, cx| {
                                meb.update(cx, |this, cx| {
                                    this.scm_open_prompt(ScmPrompt::NewBranch, window, cx)
                                })
                                .ok();
                            }),
                    );
                    let remote_same: Vec<_> = branches
                        .iter()
                        .filter(|b| {
                            b.remote
                                && b.name
                                    .split_once('/')
                                    .is_some_and(|(_, s)| s == current_branch)
                        })
                        .collect();
                    let mergeable: Vec<_> = local.iter().filter(|b| !b.current).take(10).collect();
                    if !mergeable.is_empty() || !remote_same.is_empty() {
                        menu = menu
                            .separator()
                            .item(PopupMenuItem::label(format!("Merge into {current_branch}")));
                        for b in remote_same
                            .into_iter()
                            .chain(mergeable.into_iter().copied())
                        {
                            let (me, name) = (me.clone(), b.name.clone());
                            menu = menu.item(
                                PopupMenuItem::new(format!("Merge {}…", b.name))
                                    .icon(Icon::new(IconName::GitMerge))
                                    .on_click(move |_, _window, cx| {
                                        let n = name.clone();
                                        me.update(cx, |this, cx| this.scm_merge(n, cx)).ok();
                                    }),
                            );
                        }
                    }
                    let deletable: Vec<_> = local.iter().filter(|b| !b.current).take(10).collect();
                    if !deletable.is_empty() {
                        menu = menu
                            .separator()
                            .item(PopupMenuItem::label("Delete a branch"));
                        for b in deletable {
                            let (me, name) = (me.clone(), b.name.clone());
                            menu = menu.item(
                                PopupMenuItem::new(format!("Delete {}…", b.name))
                                    .icon(Icon::new(IconName::Trash))
                                    .on_click(move |_, _window, cx| {
                                        let n = name.clone();
                                        me.update(cx, |this, cx| {
                                            this.scm_ask(ScmConfirm::DeleteBranch(n), cx)
                                        })
                                        .ok();
                                    }),
                            );
                        }
                    }
                    menu
                }
            });
        let more = Button::new("scm-more")
            .ghost()
            .small()
            .icon(Icon::new(IconName::Ellipsis))
            .tooltip("More")
            .disabled(busy)
            .dropdown_menu({
                let me = me.clone();
                move |menu, _w, _cx| {
                    let item = |label: &'static str, icon: IconName, f: fn(&mut Workbench, &mut Window, &mut Context<Workbench>)| {
                        let me = me.clone();
                        PopupMenuItem::new(label)
                            .icon(Icon::new(icon))
                            .on_click(move |_, window, cx| {
                                me.update(cx, |this, cx| f(this, window, cx)).ok();
                            })
                    };
                    menu.item(item("Fetch", IconName::CloudDownload, |t, w, cx| t.scm_fetch(w, cx)))
                        .item(item("Stash changes…", IconName::Archive, |t, w, cx| {
                            t.scm_open_prompt(ScmPrompt::StashSave, w, cx)
                        }))
                        .item(item("Add remote…", IconName::Plus, |t, w, cx| {
                            t.scm_open.remotes = true;
                            t.scm_open_prompt(ScmPrompt::AddRemote, w, cx)
                        }))
                }
            });
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().flex_1().min_w_0().child(switcher))
            .child(
                icon_button(
                    "scm-fetch",
                    IconName::CloudDownload,
                    "Fetch from the remote",
                )
                .disabled(busy)
                .on_click(cx.listener(|this, _, w, cx| this.scm_fetch(w, cx))),
            )
            .child(more)
            .text_color(theme.foreground)
            .into_any_element()
    }

    /// Shown while a merge is open: what to do next, and a way out.
    pub(crate) fn scm_merge_banner(
        &self,
        g: &GitStatus,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !g.merging {
            return None;
        }
        let theme = cx.theme().clone();
        let open_conflicts = g.changes.iter().filter(|c| c.is_conflict()).count();
        let text = if open_conflicts > 0 {
            format!(
                "Merge in progress: {open_conflicts} file(s) still have conflicts. Resolve them \
                 below, then commit."
            )
        } else {
            "Merge in progress: all conflicts are resolved. Commit to finish the merge.".into()
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .p_2()
                .rounded_lg()
                .border_1()
                .border_color(theme.warning.opacity(0.5))
                .bg(theme.warning.opacity(0.1))
                .child(div().text_sm().text_color(theme.warning).child(text))
                .child(
                    Button::new("scm-abort-merge")
                        .xsmall()
                        .icon(Icon::new(IconName::X))
                        .label("Abort merge…")
                        .disabled(self.scm_busy)
                        .on_click(
                            cx.listener(|this, _, _w, cx| this.scm_ask(ScmConfirm::AbortMerge, cx)),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The inline form (new branch, add remote, ...), if one is open.
    pub(crate) fn scm_prompt_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let prompt = self.scm_prompt.as_ref()?;
        let theme = cx.theme().clone();
        let (title, ok, first, second) = match prompt {
            ScmPrompt::Clone => (
                "Clone a repository",
                "Clone",
                Some("Repository address"),
                Some("Save in folder"),
            ),
            ScmPrompt::NewBranch => ("New branch", "Create", Some("Branch name"), None),
            ScmPrompt::AddRemote => (
                "Add remote",
                "Add",
                Some("Name (for example origin)"),
                Some("Address"),
            ),
            ScmPrompt::EditRemote(_) => {
                ("Change remote address", "Save", None, Some("New address"))
            }
            ScmPrompt::StashSave => ("Stash changes", "Stash", Some("Note (optional)"), None),
        };
        let title = match prompt {
            ScmPrompt::EditRemote(n) => format!("Change address of {n}"),
            _ => title.to_string(),
        };
        let field = |label: &'static str,
                     input: &Entity<gpui_kit::component::input::InputState>| {
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(Input::new(input))
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .p_2()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
                .children(first.map(|l| field(l, &self.scm_prompt_a)))
                .children(second.map(|l| field(l, &self.scm_prompt_b)))
                .children((*prompt == ScmPrompt::Clone).then(|| {
                    Button::new("scm-clone-browse")
                        .xsmall()
                        .icon(Icon::new(IconName::FolderOpen))
                        .label("Choose folder…")
                        .on_click(cx.listener(|this, _, w, cx| this.scm_browse_clone_parent(w, cx)))
                }))
                .child(
                    div()
                        .flex()
                        .gap_1p5()
                        .child(
                            Button::new("scm-prompt-ok")
                                .primary()
                                .xsmall()
                                .label(ok)
                                .on_click(
                                    cx.listener(|this, _, w, cx| this.scm_submit_prompt(w, cx)),
                                ),
                        )
                        .child(
                            Button::new("scm-prompt-cancel")
                                .xsmall()
                                .label("Cancel")
                                .on_click(
                                    cx.listener(|this, _, _w, cx| this.scm_cancel_prompt(cx)),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The yes/no bar for anything that deletes or overwrites.
    pub(crate) fn scm_confirm_view(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let confirm = self.scm_confirm.as_ref()?;
        let theme = cx.theme().clone();
        let (question, yes) = confirm.question();
        Some(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .p_2()
                .rounded_lg()
                .border_1()
                .border_color(theme.danger.opacity(0.5))
                .bg(theme.danger.opacity(0.1))
                .child(div().text_sm().text_color(theme.danger).child(question))
                .child(
                    div()
                        .flex()
                        .gap_1p5()
                        .child(
                            Button::new("scm-confirm-yes")
                                .danger()
                                .xsmall()
                                .label(yes)
                                .on_click(cx.listener(|this, _, w, cx| this.scm_confirmed(w, cx))),
                        )
                        .child(
                            Button::new("scm-confirm-no")
                                .xsmall()
                                .label("Cancel")
                                .on_click(
                                    cx.listener(|this, _, _w, cx| this.scm_cancel_confirm(cx)),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }

    /// Files with unresolved merge conflicts, each with ways to resolve them.
    pub(crate) fn scm_conflicts_view(
        &self,
        conflicts: &[Change],
        g: &GitStatus,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if conflicts.is_empty() {
            return None;
        }
        let theme = cx.theme().clone();
        let busy = self.scm_busy;
        let mut col = div().flex().flex_col().gap_1().child(
            div()
                .pt_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.danger)
                .child(format!("Merge conflicts ({})", conflicts.len())),
        );
        for (i, c) in conflicts.iter().enumerate() {
            let open_path = g.root.join(c.rel.trim_end_matches('/'));
            let (r1, r2, r3) = (c.rel.clone(), c.rel.clone(), c.rel.clone());
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .p_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.danger.opacity(0.35))
                    .child(div().text_sm().truncate().child(c.rel.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .child(Button::new(("cf-open", i)).xsmall().label("Open").on_click(
                                cx.listener(move |this, _, w, cx| {
                                    this.open_file(open_path.clone(), w, cx)
                                }),
                            ))
                            .child(
                                Button::new(("cf-ours", i))
                                    .xsmall()
                                    .label("Keep mine")
                                    .tooltip("Use this branch's version of the file")
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.scm_resolve(r1.clone(), true, w, cx)
                                    })),
                            )
                            .child(
                                Button::new(("cf-theirs", i))
                                    .xsmall()
                                    .label("Take theirs")
                                    .tooltip("Use the other branch's version of the file")
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.scm_resolve(r2.clone(), false, w, cx)
                                    })),
                            )
                            .child(
                                Button::new(("cf-done", i))
                                    .xsmall()
                                    .label("Mark resolved")
                                    .tooltip("After fixing the file by hand")
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.scm_mark_resolved(r3.clone(), w, cx)
                                    })),
                            ),
                    ),
            );
        }
        Some(col.into_any_element())
    }

    /// A collapsible section header: chevron, title, count, and an optional action button.
    fn scm_section_head(
        &self,
        title: &'static str,
        count: usize,
        open: bool,
        toggle: fn(&mut Workbench),
        action: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        div()
            .flex()
            .items_center()
            .h(px(28.))
            .child(
                div()
                    .id(title)
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _w, cx| {
                        toggle(this);
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .with_size(Size::XSmall)
                        .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.muted_foreground)
                            .child(format!("{title} ({count})")),
                    ),
            )
            .children(action)
            .into_any_element()
    }

    /// Stashes, remotes and history.
    pub(crate) fn scm_extras_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let busy = self.scm_busy;
        let mut col = div().flex().flex_col().pt_1();

        // -- stashes
        let open = self.scm_open.stashes;
        col = col.child(
            self.scm_section_head(
                "Stashes",
                self.scm_stashes.len(),
                open,
                |w| w.scm_open.stashes = !w.scm_open.stashes,
                Some(
                    icon_button("stash-new", IconName::Plus, "Stash current changes…")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.scm_open.stashes = true;
                            this.scm_open_prompt(ScmPrompt::StashSave, w, cx)
                        }))
                        .into_any_element(),
                ),
                cx,
            ),
        );
        if open {
            if self.scm_stashes.is_empty() {
                col = col.child(muted_line("Nothing stashed.", &theme));
            }
            for (i, s) in self.scm_stashes.iter().enumerate() {
                let (id_apply, id_drop) = (s.id.clone(), s.id.clone());
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .h(px(26.))
                        .px_1()
                        .text_sm()
                        .child(div().flex_1().min_w_0().truncate().child(s.message.clone()))
                        .child(
                            icon_button(
                                ("stash-apply", i),
                                IconName::Download,
                                "Apply (keeps the stash)",
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, w, cx| this.scm_stash_apply(id_apply.clone(), w, cx),
                            )),
                        )
                        .child(
                            icon_button(("stash-drop", i), IconName::Trash, "Delete this stash")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _w, cx| {
                                    this.scm_ask(ScmConfirm::DropStash(id_drop.clone()), cx)
                                })),
                        ),
                );
            }
        }

        // -- remotes
        let open = self.scm_open.remotes;
        col = col.child(
            self.scm_section_head(
                "Remotes",
                self.scm_remotes.len(),
                open,
                |w| w.scm_open.remotes = !w.scm_open.remotes,
                Some(
                    icon_button("remote-add", IconName::Plus, "Add a remote…")
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.scm_open.remotes = true;
                            this.scm_open_prompt(ScmPrompt::AddRemote, w, cx)
                        }))
                        .into_any_element(),
                ),
                cx,
            ),
        );
        if open {
            if self.scm_remotes.is_empty() {
                col = col.child(muted_line(
                    "No remote yet. Add one to push this project to GitHub or another server.",
                    &theme,
                ));
            }
            for (i, r) in self.scm_remotes.iter().enumerate() {
                let (n_edit, n_drop) = (r.name.clone(), r.name.clone());
                let (status, status_color) = match self.scm_remote_checks.get(&r.name) {
                    None => ("Not checked yet".to_string(), theme.muted_foreground),
                    Some(None) => ("Checking…".to_string(), theme.muted_foreground),
                    Some(Some(c)) => {
                        let (text, bad) = super::scm_ops::describe_check(&r.name, c);
                        let short = match c {
                            git::RemoteCheck::Reachable(0) => "✓ Works (empty)".to_string(),
                            git::RemoteCheck::Reachable(n) => format!("✓ Works ({n} branch(es))"),
                            git::RemoteCheck::NeedsLogin => {
                                "Sign-in needed (asked when pushing)".to_string()
                            }
                            git::RemoteCheck::Unreachable(_) => format!(
                                "✗ {}",
                                text.split(": ").nth(1).unwrap_or("cannot reach it")
                            ),
                        };
                        let color = if bad {
                            theme.danger
                        } else if matches!(c, git::RemoteCheck::NeedsLogin) {
                            theme.warning
                        } else {
                            theme.success
                        };
                        (short, color)
                    }
                };
                let n_check = r.name.clone();
                let n_push = r.name.clone();
                let tracked = self
                    .git
                    .as_ref()
                    .and_then(|g| g.upstream.as_deref())
                    .is_some_and(|u| u.split('/').next() == Some(r.name.as_str()));
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_1()
                        .py_0p5()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(div().text_sm().child(if tracked {
                                    format!("{} (this branch pushes here)", r.name)
                                } else {
                                    r.name.clone()
                                }))
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(theme.muted_foreground)
                                        .child(r.url.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .truncate()
                                        .text_color(status_color)
                                        .child(status),
                                ),
                        )
                        .child(
                            icon_button(
                                ("remote-push", i),
                                IconName::ArrowUp,
                                "Push this branch here",
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    let n = n_push.clone();
                                    this.scm_run("Pushed", w, cx, move |root| {
                                        git::push_to(&root, &n)
                                    })
                                },
                            )),
                        )
                        .child(
                            icon_button(
                                ("remote-check", i),
                                IconName::RefreshCw,
                                "Check the connection",
                            )
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, w, cx| {
                                    this.scm_check_remote(n_check.clone(), false, w, cx)
                                },
                            )),
                        )
                        .child(
                            icon_button(("remote-edit", i), IconName::Pencil, "Change the address")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.scm_open_prompt(
                                        ScmPrompt::EditRemote(n_edit.clone()),
                                        w,
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            icon_button(("remote-rm", i), IconName::Trash, "Remove this remote")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, _w, cx| {
                                    this.scm_ask(ScmConfirm::RemoveRemote(n_drop.clone()), cx)
                                })),
                        ),
                );
            }
        }

        // -- history
        let open = self.scm_open.history;
        col = col.child(self.scm_section_head(
            "History",
            self.scm_history.len(),
            open,
            |w| w.scm_open.history = !w.scm_open.history,
            None,
            cx,
        ));
        if open {
            for (i, c) in self.scm_history.iter().enumerate() {
                let (hash, title) = (c.hash.clone(), format!("{} {}", c.short, c.subject));
                col = col.child(
                    div()
                        .id(("commit", i))
                        .flex()
                        .flex_col()
                        .px_1()
                        .py_0p5()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|d| d.bg(theme.list_hover))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.scm_show_commit(hash.clone(), title.clone(), w, cx)
                        }))
                        .child(div().text_sm().truncate().child(c.subject.clone()))
                        .child(
                            div()
                                .text_xs()
                                .truncate()
                                .text_color(theme.muted_foreground)
                                .child(format!("{} · {} · {}", c.short, c.author, c.when)),
                        ),
                );
            }
        }
        col.into_any_element()
    }
}

fn muted_line(text: &'static str, theme: &Theme) -> Div {
    div()
        .px_1()
        .py_0p5()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(text)
}
