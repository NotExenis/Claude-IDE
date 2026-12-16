//! Cursor model picker: a filterable list opened from the composer.
use super::*;
use crate::bridge;
use crate::widgets;
use agents::cursor::{self, Model};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::Input;

/// Whether a model matches the typed filter (case-insensitive, on id and label).
pub(crate) fn matches_filter(m: &Model, filter: &str) -> bool {
    let f = filter.trim().to_lowercase();
    f.is_empty() || m.id.to_lowercase().contains(&f) || m.label.to_lowercase().contains(&f)
}

impl Workbench {
    /// Display name of the chosen Cursor model.
    pub(crate) fn cursor_model_label(&self) -> String {
        match &self.cursor_model {
            None => "Auto".to_string(),
            Some(id) => self
                .cursor_models
                .iter()
                .find(|m| &m.id == id)
                .map(|m| m.label.clone())
                .unwrap_or_else(|| id.clone()),
        }
    }

    pub(crate) fn open_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model_picker = true;
        self.model_filter.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        if self.cursor_models.is_empty() {
            self.model_error.clear();
            cx.spawn_in(window, async move |this, cx| {
                let res =
                    bridge::run(async { cursor::list_models().await.map_err(|e| e.to_string()) })
                        .await
                        .and_then(|r| r);
                this.update(cx, |this, cx| {
                    match res {
                        Ok(list) if !list.is_empty() => this.cursor_models = list,
                        Ok(_) => this.model_error = "The CLI returned no models.".into(),
                        Err(e) => this.model_error = e,
                    }
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    pub(crate) fn close_model_picker(&mut self, cx: &mut Context<Self>) {
        if self.model_picker {
            self.model_picker = false;
            cx.notify();
        }
    }

    fn pick_model(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let _ = self
            .db
            .set_setting("cursor_model", id.as_deref().unwrap_or(""));
        self.cursor_model = id;
        self.model_picker = false;
        cx.notify();
    }

    pub(crate) fn view_model_picker(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.model_picker {
            return None;
        }
        let theme = cx.theme().clone();
        let filter = self.model_filter.read(cx).value().to_string();
        let mut list = div()
            .id("model-list")
            .flex()
            .flex_col()
            .max_h(px(340.))
            .overflow_y_scroll()
            .p_1();
        if self.cursor_models.is_empty() && self.model_error.is_empty() {
            list = list.child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Loading models…"),
            );
        }
        if !self.model_error.is_empty() {
            list = list.child(widgets::banner(self.model_error.clone(), theme.danger));
        }
        for (i, m) in self
            .cursor_models
            .iter()
            .enumerate()
            .filter(|(_, m)| matches_filter(m, &filter))
        {
            let chosen = match &self.cursor_model {
                Some(id) => *id == m.id,
                None => m.id == "auto",
            };
            let id = m.id.clone();
            list = list.child(
                div()
                    .id(("model", i))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(theme.list_hover))
                    .child(div().w(px(16.)).children(
                        chosen.then(|| gpui_kit::component::Icon::new(IconName::Check).small()),
                    ))
                    .child(div().flex_1().truncate().text_sm().child(m.label.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(m.id.clone()),
                    )
                    .on_click(cx.listener(move |this, _, _w, cx| {
                        let pick = (id != "auto").then(|| id.clone());
                        this.pick_model(pick, cx);
                    })),
            );
        }
        let me = cx.entity().downgrade();
        Some(
            div()
                .id("model-overlay")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(90.))
                .bg(theme.overlay)
                .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                    me.update(cx, |this, cx| this.close_model_picker(cx)).ok();
                })
                .child(
                    div()
                        .w(px(560.))
                        .rounded_xl()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Left, |_, _w, cx| cx.stop_propagation())
                        .child(
                            div()
                                .p_2()
                                .border_b_1()
                                .border_color(theme.border)
                                .child(Input::new(&self.model_filter)),
                        )
                        .child(list),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn filter_matches_id_or_label_case_insensitively() {
        let m = Model {
            id: "gpt-5.2".into(),
            label: "GPT-5.2".into(),
        };
        assert!(matches_filter(&m, ""));
        assert!(matches_filter(&m, " GPT"));
        assert!(matches_filter(&m, "5.2"));
        assert!(!matches_filter(&m, "claude"));
    }
}
