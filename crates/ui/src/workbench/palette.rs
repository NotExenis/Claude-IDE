//! The command palette (Ctrl+Shift+P): every action in one searchable list.
use super::*;
use gpui_kit::component::command::{Command, CommandItem, CommandState};

fn item(label: &str, keywords: &[&str], action: impl Action) -> CommandItem {
    CommandItem::new()
        .label(label.to_string())
        .keywords(keywords.iter().map(|k| k.to_string()))
        .action(action.boxed_clone())
}

impl Workbench {
    pub(crate) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(cx);
            return;
        }
        let state = cx.new(|cx| CommandState::new(window, cx));
        state.update(cx, |s, cx| s.focus(window, cx));
        self.palette = Some(state);
        cx.notify();
    }

    pub(crate) fn close_palette(&mut self, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            cx.notify();
        }
    }

    pub(crate) fn view_palette(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = self.palette.clone()?;
        let theme = cx.theme().clone();
        let me = cx.entity().downgrade();
        let me2 = me.clone();
        let commands = vec![
            item("Open folder…", &["workspace", "project"], OpenFolder),
            item("Save file", &["write"], Save),
            item("Close tab", &["editor"], CloseTab),
            item("New file", &["create"], NewFile),
            item("New folder", &["create", "directory"], NewFolder),
            item("Rename selected", &["file", "folder"], RenameEntry),
            item(
                "Delete selected (move to trash)",
                &["remove", "file"],
                DeleteEntry,
            ),
            item("Find in files", &["search", "grep"], FindInFiles),
            item("New chat", &["conversation"], NewChatAction),
            item("Show chat list", &["conversations", "history"], ShowChats),
            item("Show file tree", &["explorer", "files"], ShowFiles),
            item("Toggle chat panel", &["hide", "show"], ToggleChatPane),
            item("Toggle agent edits", &["permission", "ai"], ToggleEdits),
            item("Accounts", &["login", "sign in", "claude"], ShowAccounts),
            item(
                "Remote hosts (SSH)",
                &["ssh", "server", "connect"],
                ShowHosts,
            ),
            item(
                "Disconnect from server",
                &["ssh", "close", "remote", "local"],
                DisconnectRemote,
            ),
            item(
                "Settings",
                &["preferences", "options", "config"],
                ShowSettings,
            ),
            item("Skills", &["library", "slash", "language"], ShowSkills),
            item(
                "Toggle terminal",
                &["shell", "console", "bash"],
                ToggleTerminal,
            ),
            item("New terminal shell", &["restart", "shell"], NewTerminal),
        ];
        let close = move |_: &mut Window, cx: &mut App| {
            me.update(cx, |this, cx| this.close_palette(cx)).ok();
        };
        let close_confirm =
            move |_: gpui_kit::component::IndexPath, _: &mut Window, cx: &mut App| {
                me2.update(cx, |this, cx| this.close_palette(cx)).ok();
            };
        let me3 = cx.entity().downgrade();
        Some(
            div()
                .id("palette-overlay")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(90.))
                .bg(theme.overlay)
                .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                    me3.update(cx, |this, cx| this.close_palette(cx)).ok();
                })
                .child(
                    div()
                        .w(px(580.))
                        .max_h(px(420.))
                        .rounded_xl()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.popover)
                        .overflow_hidden()
                        .on_mouse_down(MouseButton::Left, |_, _w, cx| cx.stop_propagation())
                        .child(
                            Command::new(&state)
                                .items(commands)
                                .placeholder("Type a command…")
                                .max_h(px(360.))
                                .on_confirm(close_confirm)
                                .on_cancel(close),
                        ),
                )
                .into_any_element(),
        )
    }
}
