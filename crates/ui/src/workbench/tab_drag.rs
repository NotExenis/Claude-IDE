//! Reordering tabs by dragging. Editor tabs and terminal tabs are separate drag types, so a
//! tab can only be dropped in its own tab bar.
use super::Workbench;
use gpui_kit::component::*;
use gpui_kit::*;

/// An editor tab being dragged (by its index when the drag started).
#[derive(Clone)]
pub(crate) struct DraggedTab {
    pub from: usize,
    pub name: String,
}

/// A terminal tab being dragged.
#[derive(Clone)]
pub(crate) struct DraggedTermTab {
    pub id: u64,
    pub title: String,
}

/// The label that follows the mouse while a tab is dragged.
/// `.1` = where the tab was grabbed, so the label stays under the pointer.
pub(crate) struct TabGhost(pub String, pub Point<Pixels>);

impl Render for TabGhost {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        crate::widgets::at_pointer(
            self.1,
            div()
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(theme.secondary)
                .border_1()
                .border_color(theme.primary.opacity(0.6))
                .text_color(theme.foreground)
                .text_sm()
                .shadow_md()
                .child(self.0.clone()),
        )
    }
}

impl Workbench {
    /// Puts the editor tab at `from` in the slot `to` (past the end = last).
    pub(crate) fn move_editor_tab(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        self.dragging_tab = None;
        self.active = crate::reorder::move_item(&mut self.tabs, from, to, self.active);
        // A pending "close again to discard" refers to a path, so it survives the move.
        cx.notify();
    }

    /// The terminal tabs' ids in the order shown.
    pub(crate) fn terminal_order(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self
            .terminal
            .iter()
            .chain(self.term_tabs.iter())
            .map(|p| p.id())
            .collect();
        // Tabs the user placed keep their place; newer ones follow in opening order.
        ids.sort_by_key(|id| {
            (
                self.term_order
                    .iter()
                    .position(|x| x == id)
                    .unwrap_or(usize::MAX),
                *id,
            )
        });
        ids
    }

    /// Puts the terminal tab `id` in the slot of tab `onto` (`None` = last).
    pub(crate) fn move_terminal_tab(&mut self, id: u64, onto: Option<u64>, cx: &mut Context<Self>) {
        self.dragging_term = None;
        let mut order = self.terminal_order();
        let Some(from) = order.iter().position(|x| *x == id) else {
            return;
        };
        let to = onto
            .and_then(|o| order.iter().position(|x| *x == o))
            .unwrap_or(usize::MAX);
        crate::reorder::move_item(&mut order, from, to, 0);
        self.term_order = order;
        cx.notify();
    }

    /// Clears the "being dragged" marks once no drag is going on.
    pub(crate) fn settle_tab_drags(&mut self, cx: &App) {
        if !cx.has_active_drag() {
            self.dragging_tab = None;
            self.dragging_term = None;
        }
    }
}
