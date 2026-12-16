//! Project-wide search.
use super::files::file_name;
use super::{SidebarMode, Workbench};
use crate::bridge;
use crate::workspace;
use gpui_kit::assets::IconName;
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
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(self.search_note.clone()),
            )
            .child(results)
    }
}
