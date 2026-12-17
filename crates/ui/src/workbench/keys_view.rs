//! Settings > Keyboard: every command with its shortcut, and recording a new one.
use super::Workbench;
use crate::keymap::{self, CATEGORIES, COMMANDS};
use crate::widgets;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl Workbench {
    /// Saves the shortcuts and makes them live at once.
    fn apply_keymap(&mut self, cx: &mut Context<Self>) {
        let _ = self.db.set_setting(keymap::SETTING, &self.keymap.to_json());
        keymap::install(&self.keymap, cx);
        cx.notify();
    }

    fn start_recording(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.recording = Some(id);
        self.keys_notice.clear();
        cx.notify();
    }

    /// A key was pressed while recording (taken before any binding could run it).
    pub(crate) fn record_key(&mut self, k: &Keystroke, cx: &mut Context<Self>) {
        let Some(id) = self.recording else {
            return;
        };
        let plain = !(k.modifiers.control || k.modifiers.alt || k.modifiers.platform);
        if plain && k.key == "escape" {
            self.recording = None;
            self.keys_notice.clear();
            cx.notify();
            return;
        }
        let Some(keys) = keymap::from_keystroke(k) else {
            return; // a modifier on its own: wait for the real key
        };
        match self.keymap.set(id, &keys) {
            Ok(moved) => {
                self.recording = None;
                let title = keymap::command(id).map_or("", |c| c.title);
                self.keys_notice = if moved.is_empty() {
                    format!("{} is now {}.", title, keymap::display(&keys))
                } else {
                    format!(
                        "{} is now {}. It was taken from {}, which has no shortcut now.",
                        title,
                        keymap::display(&keys),
                        moved.join(", ")
                    )
                };
                self.apply_keymap(cx);
            }
            // Keep recording so the user can try another key.
            Err(e) => {
                self.keys_notice = e;
                cx.notify();
            }
        }
    }

    fn keys_matching(&self, filter: &str) -> Vec<&'static keymap::Command> {
        let f = filter.trim().to_lowercase();
        COMMANDS
            .iter()
            .filter(|c| {
                f.is_empty()
                    || c.title.to_lowercase().contains(&f)
                    || c.category.to_lowercase().contains(&f)
                    || keymap::display(&self.keymap.get(c.id))
                        .to_lowercase()
                        .contains(&f)
            })
            .collect()
    }

    /// One shortcut drawn as key caps: `Ctrl` `Shift` `P`.
    fn key_caps(keys: &str, theme: &Theme) -> Div {
        let mut row = div().flex().items_center().gap_1();
        for (si, step) in keymap::display(keys).split(' ').enumerate() {
            if si > 0 {
                row = row.child(
                    div()
                        .px_0p5()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("then"),
                );
            }
            for part in step.split('+').filter(|p| !p.is_empty()) {
                row = row.child(
                    div()
                        .min_w(px(22.))
                        .h(px(22.))
                        .px_1p5()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .border_1()
                        .border_b_2()
                        .border_color(theme.border)
                        .bg(theme.muted.opacity(0.5))
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.foreground)
                        .child(part.to_string()),
                );
            }
        }
        row
    }

    /// The Keyboard tab of the settings page.
    pub(crate) fn keys_page(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let filter = self.keys_filter.read(cx).value().to_string();
        let shown = self.keys_matching(&filter);
        let changed = COMMANDS
            .iter()
            .filter(|c| !self.keymap.is_default(c.id))
            .count();

        let mut page = div().flex().flex_col().gap_3().child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(
                    Input::new(&self.keys_filter).prefix(widgets::glyph(IconName::Search, &theme)),
                ))
                .when(changed > 0, |d| {
                    d.child(
                        Button::new("keys-reset-all")
                            .small()
                            .icon(Icon::new(IconName::RotateCcw))
                            .label(format!("Reset all ({changed})"))
                            .on_click(cx.listener(|this, _, _w, cx| {
                                this.keymap.reset_all();
                                this.recording = None;
                                this.keys_notice =
                                    "All shortcuts are back to their defaults.".into();
                                this.apply_keymap(cx);
                            })),
                    )
                }),
        );
        page = page.child(div().text_xs().text_color(theme.muted_foreground).child(
            "Click Change, then press the new keys (Esc cancels). A shortcut needs Ctrl, Alt or Cmd, \
             or is an F-key. Taking a shortcut another command uses moves it here. Inside the \
             terminal, Ctrl shortcuts for saving, closing, opening and searching go to the shell.",
        ));
        if !self.keys_notice.is_empty() {
            page = page.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(theme.primary.opacity(0.1))
                    .text_sm()
                    .child(self.keys_notice.clone()),
            );
        }
        for category in CATEGORIES {
            let rows: Vec<_> = shown.iter().filter(|c| c.category == *category).collect();
            if rows.is_empty() {
                continue;
            }
            let mut card = widgets::card(&theme).gap_0p5().p_2();
            for c in rows {
                let id = c.id;
                let keys = self.keymap.get(id);
                let recording = self.recording == Some(id);
                let is_default = self.keymap.is_default(id);
                let shortcut: AnyElement = if recording {
                    div()
                        .px_2()
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.primary)
                        .bg(theme.primary.opacity(0.12))
                        .text_xs()
                        .text_color(theme.primary)
                        .child("Press the new keys…")
                        .into_any_element()
                } else if keys.is_empty() {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("No shortcut")
                        .into_any_element()
                } else {
                    Self::key_caps(&keys, &theme).into_any_element()
                };
                card = card.child(
                    div()
                        .id(SharedString::from(format!("key-row-{id}")))
                        .group("key-row")
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_2()
                        .py_1p5()
                        .rounded_md()
                        .when(recording, |d| d.bg(theme.list_active))
                        .when(!recording, |d| d.hover(|d| d.bg(theme.list_hover)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_sm()
                                .child(c.title)
                                .when(!is_default, |d| {
                                    d.child(
                                        div().text_xs().text_color(theme.primary).child("changed"),
                                    )
                                }),
                        )
                        .child(shortcut)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .w(px(150.))
                                .justify_end()
                                .when(recording, |d| {
                                    d.child(
                                        Button::new(SharedString::from(format!("key-cancel-{id}")))
                                            .xsmall()
                                            .label("Cancel")
                                            .on_click(cx.listener(|this, _, _w, cx| {
                                                this.recording = None;
                                                this.keys_notice.clear();
                                                cx.notify();
                                            })),
                                    )
                                })
                                .when(!recording, |d| {
                                    d.child(
                                        Button::new(SharedString::from(format!("key-edit-{id}")))
                                            .xsmall()
                                            .label("Change")
                                            .on_click(cx.listener(move |this, _, _w, cx| {
                                                this.start_recording(id, cx)
                                            })),
                                    )
                                    .when(!keys.is_empty(), |d| {
                                        d.child(
                                            widgets::icon_button(
                                                SharedString::from(format!("key-rm-{id}")),
                                                IconName::X,
                                                "Remove shortcut",
                                            )
                                            .xsmall()
                                            .on_click(
                                                cx.listener(move |this, _, _w, cx| {
                                                    let _ = this.keymap.set(id, "");
                                                    this.keys_notice.clear();
                                                    this.apply_keymap(cx);
                                                }),
                                            ),
                                        )
                                    })
                                    .when(!is_default, |d| {
                                        d.child(
                                            widgets::icon_button(
                                                SharedString::from(format!("key-reset-{id}")),
                                                IconName::RotateCcw,
                                                "Reset to default",
                                            )
                                            .xsmall()
                                            .on_click(
                                                cx.listener(move |this, _, _w, cx| {
                                                    this.keymap.reset(id);
                                                    this.keys_notice.clear();
                                                    this.apply_keymap(cx);
                                                }),
                                            ),
                                        )
                                    })
                                }),
                        ),
                );
            }
            page = page
                .child(
                    div()
                        .pt_1()
                        .child(widgets::section_label(*category, &theme)),
                )
                .child(card);
        }
        if shown.is_empty() {
            page = page.child(widgets::empty_state(
                IconName::Search,
                "No matching shortcuts",
                "Try a different word, or clear the search box.",
                &theme,
            ));
        }
        page.into_any_element()
    }
}
