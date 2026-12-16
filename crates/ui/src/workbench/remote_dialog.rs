//! "Open folder" for remote workspaces: type a path or click through the server's folders.
use super::*;
use crate::bridge;
use crate::widgets;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;

impl Workbench {
    /// Opens the dialog for `session`, starting at `start` (`~` allowed).
    pub(crate) fn open_remote_dialog(
        &mut self,
        session: std::sync::Arc<remote::Session>,
        start: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rf_session = Some(session);
        self.rf_open = true;
        self.rf_selected = None;
        self.rf_dirs.clear();
        self.rf_dir.clear();
        self.rf_error.clear();
        self.rf_input.update(cx, |s, cx| {
            s.set_value(start.clone(), window, cx);
            s.focus(window, cx);
        });
        self.rf_list(start, window, cx);
        cx.notify();
    }

    /// Closes the dialog. A connection made just for it (not the open workspace's) is closed too.
    pub(crate) fn close_remote_dialog(&mut self, cx: &mut Context<Self>) {
        if !self.rf_open {
            return;
        }
        self.rf_open = false;
        if let Some(session) = self.rf_session.take() {
            let in_use = self
                .remote
                .as_ref()
                .is_some_and(|r| r.label() == session.label());
            if !in_use {
                self.ssh_status.clear();
                cx.spawn(async move |_this, _cx| {
                    let _ = bridge::run(async move { session.disconnect().await }).await;
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// Lists the folder typed in the path box.
    pub(crate) fn rf_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.rf_input.read(cx).value().trim().to_string();
        if !path.is_empty() {
            self.rf_list(path, window, cx);
        }
    }

    /// Resolves `path` on the server and shows its sub-folders.
    fn rf_list(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.rf_session.clone() else {
            return;
        };
        self.rf_loading = true;
        self.rf_error.clear();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let res = bridge::run(async move {
                let dir = session
                    .resolve_dir(&path)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut dirs: Vec<String> = session
                    .list_dir(&dir)
                    .await
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .filter(|e| e.is_dir)
                    .map(|e| e.name)
                    .collect();
                dirs.sort_by_key(|n| n.to_lowercase());
                Ok::<_, String>((dir, dirs))
            })
            .await
            .and_then(|r| r);
            this.update_in(cx, |this, window, cx| {
                this.rf_loading = false;
                match res {
                    Ok((dir, dirs)) => {
                        this.rf_dir = dir.clone();
                        this.rf_dirs = dirs;
                        this.rf_selected = None;
                        this.rf_input
                            .update(cx, |s, cx| s.set_value(dir, window, cx));
                    }
                    Err(e) => this.rf_error = e,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn rf_open_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), false) = (self.rf_session.take(), self.rf_dir.is_empty()) else {
            return;
        };
        let dir = match &self.rf_selected {
            Some(name) => std::path::Path::new(&self.rf_dir).join(name),
            None => std::path::PathBuf::from(self.rf_dir.clone()),
        };
        self.rf_open = false;
        let _ = self.db.set_setting(
            &format!("remote_dir:{}", session.label()),
            &dir.to_string_lossy(),
        );
        self.set_remote_workspace(session, dir, window, cx);
    }

    pub(crate) fn view_remote_dialog(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.rf_open {
            return None;
        }
        let theme = cx.theme().clone();
        let host = self
            .rf_session
            .as_ref()
            .map(|r| r.label())
            .unwrap_or_default();
        let row = |id: (&'static str, usize), icon: IconName, label: String| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1p5()
                .rounded_md()
                .cursor_pointer()
                .hover(|d| d.bg(theme.list_hover))
                .child(widgets::glyph(icon, &theme))
                .child(div().flex_1().truncate().text_sm().child(label))
        };
        let mut list = div()
            .id("rf-list")
            .flex()
            .flex_col()
            .max_h(px(320.))
            .overflow_y_scroll()
            .p_1()
            .child(
                row(("rf-up", 0), IconName::ArrowUp, "..".into()).on_click(cx.listener(
                    |this, _, window, cx| {
                        let up = std::path::Path::new(&this.rf_dir)
                            .parent()
                            .map(|p| p.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "/".into());
                        this.rf_list(up, window, cx);
                    },
                )),
            );
        if self.rf_loading {
            list = list.child(
                div()
                    .p_2()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Loading…"),
            );
        }
        for (i, name) in self.rf_dirs.iter().enumerate() {
            let child = std::path::Path::new(&self.rf_dir)
                .join(name)
                .to_string_lossy()
                .into_owned();
            list = list.child(row(("rf-dir", i), IconName::Folder, name.clone()).on_click(
                cx.listener(move |this, _, window, cx| this.rf_list(child.clone(), window, cx)),
            ));
        }
        let me = cx.entity().downgrade();
        let mut card = div()
            .w(px(560.))
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_, _w, cx| cx.stop_propagation())
            .child(
                div()
                    .px_3()
                    .pt_3()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "Open a folder on {host}. Click selects, double-click goes inside."
                    )),
            )
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(Input::new(&self.rf_input)),
            )
            .child(list);
        if !self.rf_error.is_empty() {
            card = card.child(
                div()
                    .p_2()
                    .child(widgets::banner(self.rf_error.clone(), theme.danger)),
            );
        }
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    Button::new("rf-open")
                        .primary()
                        .small()
                        .label(match &self.rf_selected {
                            Some(n) => format!("Open “{n}”"),
                            None => "Open this folder".to_string(),
                        })
                        .disabled(self.rf_dir.is_empty())
                        .on_click(cx.listener(|this, _, window, cx| this.rf_open_here(window, cx))),
                )
                .child(
                    Button::new("rf-local")
                        .small()
                        .label("Open a local folder instead")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_remote_dialog(cx);
                            this.pick_local_folder(window, cx);
                        })),
                )
                .child(
                    Button::new("rf-cancel")
                        .small()
                        .label("Cancel")
                        .on_click(cx.listener(|this, _, _w, cx| this.close_remote_dialog(cx))),
                ),
        );
        Some(
            div()
                .id("rf-overlay")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(90.))
                .bg(theme.overlay)
                .on_mouse_down(MouseButton::Left, move |_, _w, cx| {
                    me.update(cx, |this, cx| this.close_remote_dialog(cx)).ok();
                })
                .child(card)
                .into_any_element(),
        )
    }
}
