use super::files::file_name;
use super::{FsKind, Screen, SidebarMode, Status, Workbench};
use crate::widgets::{self, dot, file_icon, glyph, icon_button, rail_button, section_label};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::ContextMenuExt;
use gpui_kit::component::Size;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::Path;

const RAIL_WIDTH: f32 = 52.;
const SIDEBAR_WIDTH: f32 = 256.;
const ROW_HEIGHT: f32 = 26.;

impl Workbench {
    /// The narrow icon strip on the far left: sidebar modes on top, pages below.
    pub(crate) fn view_rail(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let on_bench = self.screen == Screen::Workbench;
        let mode = |this: &Self, m: SidebarMode| on_bench && this.sidebar == m;
        let files = mode(self, SidebarMode::Files);
        let search = mode(self, SidebarMode::Search);
        let chats = mode(self, SidebarMode::Chats);
        let skills = self.screen == Screen::Skills;
        let accounts = self.screen == Screen::Accounts;
        let hosts = self.screen == Screen::Hosts;
        let settings = self.screen == Screen::Settings;
        let exts = self.screen == Screen::Extensions;

        div()
            .w(px(RAIL_WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .py_3()
            .bg(theme.title_bar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                div()
                    .mb_3()
                    .size(px(30.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_lg()
                    .child(img(crate::brand::logo()).size(px(28.))),
            )
            .child(rail_button(
                "rail-files",
                IconName::Files,
                "Explorer",
                files,
                &theme,
                cx.listener(|this, _, _w, cx| this.show_sidebar(SidebarMode::Files, cx)),
            ))
            .child(rail_button(
                "rail-search",
                IconName::Search,
                "Search",
                search,
                &theme,
                cx.listener(|this, _, _w, cx| this.show_sidebar(SidebarMode::Search, cx)),
            ))
            .child(rail_button(
                "rail-chats",
                IconName::MessageSquare,
                "Chats",
                chats,
                &theme,
                cx.listener(|this, _, _w, cx| this.show_sidebar(SidebarMode::Chats, cx)),
            ))
            .child(div().flex_1())
            .child(rail_button(
                "rail-hosts",
                IconName::Globe,
                "Remote hosts",
                hosts,
                &theme,
                cx.listener(|this, _, _w, cx| {
                    this.screen = if this.screen == Screen::Hosts {
                        Screen::Workbench
                    } else {
                        Screen::Hosts
                    };
                    cx.notify();
                }),
            ))
            .child(rail_button(
                "rail-skills",
                IconName::Wand,
                "Skills",
                skills,
                &theme,
                cx.listener(|this, _, window, cx| {
                    if this.screen == Screen::Skills {
                        this.screen = Screen::Workbench;
                        cx.notify();
                    } else {
                        this.open_skills(window, cx);
                    }
                }),
            ))
            .child(rail_button(
                "rail-extensions",
                IconName::Puzzle,
                "Extensions",
                exts,
                &theme,
                cx.listener(|this, _, _w, cx| {
                    this.screen = if this.screen == Screen::Extensions {
                        Screen::Workbench
                    } else {
                        Screen::Extensions
                    };
                    cx.notify();
                }),
            ))
            .child(rail_button(
                "rail-settings",
                IconName::Settings,
                "Settings",
                settings,
                &theme,
                cx.listener(|this, _, _w, cx| {
                    this.screen = if this.screen == Screen::Settings {
                        Screen::Workbench
                    } else {
                        Screen::Settings
                    };
                    cx.notify();
                }),
            ))
            .child(rail_button(
                "rail-accounts",
                IconName::CircleUser,
                "Accounts",
                accounts,
                &theme,
                cx.listener(|this, _, _w, cx| {
                    this.screen = if this.screen == Screen::Accounts {
                        Screen::Workbench
                    } else {
                        Screen::Accounts
                    };
                    cx.notify();
                }),
            ))
    }

    pub(crate) fn view_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let body = match self.sidebar {
            SidebarMode::Files => self.sidebar_files(window, cx).into_any_element(),
            SidebarMode::Chats => self.sidebar_chats(window, cx).into_any_element(),
            SidebarMode::Search => self.sidebar_search(cx).into_any_element(),
        };
        div()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(div().flex_1().min_h_0().child(body))
    }

    /// Heading row of a sidebar section with room for icon actions on the right.
    fn sidebar_header(
        &self,
        title: impl Into<SharedString>,
        actions: impl IntoElement,
        theme: &Theme,
    ) -> Div {
        div()
            .flex()
            .items_center()
            .h(px(40.))
            .flex_none()
            .pl_4()
            .pr_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(section_label(title, theme)),
            )
            .child(actions)
    }

    fn sidebar_chats(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let mut list = div()
            .id("chat-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_0p5()
            .px_2()
            .pb_2();
        if self.chats.is_empty() {
            list = list.child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("No conversations yet."),
            );
        }
        for chat in &self.chats {
            let id = chat.id;
            let selected = self.current == Some(id) && self.screen == Screen::Workbench;
            list = list.child(
                div()
                    .id(("chat", id as usize))
                    .group("chat-row")
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(32.))
                    .pl_2p5()
                    .pr_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .when(selected, |d| {
                        d.bg(theme.list_active).text_color(theme.foreground)
                    })
                    .when(!selected, |d| {
                        d.text_color(theme.muted_foreground)
                            .hover(|d| d.bg(theme.list_hover).text_color(theme.foreground))
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select_chat(id, window, cx)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(chat.title.clone()),
                    )
                    .child(
                        div()
                            .invisible()
                            .group_hover("chat-row", |s| s.visible())
                            .child(
                                icon_button(("del", id as usize), IconName::Trash, "Delete chat")
                                    .xsmall()
                                    .on_click(
                                        cx.listener(move |this, _, _w, cx| {
                                            this.delete_chat(id, cx)
                                        }),
                                    ),
                            ),
                    ),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                self.sidebar_header(
                    "Chats",
                    icon_button("new-chat", IconName::Plus, "New chat")
                        .on_click(cx.listener(|this, _, _w, cx| this.new_chat(cx))),
                    &theme,
                ),
            )
            .child(
                div()
                    .px_3()
                    .pb_2()
                    .child(Input::new(&self.search_input).prefix(glyph(IconName::Search, &theme))),
            )
            .child(list)
    }

    fn sidebar_files(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let Some(root) = self.workspace.clone() else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.sidebar_header("Explorer", div(), &theme))
                .child(
                    widgets::empty_state(
                        IconName::FolderOpen,
                        "No folder open",
                        "Open a project folder to browse and edit its files.",
                        &theme,
                    )
                    .child(
                        Button::new("open-folder-side")
                            .primary()
                            .small()
                            .icon(Icon::new(IconName::FolderOpen))
                            .label("Open folder")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
                            ),
                    ),
                )
                .into_any_element();
        };
        let mut rows = Vec::new();
        self.tree_rows(&root, 0, &mut rows, cx);
        let prompt = self.view_fs_prompt(cx);
        let actions = div()
            .flex()
            .items_center()
            .child(
                icon_button("t-newfile", IconName::FilePlus, "New file").on_click(
                    cx.listener(|this, _, window, cx| this.begin_fs(FsKind::NewFile, window, cx)),
                ),
            )
            .child(
                icon_button("t-newdir", IconName::FolderPlus, "New folder").on_click(
                    cx.listener(|this, _, window, cx| this.begin_fs(FsKind::NewFolder, window, cx)),
                ),
            )
            .child(
                icon_button("t-rename", IconName::Pencil, "Rename selected").on_click(
                    cx.listener(|this, _, window, cx| this.begin_fs(FsKind::Rename, window, cx)),
                ),
            )
            .child(
                icon_button(
                    "t-delete",
                    IconName::Trash,
                    if self.remote.is_some() {
                        "Delete selected on the server"
                    } else {
                        "Move selected to trash"
                    },
                )
                .on_click(
                    cx.listener(|this, _, window, cx| this.begin_fs(FsKind::Delete, window, cx)),
                ),
            );
        let full_path = match &self.remote {
            Some(r) => format!("{}:{}", r.label(), remote::posix_path(&root)),
            None => root.display().to_string(),
        };
        let nav = div()
            .flex()
            .flex_none()
            .items_center()
            .pl_4()
            .pr_2()
            .pb_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(full_path),
            )
            .child(
                icon_button("t-up", IconName::FolderUp, "Go up one folder")
                    .on_click(cx.listener(|this, _, window, cx| this.workspace_up(window, cx))),
            )
            .child(
                icon_button(
                    "t-root",
                    IconName::FolderOpen,
                    "Open selected folder as root",
                )
                .on_click(
                    cx.listener(|this, _, window, cx| this.open_selected_as_root(window, cx)),
                ),
            )
            .child(
                icon_button("t-refresh", IconName::RefreshCw, "Refresh")
                    .on_click(cx.listener(|this, _, window, cx| this.refresh_tree(window, cx))),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.sidebar_header(file_name(&root), actions, &theme))
            .child(nav)
            .children(self.remote_lost.then(|| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mx_3()
                    .mb_2()
                    .px_3()
                    .py_2()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.warning)
                    .child(
                        div()
                            .flex_1()
                            .text_xs()
                            .text_color(theme.warning)
                            .child("Connection lost."),
                    )
                    .child(
                        Button::new("reconnect")
                            .xsmall()
                            .primary()
                            .label("Reconnect")
                            .on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.reconnect_remote(window, cx)
                                }),
                            ),
                    )
            }))
            .children(prompt.map(|p| div().px_3().pb_2().child(p)))
            .child(
                div()
                    .id("file-tree")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .px_2()
                    .pb_2()
                    .children(rows)
                    // Right-click on empty space: the menu of the root folder.
                    .context_menu({
                        let target = self.menu_target(&root, true);
                        let me = cx.entity().downgrade();
                        move |menu, _w, _cx| super::context_menu::build_menu(menu, &target, &me)
                    }),
            )
            .into_any_element()
    }

    /// Appends the visible rows for `dir` (and expanded subfolders) to `out`.
    fn tree_rows(
        &self,
        dir: &Path,
        depth: usize,
        out: &mut Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) {
        let theme = cx.theme().clone();
        let Some(entries) = self.tree_entries(dir) else {
            return;
        };
        let active = self.tabs.get(self.active).map(|t| t.path.as_path());
        for e in entries {
            let is_active = active == Some(e.path.as_path());
            let is_selected = self.tree_selected.as_deref() == Some(e.path.as_path());
            let open = e.is_dir && self.expanded.contains(&e.path);
            let path = e.path.clone();
            let is_dir = e.is_dir;
            let menu_target = self.menu_target(&e.path, e.is_dir);
            let me = cx.entity().downgrade();
            let me_select = me.clone();
            let select_path = e.path.clone();
            let lead: AnyElement = if is_dir {
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .with_size(Size::XSmall)
                .text_color(theme.muted_foreground)
                .into_any_element()
            } else {
                div().w(px(12.)).into_any_element()
            };
            let kind = if is_dir {
                if open {
                    IconName::FolderOpen
                } else {
                    IconName::Folder
                }
            } else {
                file_icon(&e.name)
            };
            let kind_color = if is_dir {
                theme.primary.opacity(0.85)
            } else {
                theme.muted_foreground
            };
            out.push(
                div()
                    .id(SharedString::from(e.path.to_string_lossy().into_owned()))
                    .w_full()
                    .h(px(ROW_HEIGHT))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .pl(px(6. + depth as f32 * 14.))
                    .pr_2()
                    .rounded_md()
                    .text_sm()
                    .cursor_pointer()
                    .when(is_active, |d| {
                        d.bg(theme.list_active).text_color(theme.foreground)
                    })
                    .when(!is_active, |d| {
                        d.text_color(theme.sidebar_foreground)
                            .hover(|d| d.bg(theme.list_hover))
                    })
                    .when(is_selected && !is_active, |d| d.bg(theme.list_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.tree_selected = Some(path.clone());
                        if is_dir {
                            this.toggle_dir(path.clone(), window, cx);
                        } else {
                            this.open_file(path.clone(), window, cx);
                        }
                    }))
                    .child(lead)
                    .child(
                        Icon::new(kind)
                            .with_size(Size::Small)
                            .text_color(kind_color),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(e.name.clone()))
                    // Right-click selects the row, then the menu opens.
                    .capture_any_mouse_down(move |ev, _w, cx| {
                        if ev.button == MouseButton::Right {
                            let p = select_path.clone();
                            me_select
                                .update(cx, |this, cx| {
                                    this.tree_selected = Some(p);
                                    cx.notify();
                                })
                                .ok();
                        }
                    })
                    .context_menu(move |menu, _w, _cx| {
                        super::context_menu::build_menu(menu, &menu_target, &me)
                    })
                    .into_any_element(),
            );
            if open {
                self.tree_rows(&e.path, depth + 1, out, cx);
            }
        }
    }

    /// The window's own title bar (client-side decorations): app name and workspace on
    /// the left, the command palette in the middle, toggles on the right, and the
    /// window controls at the far end. Dragging and double-click maximize come from
    /// `TitleBar`.
    pub(crate) fn view_titlebar(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let title = self
            .workspace
            .as_deref()
            .map(file_name)
            .map(|n| match &self.remote {
                Some(r) => format!("{} · {n}", r.label()),
                None => n,
            })
            .unwrap_or_else(|| "No folder open".into());
        let terminal_on = self.show_terminal && self.terminal.is_some();
        let edits_color = if self.allow_edits {
            theme.success
        } else {
            theme.muted_foreground
        };
        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .pr_2()
                    .child(img(crate::brand::logo()).size(px(18.)))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::brand::APP_NAME),
                    ),
            )
            .child(
                Button::new("open-folder")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::FolderOpen))
                    .label(title)
                    .tooltip("Open folder")
                    .on_click(cx.listener(|this, _, window, cx| this.pick_folder(window, cx))),
            );
        let palette = div()
            .id("palette-trigger")
            .w(px(320.))
            .h(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.muted)
            .text_xs()
            .text_color(theme.muted_foreground)
            .cursor_pointer()
            .hover(|d| d.border_color(theme.input))
            // A press here is a click, never the start of a window drag.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(|this, _, window, cx| this.toggle_palette(window, cx)))
            .child(glyph(IconName::Search, &theme))
            .child(div().flex_1().child("Search or run a command"))
            .child(
                div()
                    .text_xs()
                    .px_1p5()
                    .rounded_sm()
                    .border_1()
                    .border_color(theme.border)
                    .child(if cfg!(target_os = "macos") {
                        "⌘⇧P"
                    } else {
                        "Ctrl+Shift+P"
                    }),
            );
        let right = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap_1()
            .children(self.remote.as_ref().map(|r| {
                Button::new("disconnect")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Unplug).text_color(theme.success))
                    .label(format!("Disconnect {}", r.label()))
                    .tooltip("Close the ssh connection and return to local files")
                    .on_click(cx.listener(|this, _, window, cx| this.disconnect_remote(window, cx)))
            }))
            .child(
                Button::new("allow-edits")
                    .ghost()
                    .small()
                    .label(if self.allow_edits {
                        "Agent edits on"
                    } else {
                        "Agent edits off"
                    })
                    .icon(Icon::new(IconName::Pencil).text_color(edits_color))
                    .tooltip("Let the agent edit files in the workspace")
                    .on_click(cx.listener(|this, _, _w, cx| {
                        this.toggle_edits(cx);
                    })),
            )
            .child(
                icon_button("toggle-terminal", IconName::SquareTerminal, "Terminal")
                    .selected(terminal_on)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_terminal(window, cx))),
            )
            .child(
                icon_button(
                    "toggle-chat",
                    if self.show_chat {
                        IconName::PanelRightClose
                    } else {
                        IconName::PanelRightOpen
                    },
                    "Toggle chat panel",
                )
                .selected(self.show_chat)
                .on_click(cx.listener(|this, _, _w, cx| {
                    this.show_chat = !this.show_chat;
                    cx.notify();
                })),
            );
        // The close button must honor the unsaved-changes guard (the default would
        // remove the window straight away).
        TitleBar::new()
            .on_close_window(cx.listener(|this, _, window, cx| {
                if this.should_close(cx) {
                    window.remove_window();
                }
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .gap_3()
                    .pr_2()
                    .child(left)
                    .child(palette)
                    .child(right),
            )
    }

    /// A thin bar along the bottom: account health on the left, file info on the right.
    pub(crate) fn view_statusbar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let radii = window_corner_radii(window, cx);
        let ready = self
            .accounts
            .iter()
            .filter(|r| r.status == Status::Ready)
            .count();
        let total = self.accounts.len();
        let health = if total == 0 || ready == 0 {
            theme.warning
        } else {
            theme.success
        };
        let now = crate::usage::now();
        let selected = self.selected.and_then(|id| {
            let name = &self
                .accounts
                .iter()
                .find(|r| r.account.id == id)?
                .account
                .name;
            let usage = self
                .status_label(id, now)
                .map(|e| e.label())
                .unwrap_or_default();
            Some(if usage.is_empty() {
                name.clone()
            } else {
                format!("{name}  ·  {usage}")
            })
        });
        let file = self.tabs.get(self.active).map(|t| {
            let rel = self
                .workspace
                .as_deref()
                .and_then(|w| t.path.strip_prefix(w).ok())
                .unwrap_or(&t.path)
                .display()
                .to_string();
            format!("{rel}  ·  {}", crate::workspace::language_name(&t.path))
        });
        let item = |id: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_1p5()
                .px_2()
                .h_full()
                .cursor_pointer()
                .hover(|d| d.bg(theme.list_hover).text_color(theme.foreground))
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(24.))
            .px_1()
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .bg(theme.title_bar)
            .border_t_1()
            .border_color(theme.sidebar_border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                item("status-accounts")
                    .on_click(cx.listener(|this, _, _w, cx| {
                        this.screen = Screen::Accounts;
                        cx.notify();
                    }))
                    .child(dot(health))
                    .child(format!("{ready}/{total} accounts ready")),
            )
            .children(selected.map(|s| div().px_2().truncate().child(s)))
            .children(match &self.update_status {
                crate::update::UpdateStatus::Available(r) => {
                    let url = r.url.clone();
                    Some(
                        item("status-update")
                            .on_click(cx.listener(move |_, _, _w, cx| cx.open_url(&url)))
                            .text_color(theme.primary)
                            .child(format!("Update available: {}", r.version)),
                    )
                }
                _ => None,
            })
            .child(div().flex_1())
            .children(file.map(|f| div().px_2().truncate().child(f)))
    }
}
