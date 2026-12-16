//! The settings page, rendered from the registry in `crate::settings`.
use super::{Screen, Workbench};
use crate::settings::{self, Def, Kind, CATEGORIES, TOOL_PRESETS};
use crate::widgets::{self, chip};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::*;
use gpui_kit::*;
use std::path::PathBuf;

/// The text box behind a text setting.
pub(crate) enum SettingInput {
    Line(Entity<InputState>),
    Multi(Entity<TextareaState>),
}

impl Workbench {
    /// Saves a changed value and applies it.
    fn set_setting(
        &mut self,
        key: &'static str,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.set(&self.db, key, value);
        self.apply_settings(window, cx);
    }

    fn reset_setting(&mut self, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.reset(&self.db, key);
        // Text boxes show the stored value: refresh them.
        if let Some(input) = self.settings_inputs.get(key) {
            let text = self.settings.text(key);
            match input {
                SettingInput::Line(e) => e.update(cx, |s, cx| s.set_value(text, window, cx)),
                SettingInput::Multi(e) => e.update(cx, |s, cx| s.set_value(text, window, cx)),
            }
        }
        self.apply_settings(window, cx);
    }

    /// Pushes the settings into the places that use them and re-renders.
    pub(crate) fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = &self.settings;
        // Tree filter and file limits (shared by the explorer, search and project detection).
        let filter = crate::workspace::TreeFilter {
            hidden: s.hidden_folders(),
            show_dotfiles: s.bool("show_hidden_files"),
            folders_first: s.text("sort_order") == "folders_first",
        };
        let filter_changed = crate::workspace::filter() != filter;
        crate::workspace::set_filter(filter);
        crate::workspace::set_file_limits(
            s.int("max_file_mb") as u64 * 1024 * 1024,
            s.int("search_max_file_kb") as u64 * 1024,
        );
        remote::set_options(
            s.int("ssh_persist_hours") as u32,
            s.int("ssh_connect_timeout") as u32,
            s.int("sshfs_cache_seconds") as u32,
        );
        let edits = s.bool("allow_edits");
        let ui_font = px(s.int("ui_font_size") as f32);
        self.allow_edits = edits;
        if cx.theme().font_size != ui_font {
            Theme::global_mut(cx).font_size = ui_font;
        }
        // Open editors.
        let tabs: Vec<_> = self.tabs.iter().map(|t| t.editor.clone()).collect();
        for editor in tabs {
            self.configure_editor(&editor, window, cx);
        }
        self.settings.save_tools(&self.db);
        if filter_changed {
            self.refresh_tree(window, cx);
        }
        cx.notify();
    }

    fn add_tool_from_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.tool_input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        match self.settings.add_tool(&text) {
            Ok(()) => {
                self.settings_notice.clear();
                self.tool_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.apply_settings(window, cx);
            }
            Err(e) => {
                self.settings_notice = e;
                cx.notify();
            }
        }
    }

    /// The text box for a text setting, created on first use.
    fn setting_input(
        &mut self,
        def: &'static Def,
        multiline: bool,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.settings_inputs.contains_key(def.key) {
            let initial = self.settings.text(def.key);
            let key = def.key;
            let input = if multiline {
                let e = cx.new(|cx| {
                    let mut s = TextareaState::new(window, cx)
                        .auto_grow(3, 8)
                        .placeholder(placeholder);
                    s.set_value(initial, window, cx);
                    s
                });
                cx.subscribe_in(&e, window, move |this, e, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let v = e.read(cx).value().to_string();
                        this.set_setting(key, &v, window, cx);
                    }
                })
                .detach();
                SettingInput::Multi(e)
            } else {
                let e = cx.new(|cx| {
                    let mut s = InputState::new(window, cx).placeholder(placeholder);
                    s.set_value(initial, window, cx);
                    s
                });
                cx.subscribe_in(&e, window, move |this, e, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let v = e.read(cx).value().to_string();
                        this.set_setting(key, &v, window, cx);
                    }
                })
                .detach();
                SettingInput::Line(e)
            };
            self.settings_inputs.insert(def.key, input);
        }
        self.settings_inputs.get(def.key).map(|i| match i {
            SettingInput::Line(e) => Input::new(e).into_any_element(),
            SettingInput::Multi(e) => Textarea::new(e).into_any_element(),
        })
    }

    /// One row: title and description on the left, the control on the right.
    fn setting_row(
        &mut self,
        def: &'static Def,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let key = def.key;
        let is_default = self.settings.is_default(key);
        let mut stacked = false;
        let control: AnyElement = match def.kind {
            Kind::Bool { .. } => Switch::new(SharedString::from(format!("set-{key}")))
                .checked(self.settings.bool(key))
                .on_click(cx.listener(move |this, on: &bool, window, cx| {
                    this.set_setting(key, if *on { "on" } else { "off" }, window, cx)
                }))
                .into_any_element(),
            Kind::Int {
                min,
                max,
                step,
                unit,
                ..
            } => {
                let v = self.settings.int(key);
                let (lo, hi) = (v - step >= min, v + step <= max);
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new(SharedString::from(format!("dec-{key}")))
                            .xsmall()
                            .icon(Icon::new(IconName::Minus))
                            .disabled(!lo)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let v = this.settings.int(key) - step;
                                this.set_setting(key, &v.to_string(), window, cx)
                            })),
                    )
                    .child(
                        div()
                            .min_w(px(78.))
                            .flex()
                            .justify_center()
                            .text_sm()
                            .child(format!("{v} {unit}")),
                    )
                    .child(
                        Button::new(SharedString::from(format!("inc-{key}")))
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
                            .disabled(!hi)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let v = this.settings.int(key) + step;
                                this.set_setting(key, &v.to_string(), window, cx)
                            })),
                    )
                    .into_any_element()
            }
            Kind::Choice { options, .. } => {
                let current = self.settings.text(key);
                let mut row = div().flex().flex_wrap().gap_1p5().justify_end();
                for (i, (value, label)) in options.iter().enumerate() {
                    row = row.child(chip(
                        SharedString::from(format!("{key}-{i}")),
                        *label,
                        current == *value,
                        &theme,
                        cx.listener(move |this, _, window, cx| {
                            this.set_setting(key, value, window, cx)
                        }),
                    ));
                }
                row.into_any_element()
            }
            Kind::Text {
                multiline,
                placeholder,
                ..
            } => {
                stacked = true;
                self.setting_input(def, multiline, placeholder, window, cx)
                    .unwrap_or_else(|| div().into_any_element())
            }
        };
        let head = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(def.title),
                    )
                    .children((!is_default).then(|| {
                        widgets::icon_button(
                            SharedString::from(format!("reset-{key}")),
                            IconName::RotateCcw,
                            "Reset to default",
                        )
                        .xsmall()
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.reset_setting(key, window, cx),
                        ))
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(def.desc),
            );
        if stacked {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(head)
                .child(control)
                .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(head)
                .child(div().flex_none().child(control))
                .into_any_element()
        }
    }

    /// The allow-list editor for Claude's commands (not a plain value, so it has its own card).
    fn tools_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let mut tools = div().flex().flex_wrap().gap_1p5();
        for (i, t) in self.settings.allowed_tools.iter().enumerate() {
            let pattern = t.clone();
            tools = tools.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(26.))
                    .pl_2p5()
                    .pr_1()
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .text_xs()
                    .child(t.clone())
                    .child(
                        widgets::icon_button(("tool-rm", i), IconName::X, "Remove").on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.settings.allowed_tools.retain(|x| *x != pattern);
                                this.apply_settings(window, cx);
                            }),
                        ),
                    ),
            );
        }
        if self.settings.allowed_tools.is_empty() {
            tools =
                tools.child(div().text_xs().text_color(theme.muted_foreground).child(
                    "Nothing allowed: the agent can read and edit files but not run commands.",
                ));
        }
        let mut presets = div().flex().flex_wrap().gap_1p5();
        for (i, (label, patterns)) in TOOL_PRESETS.iter().enumerate() {
            presets = presets.child(
                Button::new(("preset", i))
                    .xsmall()
                    .icon(Icon::new(IconName::Plus))
                    .label(*label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.settings.add_preset(patterns);
                        this.apply_settings(window, cx);
                    })),
            );
        }
        widgets::card(&theme)
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child("Commands Claude may run without asking"),
            )
            .child(
                div().text_xs().text_color(theme.muted_foreground).child(
                    "Claude runs headless here, so it cannot ask first: anything not listed is denied. \
                     A pattern like Bash(git status:*) allows that command and its arguments. Everything \
                     matching runs on your machine with your rights, also in a remote folder (it is mounted locally).",
                ),
            )
            .child(tools)
            .child(presets)
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.tool_input)))
                    .child(
                        Button::new("tool-add")
                            .small()
                            .label("Add")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_tool_from_input(window, cx)
                            })),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn view_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let filter = self.settings_filter.read(cx).value().to_string();
        let mut page = div()
            .w_full()
            .max_w(px(760.))
            .flex()
            .flex_col()
            .gap_3()
            .p_8()
            .child(widgets::page_header(
                "Settings",
                "Saved automatically. Changed settings have a reset arrow.",
                widgets::icon_button("settings-back", IconName::X, "Close").on_click(cx.listener(
                    |this, _, _w, cx| {
                        this.screen = Screen::Workbench;
                        cx.notify();
                    },
                )),
                &theme,
            ))
            .child(
                Input::new(&self.settings_filter).prefix(widgets::glyph(IconName::Search, &theme)),
            );
        let searching = !filter.trim().is_empty();
        // One category per tab; a search looks through all of them.
        if !searching {
            let mut tabs = div().flex().flex_wrap().gap_1p5();
            for (i, name) in CATEGORIES.iter().chain(["About"].iter()).enumerate() {
                tabs = tabs.child(chip(
                    ("settings-tab", i),
                    *name,
                    self.settings_tab == i,
                    &theme,
                    cx.listener(move |this, _, _w, cx| {
                        this.settings_tab = i;
                        cx.notify();
                    }),
                ));
            }
            page = page.child(tabs);
        }
        let mut shown = 0;
        for (ci, category) in CATEGORIES.iter().enumerate() {
            if !searching && ci != self.settings_tab {
                continue;
            }
            let defs: Vec<&'static Def> = settings::DEFS
                .iter()
                .filter(|d| d.category == *category && settings::matches_filter(d, &filter))
                .collect();
            let tools_here = *category == "Chat and agent"
                && [
                    "command",
                    "allow",
                    "tool",
                    "bash",
                    "shell",
                    "permission",
                    "agent",
                ]
                .iter()
                .any(|w| {
                    filter.trim().is_empty()
                        || w.contains(&filter.trim().to_lowercase())
                        || filter.trim().to_lowercase().contains(w)
                });
            if defs.is_empty() && !tools_here {
                continue;
            }
            let mut card = widgets::card(&theme).gap_4();
            if *category == "General" && filter.trim().is_empty() {
                card = card.child(self.theme_card(cx));
            }
            for d in &defs {
                card = card.child(self.setting_row(d, window, cx));
                shown += 1;
            }
            if searching {
                page = page.child(
                    div()
                        .pt_2()
                        .child(widgets::section_label(*category, &theme)),
                );
            }
            page = page.child(card);
            if tools_here {
                page = page.child(self.tools_card(cx));
                shown += 1;
            }
        }
        let about_tab = !searching && self.settings_tab == CATEGORIES.len();
        let about_match = searching
            && ["about", "data", "folder"]
                .iter()
                .any(|w| w.contains(&filter.trim().to_lowercase()));
        if shown == 0 && !about_tab && !about_match {
            page = page.child(widgets::empty_state(
                IconName::Search,
                "No matching settings",
                "Try a different word, or clear the search box.",
                &theme,
            ));
        }
        if about_tab || about_match {
            let data: PathBuf = self.root.clone();
            page = page
                .child(div().pt_2().child(widgets::section_label("About", &theme)))
                .child(
                    widgets::card(&theme).gap_1().child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("Data folder: {}", data.display())),
                    ),
                );
        }
        if !self.settings_notice.is_empty() {
            page = page.child(widgets::banner(self.settings_notice.clone(), theme.danger));
        }
        div()
            .id("settings-page")
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(page)
    }
}
