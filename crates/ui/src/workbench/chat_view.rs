use super::{Status, Workbench};
use crate::usage::{self, Severity};
use crate::widgets::{banner, chip, empty_state, icon_button};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::text::TextView;
use gpui_kit::component::Size;
use gpui_kit::component::*;
use gpui_kit::*;
use store::Role;

impl Workbench {
    pub(crate) fn view_chat(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let now = usage::now();
        let streaming = self
            .run
            .as_ref()
            .filter(|r| Some(r.chat_id) == self.current);

        // ---- message log ----
        let show_tools = self.settings.bool("show_tool_calls");
        let chat_font = px(self.settings.int("chat_font_size") as f32);
        let mut log = div()
            .text_size(chat_font)
            .id("chat-log")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.chat_scroll)
            .flex()
            .flex_col()
            .gap_5()
            .px_4()
            .py_5();
        for m in &self.messages {
            match m.role {
                Role::Note => {
                    log = log.child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_3()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(div().flex_1().h(px(1.)).bg(theme.border))
                            .child(m.content.clone())
                            .child(div().flex_1().h(px(1.)).bg(theme.border)),
                    );
                }
                Role::Tool if !show_tools => {}
                Role::Tool => log = log.child(tool_line(&m.content, None, &theme)),
                Role::User | Role::Assistant => {
                    let assistant = m.role == Role::Assistant;
                    let who = if assistant {
                        m.account_name
                            .clone()
                            .unwrap_or_else(|| "removed account".into())
                    } else {
                        "You".into()
                    };
                    let content = m.content.clone();
                    let body: AnyElement = if assistant {
                        TextView::markdown(ElementId::from(("msg", m.id as usize)), content.clone())
                            .selectable(true)
                            .into_any_element()
                    } else {
                        div().child(content.clone()).into_any_element()
                    };
                    log = log.child(bubble(
                        m.id as usize,
                        who,
                        body,
                        Some(content),
                        assistant,
                        &theme,
                        cx,
                    ));
                }
            }
        }
        if let Some(run) = streaming {
            for t in run.tools.iter().filter(|_| show_tools) {
                log = log.child(tool_line(&t.summary, Some(t.ok), &theme));
            }
            let body: AnyElement = if run.buf.is_empty() {
                div()
                    .text_color(theme.muted_foreground)
                    .child("Thinking…")
                    .into_any_element()
            } else {
                TextView::markdown(ElementId::from(("stream", 0usize)), run.buf.clone())
                    .into_any_element()
            };
            log = log.child(bubble(
                usize::MAX,
                run.account.name.clone(),
                body,
                None,
                true,
                &theme,
                cx,
            ));
        }
        let center: AnyElement = if self.messages.is_empty() && streaming.is_none() {
            let hint = if self.accounts.is_empty() {
                "Add an account from the rail on the left to begin."
            } else {
                "Ask about your code, or type / to use a skill. Pick the account below."
            };
            empty_state(IconName::Sparkles, "Start a conversation", hint, &theme).into_any_element()
        } else {
            log.into_any_element()
        };

        // ---- header ----
        let title = self
            .current
            .and_then(|id| self.chats.iter().find(|c| c.id == id))
            .map(|c| c.title.clone())
            .unwrap_or_else(|| "New chat".into());
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(44.))
            .pl_4()
            .pr_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .children((!self.messages.is_empty()).then(|| {
                icon_button(
                    "header-export",
                    IconName::Download,
                    "Export chat as Markdown",
                )
                .on_click(cx.listener(|this, _, window, cx| this.export_chat(window, cx)))
            }))
            .child(
                icon_button("header-new-chat", IconName::Plus, "New chat")
                    .on_click(cx.listener(|this, _, _w, cx| this.new_chat(cx))),
            );

        // ---- account picker ----
        let mut picker = div().flex().flex_wrap().items_center().gap_1p5();
        let mut any_ready = false;
        for r in self.accounts.iter().filter(|r| r.status == Status::Ready) {
            any_ready = true;
            let id = r.account.id;
            picker = picker.child(chip(
                ("acct", id as usize),
                r.account.name.clone(),
                self.selected == Some(id),
                &theme,
                cx.listener(move |this, _, _w, cx| {
                    this.selected = Some(id);
                    cx.notify();
                }),
            ));
        }
        let selected_is_cursor = self.accounts.iter().any(|r| {
            Some(r.account.id) == self.selected && r.account.provider == store::Provider::Cursor
        });
        if selected_is_cursor {
            picker = picker.child(chip(
                "cursor-model",
                format!("Model: {}", self.cursor_model_label()),
                false,
                &theme,
                cx.listener(|this, _, window, cx| this.open_model_picker(window, cx)),
            ));
        }
        if !any_ready {
            picker = picker.child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("No signed-in account. Open Accounts to add one."),
            );
        }
        let usage_label = self
            .selected
            .and_then(|id| self.status_label(id, now))
            .map(|e| e.label());

        // ---- composer ----
        let busy = self.run.is_some();
        let action = if busy {
            Button::new("stop")
                .danger()
                .small()
                .icon(Icon::new(IconName::Square))
                .tooltip("Stop")
                .on_click(cx.listener(|this, _, _w, cx| this.stop(cx)))
        } else {
            Button::new("send")
                .primary()
                .small()
                .icon(Icon::new(IconName::ArrowUp))
                .tooltip("Send (Enter)")
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        };
        let composer = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_xl()
            .border_1()
            .border_color(theme.input)
            .bg(theme.secondary)
            .child(
                Textarea::new(&self.chat_input)
                    .appearance(false)
                    .bordered(false),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(picker))
                    .children(usage_label.map(|l| {
                        div()
                            .flex_none()
                            .pb_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(l)
                    }))
                    .child(action),
            );

        let mut foot = div().flex().flex_col().gap_2().px_4().pb_3();
        if !self.notice.is_empty() {
            foot = foot.child(banner(self.notice.clone(), theme.danger));
        }
        if let Some(p) = self.changes_panel(cx) {
            foot = foot.child(p);
        }
        if let Some(r) = self.retry_bar(cx) {
            foot = foot.child(r);
        }
        if let Some(h) = self.usage_hint(now, cx) {
            foot = foot.child(h);
        }
        if let Some(sug) = self.skill_suggestions(cx) {
            foot = foot.child(sug);
        }
        foot = foot.child(composer);

        div()
            .size_full()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(theme.border)
            .child(header)
            .child(center)
            .child(foot)
    }

    /// Offered when the last message has no reply: re-run it on another account.
    fn retry_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.run.is_some() || self.messages.last()?.role != Role::User {
            return None;
        }
        let theme = cx.theme().clone();
        let mut bar = div().flex().flex_wrap().items_center().gap_1p5().child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("No reply yet. Retry on"),
        );
        let mut any = false;
        for r in self.accounts.iter().filter(|r| r.status == Status::Ready) {
            any = true;
            let id = r.account.id;
            bar = bar.child(chip(
                ("retry", id as usize),
                r.account.name.clone(),
                false,
                &theme,
                cx.listener(move |this, _, window, cx| this.retry_on(id, window, cx)),
            ));
        }
        any.then(|| bar.into_any_element())
    }

    /// Warns when the selected account is close to a limit and points at a roomier one.
    fn usage_hint(&self, now: i64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme().clone();
        let eff = self.selected.and_then(|id| self.status_label(id, now))?;
        let severity = eff.severity();
        if severity == Severity::Ok {
            return None;
        }
        let name = &self
            .accounts
            .iter()
            .find(|r| Some(r.account.id) == self.selected)?
            .account
            .name;
        let (kind, win) = eff.worst()?;
        let reset = win
            .resets_in
            .map(|s| format!(", resets in {}", usage::fmt_duration(s)))
            .unwrap_or_default();
        let msg = if severity == Severity::Critical {
            format!(
                "“{name}” is at its {kind} limit ({:.0}%{reset}).",
                win.fraction * 100.0
            )
        } else {
            format!(
                "“{name}” has used {:.0}% of its {kind} limit{reset}.",
                win.fraction * 100.0
            )
        };
        let color = if severity == Severity::Critical {
            theme.danger
        } else {
            theme.warning
        };
        let mut bar = banner(msg, color).flex().flex_wrap().items_center().gap_2();
        let best = self
            .accounts
            .iter()
            .filter(|r| r.status == Status::Ready && Some(r.account.id) != self.selected)
            .map(|r| {
                let peak = r
                    .usage
                    .as_ref()
                    .map(|u| usage::effective(u, now).peak())
                    .unwrap_or(0.0);
                (r, peak)
            })
            .filter(|(_, peak)| *peak < eff.peak())
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((r, _)) = best {
            let id = r.account.id;
            bar = bar.child(
                Button::new("switch-hint")
                    .small()
                    .outline()
                    .label(format!("Switch to “{}”", r.account.name))
                    .on_click(cx.listener(move |this, _, _w, cx| {
                        this.selected = Some(id);
                        cx.notify();
                    })),
            );
        }
        Some(bar.into_any_element())
    }

    /// Files the agent changed in its latest turn, with diff and revert.
    fn changes_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.changes.is_empty() || self.changes_chat != self.current {
            return None;
        }
        let theme = cx.theme().clone();
        let mut col = div()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_3()
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.secondary)
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child(format!("Agent changed {} file(s)", self.changes.len())),
            );
        for (i, c) in self.changes.iter().enumerate() {
            let added = c.diff.iter().filter(|l| l.starts_with('+')).count();
            let removed = c.diff.iter().filter(|l| l.starts_with('-')).count();
            let rel = self
                .workspace
                .as_deref()
                .and_then(|w| c.path.strip_prefix(w).ok())
                .unwrap_or(&c.path)
                .display()
                .to_string();
            let tag = match (c.reverted, c.original.is_none()) {
                (true, _) => " (reverted)",
                (false, true) => " (new)",
                _ => "",
            };
            let path = c.path.clone();
            let mut line = div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(if c.show_diff {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .with_size(Size::XSmall)
                    .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .id(("chg", i))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _w, cx| {
                            if let Some(c) = this.changes.get_mut(i) {
                                c.show_diff = !c.show_diff;
                                cx.notify();
                            }
                        }))
                        .child(format!("{rel}{tag}")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.success)
                        .child(format!("+{added}")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(format!("−{removed}")),
                );
            if !c.reverted {
                line = line
                    .child(
                        Button::new(("open-chg", i))
                            .xsmall()
                            .ghost()
                            .label("Open")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_file(path.clone(), window, cx)
                            })),
                    )
                    .child(
                        Button::new(("rev-chg", i))
                            .xsmall()
                            .ghost()
                            .danger()
                            .label("Revert")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.revert_change(i, window, cx)
                            })),
                    );
            }
            col = col.child(line);
            if c.show_diff {
                let mut lines = div()
                    .id(("diff", i))
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded_md()
                    .bg(theme.background)
                    .font_family(theme.mono_font_family.clone())
                    .text_xs();
                for l in c.diff.iter().take(400) {
                    let color = match l.chars().next() {
                        Some('+') => theme.success,
                        Some('-') => theme.danger,
                        _ => theme.muted_foreground,
                    };
                    lines = lines.child(div().text_color(color).child(l.clone()));
                }
                col = col.child(lines);
            }
        }
        Some(col.into_any_element())
    }
}

/// One compact chip for a tool call. `state` is `Some(None)` while it runs.
fn tool_line(summary: &str, state: Option<Option<bool>>, theme: &Theme) -> AnyElement {
    let (icon, color) = match state {
        Some(None) => (IconName::LoaderCircle, theme.muted_foreground),
        Some(Some(false)) => (IconName::X, theme.danger),
        _ => (IconName::Check, theme.success),
    };
    div()
        .flex()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .max_w_full()
                .px_2p5()
                .py_1()
                .rounded_md()
                .bg(theme.muted)
                .text_xs()
                .font_family(theme.mono_font_family.clone())
                .text_color(theme.muted_foreground)
                .child(Icon::new(icon).with_size(Size::XSmall).text_color(color))
                .child(div().min_w_0().truncate().child(summary.to_string())),
        )
        .into_any_element()
}

/// One chat message. Replies are flat with an avatar; your messages are a
/// right-aligned bubble.
fn bubble(
    id: usize,
    who: String,
    body: AnyElement,
    copy: Option<String>,
    assistant: bool,
    theme: &Theme,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    if !assistant {
        return div()
            .w_full()
            .flex()
            .justify_end()
            .child(
                div()
                    .max_w(relative(0.88))
                    .px_3()
                    .py_2()
                    .rounded_xl()
                    .bg(theme.primary.opacity(0.14))
                    .border_1()
                    .border_color(theme.primary.opacity(0.28))
                    .child(body),
            )
            .into_any_element();
    }
    let group = SharedString::from(format!("msg-{id}"));
    let initial = who
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    let mut header = div().flex().items_center().h(px(24.)).child(
        div()
            .flex_1()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .child(who),
    );
    if let Some(text) = copy {
        header = header.child(
            div()
                .invisible()
                .group_hover(group.clone(), |s| s.visible())
                .child(
                    icon_button(("copy", id), IconName::Copy, "Copy reply")
                        .xsmall()
                        .on_click(cx.listener(move |_, _, _w, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        })),
                ),
        );
    }
    div()
        .group(group)
        .w_full()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .flex_none()
                .size(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.primary.opacity(0.18))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.primary)
                .child(initial),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(header)
                .child(body),
        )
        .into_any_element()
}

impl Workbench {
    /// `/skill` suggestions shown while the message starts with a slash.
    fn skill_suggestions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let typed = self.chat_input.read(cx).value();
        let prefix = typed.strip_prefix('/')?;
        if prefix.contains(char::is_whitespace) {
            return None;
        }
        let account = self.selected?;
        let theme = cx.theme().clone();
        let matches: Vec<&skills::Skill> = self
            .library
            .iter()
            .filter(|s| s.name.starts_with(prefix) && self.skill_enabled(account, &s.name))
            .take(8)
            .collect();
        if matches.is_empty() {
            return None;
        }
        let mut row = div().flex().flex_wrap().items_center().gap_1p5().child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Skills:"),
        );
        for (i, s) in matches.into_iter().enumerate() {
            let name = s.name.clone();
            row = row.child(chip(
                ("slash", i),
                format!("/{}", s.name),
                false,
                &theme,
                cx.listener(move |this, _, window, cx| {
                    let text = format!("/{name} ");
                    this.chat_input.update(cx, |st, cx| {
                        st.set_value(text.clone(), window, cx);
                        st.focus(window, cx);
                    });
                    cx.notify();
                }),
            ));
        }
        Some(row.into_any_element())
    }
}
