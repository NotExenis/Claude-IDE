//! The card shown when hovering a changed file (the chat's "Agent changed N files" panel and
//! the Source Control lists): what kind of change it is, how many lines, and the first lines
//! of the diff.
use crate::widgets::file_icon;
use gpui_kit::component::Size;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Diff lines shown in the card; the rest is counted in the footer.
const MAX_LINES: usize = 14;
/// Characters per shown line, so one long line cannot stretch the card.
const MAX_CHARS: usize = 140;

/// The tag in the card's header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ChangeKind {
    New,
    Edited,
    Deleted,
    Renamed,
    Conflict,
    Reverted,
}

impl ChangeKind {
    /// From a git status letter (`?` = untracked).
    pub(crate) fn from_git(letter: char) -> Self {
        match letter {
            'A' | '?' => Self::New,
            'D' => Self::Deleted,
            'R' | 'C' => Self::Renamed,
            'U' => Self::Conflict,
            _ => Self::Edited,
        }
    }
}

/// Everything the card shows, copied from the change when the hover starts.
pub(crate) struct ChangePreview {
    /// The file relative to the open folder, e.g. `src/main.rs`.
    pub rel: String,
    pub kind: ChangeKind,
    /// Extra word next to the tag, e.g. "Staged".
    pub note: Option<&'static str>,
    /// Separate blocks of the change, and how many of them were undone one by one.
    pub hunks: usize,
    pub hunks_reverted: usize,
    /// Lines prefixed ' ', '+' or '-'. `None` while they are still being read.
    pub diff: Option<Vec<String>>,
    /// Why the diff could not be read.
    pub error: Option<String>,
    /// What clicking the row does, shown at the bottom.
    pub hint: &'static str,
}

impl ChangePreview {
    pub(crate) fn view(self, cx: &mut App) -> AnyView {
        cx.new(|_| self).into()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Added,
    Removed,
    Context,
}

/// Counts added and removed lines, and picks the first `max` lines to show (tabs as four
/// spaces, cut to `MAX_CHARS`). Returns the shown lines and how many were left out.
fn summarize(diff: &[String], max: usize) -> (usize, usize, Vec<(Kind, String)>, usize) {
    let added = diff.iter().filter(|l| l.starts_with('+')).count();
    let removed = diff.iter().filter(|l| l.starts_with('-')).count();
    let shown = diff
        .iter()
        .take(max)
        .map(|l| {
            let kind = match l.chars().next() {
                Some('+') => Kind::Added,
                Some('-') => Kind::Removed,
                _ => Kind::Context,
            };
            let body = l.get(1..).unwrap_or("").replace('\t', "    ");
            let body = match body.char_indices().nth(MAX_CHARS) {
                Some((cut, _)) => format!("{}…", &body[..cut]),
                None => body,
            };
            (kind, body)
        })
        .collect();
    (added, removed, shown, diff.len().saturating_sub(max))
}

/// The ' ', '+' and '-' lines of one file's `git diff` text (or of `git::diff`'s "New file"
/// text for an untracked file), without the headers, and how many hunks it has.
pub(crate) fn git_diff_lines(text: &str) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut hunks = 0;
    let mut in_hunk = false;
    for (i, l) in text.lines().enumerate() {
        if i == 0 && l.starts_with("New file ") {
            in_hunk = true;
            hunks = 1;
            continue;
        }
        if l.starts_with("@@") {
            in_hunk = true;
            hunks += 1;
            continue;
        }
        if in_hunk && matches!(l.chars().next(), Some(' ' | '+' | '-')) {
            lines.push(l.to_string());
        }
    }
    (lines, hunks)
}

impl Render for ChangePreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (dir, name) = match self.rel.rsplit_once('/') {
            Some((d, n)) => (format!("{d}/"), n.to_string()),
            None => (String::new(), self.rel.clone()),
        };
        let loading = self.diff.is_none() && self.error.is_none();
        let (added, removed, shown, more) =
            summarize(self.diff.as_deref().unwrap_or_default(), MAX_LINES);
        let (badge, badge_color) = match self.kind {
            ChangeKind::Reverted => ("Reverted", theme.muted_foreground),
            ChangeKind::New => ("New file", theme.success),
            ChangeKind::Deleted => ("Deleted", theme.danger),
            ChangeKind::Renamed => ("Renamed", theme.primary),
            ChangeKind::Conflict => ("Conflict", theme.danger),
            ChangeKind::Edited => ("Edited", theme.primary),
        };

        let mut detail = vec![format!(
            "{added} line{} added, {removed} removed",
            if added == 1 { "" } else { "s" }
        )];
        if self.hunks > 1 {
            detail.push(format!("{} separate changes", self.hunks));
        }
        if self.hunks_reverted > 0 && self.kind != ChangeKind::Reverted {
            detail.push(format!("{} undone", self.hunks_reverted));
        }

        let mut code = div()
            .flex()
            .flex_col()
            .py_1p5()
            .font_family(theme.mono_font_family.clone())
            .text_size(theme.mono_font_size * 0.92);
        if shown.is_empty() {
            let msg = match (&self.error, loading) {
                (Some(e), _) => e.clone(),
                (None, true) => "Loading…".to_string(),
                (None, false) => "No line changes to show.".to_string(),
            };
            code = code.child(div().px_3().text_color(theme.muted_foreground).child(msg));
        }
        for (kind, text) in shown {
            let (sign, color, bg) = match kind {
                Kind::Added => ("+", theme.success, Some(theme.success.opacity(0.10))),
                Kind::Removed => ("−", theme.danger, Some(theme.danger.opacity(0.10))),
                Kind::Context => (" ", theme.muted_foreground, None),
            };
            code = code.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(20.))
                    .gap_2()
                    .px_3()
                    .when_some(bg, |d, bg| d.bg(bg))
                    .child(div().flex_none().w(px(10.)).text_color(color).child(sign))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_color(if kind == Kind::Context {
                                theme.muted_foreground
                            } else {
                                theme.foreground
                            })
                            .child(text),
                    ),
            );
        }

        div()
            .min_w(px(300.))
            .max_w(px(560.))
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.muted.opacity(0.35))
                    .text_xs()
                    .child(
                        Icon::new(file_icon(&name))
                            .with_size(Size::Small)
                            .text_color(theme.primary),
                    )
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(div().text_color(theme.muted_foreground).child(dir))
                            .child(
                                div()
                                    .text_color(theme.foreground)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            ),
                    )
                    .child(div().flex_1())
                    .children(self.note.map(|n| {
                        div()
                            .flex_none()
                            .px_1p5()
                            .rounded_sm()
                            .bg(theme.muted)
                            .text_color(theme.muted_foreground)
                            .child(n)
                    }))
                    .child(
                        div()
                            .flex_none()
                            .px_1p5()
                            .rounded_sm()
                            .bg(badge_color.opacity(0.15))
                            .text_color(badge_color)
                            .child(badge),
                    ),
            )
            .when(!loading && self.error.is_none(), |card| {
                card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .pt_2()
                        .text_xs()
                        .child(
                            div()
                                .text_color(theme.success)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("+{added}")),
                        )
                        .child(
                            div()
                                .text_color(theme.danger)
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("−{removed}")),
                        )
                        .child(
                            div()
                                .text_color(theme.muted_foreground)
                                .child(detail.join(" · ")),
                        ),
                )
            })
            .child(code)
            .child(
                div()
                    .px_3()
                    .pb_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(if more > 0 {
                        format!("{more} more lines. {}", self.hint)
                    } else {
                        self.hint.to_string()
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[core::prelude::v1::test]
    fn reads_git_diff_without_headers() {
        let text = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n a\n-b\n+c\n\\ No newline at end of file\n@@ -9 +9 @@\n+d\n";
        let (l, hunks) = git_diff_lines(text);
        assert_eq!(l, lines(&[" a", "-b", "+c", "+d"]));
        assert_eq!(hunks, 2);
        let (l, hunks) = git_diff_lines("New file x\n+one\n+\n");
        assert_eq!((l, hunks), (lines(&["+one", "+"]), 1));
        assert_eq!(git_diff_lines("").1, 0);
    }

    #[core::prelude::v1::test]
    fn kind_from_git_letter() {
        assert_eq!(ChangeKind::from_git('?'), ChangeKind::New);
        assert_eq!(ChangeKind::from_git('D'), ChangeKind::Deleted);
        assert_eq!(ChangeKind::from_git('M'), ChangeKind::Edited);
    }

    #[core::prelude::v1::test]
    fn counts_and_classifies_lines() {
        let (a, r, shown, more) = summarize(&lines(&[" ctx", "-old", "+new", "+more"]), 10);
        assert_eq!((a, r, more), (2, 1, 0));
        assert_eq!(shown[0], (Kind::Context, "ctx".to_string()));
        assert_eq!(shown[1], (Kind::Removed, "old".to_string()));
        assert_eq!(shown[2], (Kind::Added, "new".to_string()));
    }

    #[core::prelude::v1::test]
    fn counts_everything_but_shows_only_max() {
        let diff: Vec<String> = (0..20).map(|i| format!("+line {i}")).collect();
        let (a, _, shown, more) = summarize(&diff, 14);
        assert_eq!((a, shown.len(), more), (20, 14, 6));
    }

    #[core::prelude::v1::test]
    fn cuts_long_lines_on_char_boundaries_and_expands_tabs() {
        let long = format!("+\t{}", "é".repeat(300));
        let (_, _, shown, _) = summarize(&[long], 1);
        assert!(shown[0].1.starts_with("    é"));
        assert!(shown[0].1.ends_with('…'));
        assert_eq!(shown[0].1.chars().count(), MAX_CHARS + 1);
        assert_eq!(summarize(&lines(&["", "+"]), 5).2.len(), 2);
    }
}
