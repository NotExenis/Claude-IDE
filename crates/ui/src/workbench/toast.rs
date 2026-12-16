//! Pop-ups in the bottom right corner for notices and errors. They close with the X, and
//! on their own after a while.
use super::Workbench;
use crate::widgets::icon_button;
use gpui_kit::assets::IconName;
use gpui_kit::component::*;
use gpui_kit::*;
use std::time::{Duration, Instant};

/// How long a notice stays before it goes away on its own.
const LIFETIME: Duration = Duration::from_secs(12);

/// Which message field a toast shows (clearing the toast clears that field).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ToastKind {
    Chat,
    Editor,
    Settings,
    Skills,
    Extensions,
    Hosts,
    Info,
}

const KINDS: [ToastKind; 7] = [
    ToastKind::Chat,
    ToastKind::Editor,
    ToastKind::Settings,
    ToastKind::Skills,
    ToastKind::Extensions,
    ToastKind::Hosts,
    ToastKind::Info,
];

impl Workbench {
    fn toast_field(&mut self, kind: ToastKind) -> &mut String {
        match kind {
            ToastKind::Chat => &mut self.notice,
            ToastKind::Editor => &mut self.editor_notice,
            ToastKind::Settings => &mut self.settings_notice,
            ToastKind::Skills => &mut self.skills_notice,
            ToastKind::Extensions => &mut self.ext_notice,
            ToastKind::Hosts => &mut self.hosts_notice,
            ToastKind::Info => &mut self.info_notice,
        }
    }

    /// The messages to show now. "Connecting…" progress stays inline on the hosts page.
    fn toast_messages(&mut self) -> Vec<(ToastKind, String)> {
        KINDS
            .into_iter()
            .filter_map(|k| {
                let m = self.toast_field(k).clone();
                (!m.is_empty() && !(k == ToastKind::Hosts && m.starts_with("Connecting")))
                    .then_some((k, m))
            })
            .collect()
    }

    pub(crate) fn dismiss_toast(&mut self, kind: ToastKind, cx: &mut Context<Self>) {
        self.toast_field(kind).clear();
        self.toast_since.retain(|(k, _, _)| *k != kind);
        cx.notify();
    }

    /// Starts the clock on new messages and clears the ones that have been up long enough.
    pub(crate) fn expire_toasts(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let current = self.toast_messages();
        self.toast_since
            .retain(|(k, m, _)| current.iter().any(|(ck, cm)| ck == k && cm == m));
        for (k, m) in current {
            if !self
                .toast_since
                .iter()
                .any(|(sk, sm, _)| *sk == k && *sm == m)
            {
                self.toast_since.push((k, m, now));
            }
        }
        let expired: Vec<ToastKind> = self
            .toast_since
            .iter()
            .filter(|(_, _, t)| now.duration_since(*t) >= LIFETIME)
            .map(|(k, _, _)| *k)
            .collect();
        for k in expired {
            self.dismiss_toast(k, cx);
        }
    }

    pub(crate) fn view_toasts(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let messages = self.toast_messages();
        if messages.is_empty() {
            return None;
        }
        let theme = cx.theme().clone();
        let mut stack = div()
            .absolute()
            .bottom(px(40.))
            .right(px(16.))
            .w(px(380.))
            .flex()
            .flex_col()
            .gap_2();
        for (i, (kind, text)) in messages.into_iter().enumerate() {
            let color = match kind {
                ToastKind::Extensions | ToastKind::Info => theme.info,
                ToastKind::Skills => theme.warning,
                _ => theme.danger,
            };
            stack = stack.child(
                div().rounded_lg().bg(theme.popover).shadow_lg().child(
                    div()
                        .flex()
                        .items_start()
                        .gap_2()
                        .pl_3()
                        .pr_1()
                        .py_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(color.opacity(0.45))
                        .bg(color.opacity(0.1))
                        .text_sm()
                        .text_color(color)
                        .child(div().flex_1().min_w_0().child(text))
                        .child(
                            icon_button(("toast-x", i), IconName::X, "Dismiss").on_click(
                                cx.listener(move |this, _, _, cx| this.dismiss_toast(kind, cx)),
                            ),
                        ),
                ),
            );
        }
        Some(stack.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn lifetime_is_long_enough_to_read() {
        assert!(LIFETIME >= Duration::from_secs(8));
    }
}
