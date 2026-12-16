use super::files::file_name;
use super::Workbench;
use crate::widgets::{empty_state, file_icon, icon_button};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Editor;
use gpui_kit::component::Size;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl Workbench {
    pub(crate) fn view_editor(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();

        let mut tabs = div()
            .id("tabs")
            .flex()
            .flex_none()
            .items_end()
            .h(px(38.))
            .overflow_x_scroll()
            .bg(theme.tab_bar)
            .border_b_1()
            .border_color(theme.border);
        for (i, t) in self.tabs.iter().enumerate() {
            let active = i == self.active;
            let name = file_name(&t.path);
            let dirty = t.dirty;
            let preview = t.preview;
            tabs = tabs.child(
                div()
                    .id(("tab", i))
                    .group("tab")
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .h_full()
                    .pl_3()
                    .pr_1p5()
                    .border_r_1()
                    .border_color(theme.border)
                    .text_sm()
                    .cursor_pointer()
                    .when(active, |d| {
                        d.bg(theme.tab_active)
                            .text_color(theme.tab_active_foreground)
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .right_0()
                                    .h(px(2.))
                                    .bg(theme.primary),
                            )
                    })
                    .when(!active, |d| {
                        d.text_color(theme.muted_foreground)
                            .hover(|d| d.bg(theme.list_hover).text_color(theme.foreground))
                    })
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _w, cx| {
                        if ev.click_count() >= 2 {
                            if let Some(t) = this.tabs.get_mut(i) {
                                t.preview = false;
                            }
                        }
                        this.activate_tab(i, cx)
                    }))
                    .child(
                        Icon::new(file_icon(&name))
                            .with_size(Size::Small)
                            .text_color(if active {
                                theme.primary
                            } else {
                                theme.muted_foreground
                            }),
                    )
                    .child(div().when(preview, |d| d.italic()).child(name))
                    .child(
                        // A dirty tab shows a dot that turns into the close icon on hover.
                        div()
                            .size(px(22.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(dirty, |d| {
                                d.child(
                                    div()
                                        .size(px(8.))
                                        .rounded_full()
                                        .bg(theme.warning)
                                        .group_hover("tab", |s| s.size(px(0.))),
                                )
                            })
                            .child(
                                div()
                                    .when(dirty, |d| d.absolute())
                                    .invisible()
                                    .group_hover("tab", |s| s.visible())
                                    .when(active, |d| d.visible())
                                    .child(
                                        icon_button(("close", i), IconName::X, "Close")
                                            .xsmall()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.close_tab(i, window, cx)
                                            })),
                                    ),
                            ),
                    ),
            );
        }

        let body: AnyElement = match self.tabs.get(self.active) {
            Some(tab) => div()
                .flex_1()
                .min_h_0()
                .child(Editor::new(&tab.editor).h(relative(1.)).bordered(false))
                .into_any_element(),
            None => empty_state(
                IconName::FileCode,
                "No file open",
                "Pick a file from the explorer to start editing, or press Ctrl+Shift+P for commands.",
                &theme,
            )
            .into_any_element(),
        };

        let mut col = div().size_full().flex().flex_col();
        if !self.tabs.is_empty() {
            col = col.child(tabs);
        }
        col.child(body)
    }
}
