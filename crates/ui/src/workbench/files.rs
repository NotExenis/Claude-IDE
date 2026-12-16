//! Workspace, file tree, tabs and saving.
use super::{Screen, SidebarMode, Tab, Workbench};
use crate::bridge;
use crate::workspace::{self, Entry};
use gpui_kit::component::input::{EditorState, InputEvent, Position, TabSize};
use gpui_kit::*;
use std::path::{Path, PathBuf};

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Reads a text file locally or from the connected server, with its stamp (remote only).
async fn read_text(
    remote: Option<std::sync::Arc<remote::Session>>,
    path: &Path,
) -> Result<(String, Option<remote::FileStamp>), String> {
    match remote {
        Some(r) => {
            let (bytes, stamp) = r
                .read_file(&path.to_string_lossy(), workspace::max_file_bytes())
                .await
                .map_err(|e| e.to_string())?;
            let text =
                String::from_utf8(bytes).map_err(|_| "Not a UTF-8 text file.".to_string())?;
            Ok((text, Some(stamp)))
        }
        None => workspace::load_file(path).await.map(|t| (t, None)),
    }
}

impl Workbench {
    pub(crate) fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = self.remote.clone() {
            let start = self
                .workspace
                .as_ref()
                .map(|w| w.to_string_lossy().into_owned())
                .unwrap_or_else(|| "~".into());
            self.open_remote_dialog(session, start, window, cx);
            return;
        }
        self.pick_local_folder(window, cx);
    }

    pub(crate) fn pick_local_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(dir) = paths.into_iter().next() {
                    this.update_in(cx, |this, window, cx| this.set_workspace(dir, window, cx))
                        .ok();
                }
            }
        })
        .detach();
    }

    pub(crate) fn set_workspace(
        &mut self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.remote.is_some() {
            if !self.leave_workspace_ok(cx) {
                return;
            }
            self.tabs.clear();
            self.active = 0;
            self.remote = None;
            self.mount = None;
            self.remote_lost = false;
            let _ = self.db.set_setting("last_remote", "");
        }
        let _ = self.db.set_setting("workspace", &dir.to_string_lossy());
        self.tree.clear();
        self.expanded.clear();
        self.expanded.insert(dir.clone());
        self.workspace = Some(dir.clone());
        self.sidebar = SidebarMode::Files;
        self.load_dir(dir, window, cx);
        cx.notify();
    }

    /// Whether tabs may be dropped for a workspace switch (refuses with unsaved edits).
    fn leave_workspace_ok(&mut self, cx: &mut Context<Self>) -> bool {
        if self.tabs.iter().any(|t| t.dirty) {
            self.editor_notice =
                "Save or close the files with unsaved changes before switching folders.".into();
            cx.notify();
            return false;
        }
        true
    }

    /// Shows the Reconnect banner when an error says the connection is gone.
    pub(crate) fn flag_if_lost(&mut self, msg: &str) {
        if self.remote.is_some() && msg.contains("not connected (") {
            self.remote_lost = true;
        }
    }

    /// Opens `dir` on a remote host as the workspace.
    pub(crate) fn set_remote_workspace(
        &mut self,
        session: std::sync::Arc<remote::Session>,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_host = self
            .remote
            .as_ref()
            .is_some_and(|r| r.label() == session.label());
        if !same_host {
            if !self.leave_workspace_ok(cx) {
                return;
            }
            self.tabs.clear();
            self.active = 0;
            self.pending_close = None;
        }
        if self
            .mount
            .as_ref()
            .is_some_and(|m| m.remote_root != dir || m.label != session.label())
        {
            self.mount = None;
        }
        let _ = self.db.set_setting(
            "last_remote",
            &format!("{}\t{}", session.label(), dir.display()),
        );
        self.remote_lost = false;
        self.remote = Some(session);
        self.tree.clear();
        self.expanded.clear();
        self.expanded.insert(dir.clone());
        self.tree_selected = None;
        self.workspace = Some(dir.clone());
        self.sidebar = SidebarMode::Files;
        self.screen = Screen::Workbench;
        self.editor_notice.clear();
        self.load_dir(dir, window, cx);
        cx.notify();
    }

    /// Closes the ssh connection, drops the remote tabs and goes back to the last
    /// local folder. Refused while a tab has unsaved edits.
    pub(crate) fn disconnect_remote(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.remote.is_none() || !self.leave_workspace_ok(cx) {
            return;
        }
        let Some(session) = self.remote.take() else {
            return;
        };
        self.mount = None; // unmount before the connection goes away
        self.remote_lost = false;
        let _ = self.db.set_setting("last_remote", "");
        self.tabs.clear();
        self.active = 0;
        self.pending_close = None;
        self.overwrite_ok = None;
        self.tree_selected = None;
        self.ssh_status.clear();
        self.close_terminals_for_host(&session.label());
        let last_local = self
            .db
            .get_setting("workspace")
            .ok()
            .flatten()
            .map(PathBuf::from)
            .filter(|p| p.is_dir());
        match last_local {
            Some(dir) => self.set_workspace(dir, window, cx),
            None => {
                self.workspace = None;
                self.tree.clear();
                self.expanded.clear();
            }
        }
        let label = session.label();
        self.editor_notice = format!("Disconnected from {label}.");
        cx.spawn_in(window, async move |this, cx| {
            let res = bridge::run(async move { session.disconnect().await }).await;
            if let Ok(Err(e)) | Err(e) = res {
                this.update(cx, |this, cx| {
                    this.editor_notice = format!("Could not close the connection to {label}: {e}");
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    /// Makes `dir` the workspace root, local or on the connected server.
    pub(crate) fn open_dir_as_root(
        &mut self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.remote.clone() {
            Some(session) => self.set_remote_workspace(session, dir, window, cx),
            None => self.set_workspace(dir, window, cx),
        }
    }

    /// Goes one folder up from the workspace root.
    pub(crate) fn workspace_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self
            .workspace
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
        {
            Some(parent) => self.open_dir_as_root(parent, window, cx),
            None => {
                self.editor_notice = "Already at the top.".into();
                cx.notify();
            }
        }
    }

    /// Makes the folder selected in the tree the new root.
    pub(crate) fn open_selected_as_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.tree_selected.clone() {
            Some(p) if self.path_is_dir(&p) && self.workspace.as_ref() != Some(&p) => {
                self.open_dir_as_root(p, window, cx)
            }
            _ => {
                self.editor_notice = "Select a folder in the tree first.".into();
                cx.notify();
            }
        }
    }

    /// Re-reads the root and every expanded folder.
    pub(crate) fn refresh_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut dirs: Vec<PathBuf> = self.expanded.iter().cloned().collect();
        if let Some(w) = self.workspace.clone() {
            if !dirs.contains(&w) {
                dirs.push(w);
            }
        }
        for d in dirs {
            self.load_dir(d, window, cx);
        }
    }

    /// Whether a tree path is a folder (looked up in the listing for remote paths).
    pub(crate) fn path_is_dir(&self, p: &Path) -> bool {
        if self.remote.is_none() {
            return p.is_dir();
        }
        p.parent()
            .and_then(|d| self.tree.get(d))
            .is_some_and(|es| es.iter().any(|e| e.path == p && e.is_dir))
            || self.workspace.as_deref() == Some(p)
    }

    pub(crate) fn load_dir(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let remote = self.remote.clone();
        cx.spawn_in(window, async move |this, cx| {
            let d = dir.clone();
            let res = bridge::run(async move {
                if let Some(r) = remote {
                    return r
                        .list_dir(&d.to_string_lossy())
                        .await
                        .map(|list| {
                            workspace::finish_entries(
                                list.into_iter()
                                    .map(|e| Entry {
                                        path: d.join(&e.name),
                                        name: e.name,
                                        is_dir: e.is_dir,
                                    })
                                    .collect(),
                            )
                        })
                        .map_err(|e| e.to_string());
                }
                tokio::task::spawn_blocking(move || workspace::read_dir(&d))
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()))
            })
            .await
            .and_then(|r| r);
            this.update(cx, |this, cx| {
                match res {
                    Ok(entries) => {
                        this.tree.insert(dir, entries);
                        this.remote_lost = false;
                    }
                    Err(e) => {
                        this.flag_if_lost(&e);
                        this.editor_notice = format!("Could not read folder: {e}");
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn toggle_dir(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.expanded.remove(&dir) {
            self.expanded.insert(dir.clone());
            // Reload on every expand so the tree reflects changes on disk.
            self.load_dir(dir, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn tree_entries(&self, dir: &Path) -> Option<&Vec<Entry>> {
        self.tree.get(dir)
    }

    pub(crate) fn open_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.open_file_at(path, None, window, cx);
    }

    /// Opens (or focuses) a file, optionally placing the cursor on a 0-based line.
    pub(crate) fn open_file_at(
        &mut self,
        path: PathBuf,
        line: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(i) = self.tabs.iter().position(|t| t.path == path) {
            self.activate_tab(i, cx);
            if let Some(line) = line {
                self.jump_to(i, line, window, cx);
            }
            return;
        }
        self.pending_jump = line.map(|l| (path.clone(), l));
        self.editor_notice.clear();
        let remote = self.remote.clone();
        cx.spawn_in(window, async move |this, cx| {
            let p = path.clone();
            let res = bridge::run(async move { read_text(remote, &p).await })
                .await
                .and_then(|r| r);
            this.update_in(cx, |this, window, cx| match res {
                Ok((text, stamp)) => this.add_tab(path, text, stamp, window, cx),
                Err(e) => {
                    this.flag_if_lost(&e);
                    this.editor_notice = format!("{}: {e}", file_name(&path));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn add_tab(
        &mut self,
        path: PathBuf,
        text: String,
        stamp: Option<remote::FileStamp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.iter().any(|t| t.path == path) {
            return;
        }
        let lang = workspace::language_name(&path);
        let editor = cx.new(|cx| EditorState::new(window, cx).language(lang).searchable(true));
        editor.update(cx, |s, cx| s.set_value(text, window, cx));
        self.configure_editor(&editor, window, cx);
        self.install_completions(&editor, &path, cx);
        let id = editor.entity_id();
        // `set_value` emits no Change, so only real edits mark the tab dirty.
        let sub =
            cx.subscribe_in(
                &editor,
                window,
                move |this, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let mut pending: Option<(PathBuf, u64)> = None;
                        if let Some(t) = this.tabs.iter_mut().find(|t| t.editor.entity_id() == id) {
                            t.edit_gen += 1;
                            pending = Some((t.path.clone(), t.edit_gen));
                            if !t.dirty {
                                t.dirty = true;
                                cx.notify();
                            }
                        }
                        // "Instant" waits a beat so it does not save on every keystroke (longer over ssh).
                        let delay =
                            match this.settings.text("auto_save").as_str() {
                                "instant" => Some(std::time::Duration::from_millis(
                                    if this.remote.is_some() { 1500 } else { 400 },
                                )),
                                "delay" => Some(std::time::Duration::from_secs(
                                    this.settings.int("auto_save_seconds") as u64,
                                )),
                                _ => None,
                            };
                        if let (Some((path, gen)), Some(delay)) = (pending, delay) {
                            this.schedule_auto_save(path, gen, delay, window, cx);
                        }
                    }
                },
            );
        self.tabs.push(Tab {
            path,
            editor,
            dirty: false,
            edit_gen: 0,
            saving: false,
            stamp,
            _sub: sub,
        });
        self.active = self.tabs.len() - 1;
        if let Some((p, line)) = self.pending_jump.take() {
            if self.tabs[self.active].path == p {
                self.jump_to(self.active, line, window, cx);
            }
        }
        cx.notify();
    }

    fn jump_to(&mut self, tab: usize, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.tabs.get(tab) {
            let editor = t.editor.clone();
            editor.update(cx, |s, cx| {
                s.set_cursor_position(Position::new(line as u32, 0), window, cx)
            });
            editor.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    pub(crate) fn activate_tab(&mut self, i: usize, cx: &mut Context<Self>) {
        if i < self.tabs.len() {
            self.active = i;
            self.pending_close = None;
            cx.notify();
        }
    }

    pub(crate) fn close_tab(&mut self, i: usize, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(i) else { return };
        if tab.dirty && self.pending_close.as_ref() != Some(&tab.path) {
            self.pending_close = Some(tab.path.clone());
            self.editor_notice = format!(
                "“{}” has unsaved changes. Save with Ctrl+S, or close again to discard.",
                file_name(&tab.path)
            );
            cx.notify();
            return;
        }
        self.pending_close = None;
        self.editor_notice.clear();
        self.tabs.remove(i);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len().saturating_sub(1);
        }
        cx.notify();
    }

    pub(crate) fn save_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_tab(self.active, false, window, cx);
    }

    /// Applies the editor settings to one editor (also used when they change).
    pub(crate) fn configure_editor(
        &self,
        editor: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = &self.settings;
        let tab = TabSize {
            tab_size: s.int("tab_size") as usize,
            hard_tabs: !s.bool("insert_spaces"),
        };
        let (wrap, numbers, guides) = (
            s.bool("soft_wrap"),
            s.bool("line_numbers"),
            s.bool("indent_guides"),
        );
        let (whitespace, folding, close, smart) = (
            s.bool("show_whitespace"),
            s.bool("code_folding"),
            s.bool("auto_close_brackets"),
            s.bool("smart_indent"),
        );
        editor.update(cx, |e, cx| {
            e.set_soft_wrap(wrap, window, cx);
            e.set_line_number(numbers, window, cx);
            e.set_tab_size(tab, cx);
            e.set_indent_guides(guides, window, cx);
            e.set_show_whitespaces(whitespace, window, cx);
            e.set_folding(folding, window, cx);
            e.set_auto_close(close, window, cx);
            e.set_smart_indent(smart, window, cx);
        });
    }

    /// Saves the tab `delay` after its last edit, if it has not changed since (`gen`).
    /// If an earlier save is still running it tries again shortly.
    fn schedule_auto_save(
        &mut self,
        path: PathBuf,
        gen: u64,
        delay: std::time::Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update_in(cx, |this, window, cx| {
                let Some(i) = this
                    .tabs
                    .iter()
                    .position(|t| t.path == path && t.edit_gen == gen && t.dirty)
                else {
                    return;
                };
                if this.tabs[i].saving {
                    this.schedule_auto_save(
                        path.clone(),
                        gen,
                        std::time::Duration::from_millis(300),
                        window,
                        cx,
                    );
                } else {
                    this.save_tab(i, true, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Saves one tab. `auto` marks an automatic save: it writes the text as typed (no
    /// whitespace cleanup under your cursor) and never overwrites a file that changed on the
    /// server; only an explicit save can do that.
    pub(crate) fn save_tab(
        &mut self,
        index: usize,
        auto: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        if tab.saving {
            return;
        }
        let (path, editor, saved_gen) = (tab.path.clone(), tab.editor.clone(), tab.edit_gen);
        let original = editor.read(cx).value().to_string();
        let text = if auto {
            original.clone()
        } else {
            workspace::prepare_for_save(
                &original,
                self.settings.bool("trim_trailing_whitespace"),
                self.settings.bool("final_newline"),
            )
        };
        self.tabs[index].saving = true;
        if text != original {
            // Show what is saved, keeping the cursor where it was.
            let shown = text.clone();
            editor.update(cx, |e, cx| {
                let pos = e.cursor_position();
                e.set_value(shown, window, cx);
                e.set_cursor_position(pos, window, cx);
            });
        }
        let remote = self.remote.clone();
        // After a conflict the user saves again to overwrite: drop the stamp check.
        let stamp = if !auto && self.overwrite_ok.as_ref() == Some(&path) {
            None
        } else {
            self.tabs.get(index).and_then(|t| t.stamp.clone())
        };
        cx.spawn_in(window, async move |this, cx| {
            let p = path.clone();
            let res = bridge::run(async move {
                match remote {
                    Some(r) => r
                        .write_file(&p.to_string_lossy(), text.as_bytes(), stamp.as_ref())
                        .await
                        .map(Some)
                        .map_err(|e| (e == remote::RemoteError::Conflict, e.to_string())),
                    None => workspace::save_file(&p, &text)
                        .await
                        .map(|_| None)
                        .map_err(|e| (false, e.to_string())),
                }
            })
            .await
            .map_err(|e| (false, e))
            .and_then(|r| r);
            this.update(cx, |this, cx| {
                if let Some(t) = this.tabs.iter_mut().find(|t| t.path == path) {
                    t.saving = false;
                }
                match res {
                    Ok(new_stamp) => {
                        if let Some(t) = this.tabs.iter_mut().find(|t| t.path == path) {
                            // Edits typed while the save ran are not saved yet: stay dirty.
                            if t.edit_gen == saved_gen {
                                t.dirty = false;
                            }
                            if new_stamp.is_some() {
                                t.stamp = new_stamp;
                            }
                        }
                        this.overwrite_ok = None;
                        this.editor_notice.clear();
                        this.quit_armed = false;
                    }
                    Err((true, _)) => {
                        // Only an explicit save may overwrite: arm it for the next Ctrl+S.
                        this.overwrite_ok = Some(path.clone());
                        this.editor_notice = format!(
                            "“{}” changed on the server since you opened it. Press Ctrl+S to overwrite it.",
                            file_name(&path)
                        );
                    }
                    Err((false, e)) => {
                        this.flag_if_lost(&e);
                        this.editor_notice = format!("Could not save {}: {e}", file_name(&path))
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// After the agent (or a revert) changed `path` on disk: reload its tab if it is
    /// clean, warn if it has unsaved edits, and refresh the folder listing.
    pub(crate) fn refresh_after_disk_change(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.tabs.iter().find(|t| t.path == path) {
            if tab.dirty {
                self.editor_notice = format!(
                    "The agent changed “{}”, which has unsaved edits here. Saving will overwrite its change.",
                    file_name(path)
                );
            } else {
                let p = path.to_path_buf();
                let remote = self.remote.clone();
                cx.spawn_in(window, async move |this, cx| {
                    let q = p.clone();
                    let res = bridge::run(async move { read_text(remote, &q).await })
                        .await
                        .and_then(|r| r);
                    this.update_in(cx, |this, window, cx| {
                        let Some(i) = this.tabs.iter().position(|t| t.path == p) else {
                            return;
                        };
                        match res {
                            Ok((text, stamp)) => {
                                let ed = this.tabs[i].editor.clone();
                                ed.update(cx, |s, cx| s.set_value(text, window, cx));
                                this.tabs[i].dirty = false;
                                this.tabs[i].stamp = stamp;
                            }
                            Err(_) => {
                                // The file no longer exists (e.g. a created file was reverted).
                                this.tabs[i].dirty = false;
                                this.close_tab(i, window, cx);
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
        if let Some(dir) = path.parent().filter(|d| self.expanded.contains(*d)) {
            self.load_dir(dir.to_path_buf(), window, cx);
        }
        cx.notify();
    }
}

impl Workbench {
    pub(crate) fn toggle_edits(&mut self, cx: &mut Context<Self>) {
        self.allow_edits = !self.allow_edits;
        let v = if self.allow_edits { "on" } else { "off" };
        self.settings.set(&self.db, "allow_edits", v);
        cx.notify();
    }

    pub(crate) fn show_sidebar(&mut self, mode: SidebarMode, cx: &mut Context<Self>) {
        self.sidebar = mode;
        self.screen = Screen::Workbench;
        cx.notify();
    }

    /// Called when the window is asked to close. With unsaved edits the first
    /// request is refused with a warning; asking again discards them.
    pub(crate) fn should_close(&mut self, cx: &mut Context<Self>) -> bool {
        let dirty: Vec<String> = self
            .tabs
            .iter()
            .filter(|t| t.dirty)
            .map(|t| file_name(&t.path))
            .collect();
        if dirty.is_empty() || self.quit_armed {
            self.mount = None; // unmount any sshfs mount before the window closes
            if let Some(r) = &self.remote {
                r.disconnect_blocking();
            }
            return true;
        }
        self.quit_armed = true;
        self.editor_notice = format!(
            "Unsaved changes in {}. Save with Ctrl+S, or close the window again to discard them.",
            dirty.join(", ")
        );
        cx.notify();
        false
    }
}
