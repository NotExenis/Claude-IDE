//! Project-wide search.
use super::files::file_name;
use super::{SidebarMode, Workbench};
use crate::bridge;
use crate::workspace;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::*;
use gpui_kit::*;

impl Workbench {
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar = SidebarMode::Search;
        self.search_files_input
            .update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn run_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search_files_input.read(cx).value().trim().to_string();
        let Some(root) = self.search_scope.clone().or_else(|| self.workspace.clone()) else {
            self.search_note = "Open a folder to search it.".into();
            cx.notify();
            return;
        };
        if query.is_empty() || self.search_running {
            return;
        }
        let remote = self.remote.clone();
        let max_hits = self.settings.int("search_max_results") as usize;
        self.search_running = true;
        self.search_note = "Searching…".into();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = bridge::run(async move {
                if let Some(r) = remote {
                    return r
                        .search(&root.to_string_lossy(), &query, max_hits)
                        .await
                        .map(|(hits, cut)| {
                            let hits = hits
                                .into_iter()
                                .map(|h| workspace::SearchHit {
                                    path: h.path.into(),
                                    line: h.line,
                                    text: h.text,
                                })
                                .collect();
                            (hits, cut)
                        })
                        .map_err(|e| e.to_string());
                }
                tokio::task::spawn_blocking(move || {
                    workspace::search_files(&root, &query, max_hits)
                })
                .await
                .map_err(|e| e.to_string())
            })
            .await
            .and_then(|r| r);
            this.update(cx, |this, cx| {
                this.search_running = false;
                match res {
                    Ok((hits, truncated)) => {
                        let files = hits
                            .iter()
                            .map(|h| &h.path)
                            .collect::<std::collections::HashSet<_>>()
                            .len();
                        this.search_note = if hits.is_empty() {
                            "No matches.".into()
                        } else if truncated {
                            format!("First {max_hits} matches (narrow the search).")
                        } else {
                            format!("{} matches in {files} files", hits.len())
                        };
                        this.search_hits = hits;
                    }
                    Err(e) => {
                        this.flag_if_lost(&e);
                        this.search_note = format!("Search failed: {e}");
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Step one of "replace all": work out what would change and ask before touching files.
    pub(crate) fn begin_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search_files_input.read(cx).value().trim().to_string();
        let replacement = self.replace_input.read(cx).value().to_string();
        let Some(root) = self.search_scope.clone().or_else(|| self.workspace.clone()) else {
            return;
        };
        let key = (query.clone(), replacement.clone());
        if self.remote.is_some() {
            self.search_note = "Replace works on local folders.".into();
            cx.notify();
            return;
        }
        if query.is_empty() {
            self.search_note = "Type what to search for first.".into();
            cx.notify();
            return;
        }
        self.search_note = "Looking for matches…".into();
        self.replace_plan = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let plans = bridge::run(async move {
                tokio::task::spawn_blocking(move || {
                    workspace::plan_replace(&root, &query, &replacement)
                })
                .await
                .unwrap_or_default()
            })
            .await
            .unwrap_or_default();
            this.update(cx, |this, cx| {
                if plans.is_empty() {
                    this.search_note = "Nothing to replace.".into();
                } else if let Some(p) = plans
                    .iter()
                    .find(|p| this.tabs.iter().any(|t| t.dirty && t.path == p.path))
                {
                    this.search_note = format!(
                        "Save or close “{}” first: it has unsaved edits.",
                        file_name(&p.path)
                    );
                } else {
                    let n: usize = plans.iter().map(|p| p.count).sum();
                    this.search_note = format!(
                        "Replace {n} matches in {} files? You can undo it right after.",
                        plans.len()
                    );
                    this.replace_key = key;
                    this.replace_plan = Some(plans);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Step two: write the planned files, but only those still exactly as planned.
    pub(crate) fn apply_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plans) = self.replace_plan.take() else {
            return;
        };
        let now = (
            self.search_files_input.read(cx).value().trim().to_string(),
            self.replace_input.read(cx).value().to_string(),
        );
        if now != self.replace_key {
            self.search_note =
                "The search or replacement text changed. Press Replace all… again.".into();
            cx.notify();
            return;
        }
        if plans
            .iter()
            .any(|p| self.tabs.iter().any(|t| t.dirty && t.path == p.path))
        {
            self.search_note = "A file got unsaved edits meanwhile. Save it and try again.".into();
            cx.notify();
            return;
        }
        self.write_plans(plans, false, window, cx);
    }

    /// Puts the files of the last replace back, if they were not changed since.
    pub(crate) fn undo_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(plans) = self.replace_undo.take() {
            self.write_plans(plans, true, window, cx);
        }
    }

    fn write_plans(
        &mut self,
        plans: Vec<workspace::ReplacePlan>,
        undo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_note = if undo { "Undoing…" } else { "Replacing…" }.into();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (done, skipped) = bridge::run(async move {
                tokio::task::spawn_blocking(move || {
                    let (mut done, mut skipped) = (Vec::new(), 0usize);
                    for p in plans {
                        // Only touch a file that is still exactly what was planned from.
                        let (expect, write) = if undo {
                            (&p.updated, &p.original)
                        } else {
                            (&p.original, &p.updated)
                        };
                        match std::fs::read_to_string(&p.path) {
                            Ok(cur) if cur == *expect => {
                                let ok = std::fs::write(&p.path, write).is_ok();
                                if ok {
                                    done.push(p);
                                } else {
                                    skipped += 1;
                                }
                            }
                            _ => skipped += 1,
                        }
                    }
                    (done, skipped)
                })
                .await
                .unwrap_or_default()
            })
            .await
            .unwrap_or_default();
            this.update_in(cx, |this, window, cx| {
                let n: usize = done.iter().map(|p| p.count).sum();
                let verb = if undo { "Restored" } else { "Replaced" };
                this.search_note = format!("{verb} {n} matches in {} files.", done.len());
                if skipped > 0 {
                    this.search_note.push_str(&format!(
                        " Skipped {skipped} that changed or could not be written."
                    ));
                }
                for p in &done {
                    this.refresh_after_disk_change(&p.path, window, cx);
                }
                this.replace_undo = (!undo && !done.is_empty()).then_some(done);
                this.search_hits.clear();
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn replace_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = div().flex().flex_wrap().gap_1p5();
        if self.replace_plan.is_some() {
            row = row
                .child(
                    Button::new("replace-go")
                        .primary()
                        .xsmall()
                        .label("Replace")
                        .on_click(cx.listener(|this, _, w, cx| this.apply_replace(w, cx))),
                )
                .child(
                    Button::new("replace-cancel")
                        .xsmall()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _w, cx| {
                            this.replace_plan = None;
                            this.search_note.clear();
                            cx.notify();
                        })),
                );
        } else {
            row = row.child(
                Button::new("replace-all")
                    .xsmall()
                    .label("Replace all…")
                    .tooltip("Shows what would change and asks before writing")
                    .on_click(cx.listener(|this, _, w, cx| this.begin_replace(w, cx))),
            );
        }
        if self.replace_undo.is_some() && self.replace_plan.is_none() {
            row = row.child(
                Button::new("replace-undo")
                    .xsmall()
                    .label("Undo last replace")
                    .on_click(cx.listener(|this, _, w, cx| this.undo_replace(w, cx))),
            );
        }
        row
    }

    pub(crate) fn sidebar_search(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut results = div()
            .id("search-results")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        let mut last: Option<&std::path::Path> = None;
        for (i, h) in self.search_hits.iter().enumerate() {
            if last != Some(h.path.as_path()) {
                last = Some(h.path.as_path());
                let rel = self
                    .workspace
                    .as_deref()
                    .and_then(|w| h.path.strip_prefix(w).ok())
                    .unwrap_or(&h.path)
                    .display()
                    .to_string();
                results = results.child(
                    div()
                        .pt_2()
                        .pb_0p5()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .truncate()
                        .child(rel),
                );
            }
            let (path, line) = (h.path.clone(), h.line);
            results = results.child(
                div()
                    .id(("hit", i))
                    .flex()
                    .gap_2()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|d| d.bg(theme.list_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_file_at(path.clone(), Some(line), window, cx)
                    }))
                    .child(
                        div()
                            .flex_none()
                            .w(px(34.))
                            .text_color(theme.muted_foreground)
                            .child(format!("{}", h.line + 1)),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(h.text.clone())),
            );
        }
        let _ = file_name;
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .child(
                crate::widgets::section_label("Search", &theme)
                    .h(px(34.))
                    .pt_3(),
            )
            .children(self.search_scope.as_ref().map(|d| {
                let shown = self
                    .workspace
                    .as_deref()
                    .and_then(|w| d.strip_prefix(w).ok())
                    .unwrap_or(d)
                    .display()
                    .to_string();
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("Only in {shown}")),
                    )
                    .child(
                        crate::widgets::icon_button(
                            "scope-clear",
                            IconName::X,
                            "Search the whole folder",
                        )
                        .on_click(cx.listener(|this, _, _w, cx| {
                            this.search_scope = None;
                            cx.notify();
                        })),
                    )
            }))
            .child(
                div().flex().gap_2().child(
                    div().flex_1().child(
                        Input::new(&self.search_files_input)
                            .prefix(crate::widgets::glyph(IconName::Search, &theme)),
                    ),
                ),
            )
            .child(Input::new(&self.replace_input))
            .child(self.replace_buttons(cx))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(self.search_note.clone()),
            )
            .child(results)
    }
}
