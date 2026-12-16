//! The root view: all application state, and the top-level layout.
use crate::usage;
use crate::workspace::Entry;
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel, v_resizable};
use gpui_kit::component::*;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use store::{Account, Chat, Db, Message as ChatMessage, UsageRecord};

mod accounts;
mod chat;
mod chat_view;
mod context_menu;
mod editor_view;
mod ext_page;
mod files;
mod fs_ops;
mod hosts;
mod models;
mod palette;
mod remote_ai;
mod remote_dialog;
mod search;
mod settings_view;
mod sidebar_view;
mod skills;
mod terminal_view;

actions!(
    workbench,
    [
        Save,
        OpenFolder,
        CloseTab,
        TogglePalette,
        NewChatAction,
        ToggleChatPane,
        ToggleEdits,
        ShowAccounts,
        ShowSkills,
        ShowHosts,
        ShowSettings,
        ShowExtensions,
        PickExtCommand,
        DisconnectRemote,
        ToggleTerminal,
        NewTerminal,
        ShowFiles,
        ShowChats,
        FindInFiles,
        NewFile,
        NewFolder,
        RenameEntry,
        DeleteEntry,
    ]
);

/// The platform's main shortcut modifier, chosen at compile time: Cmd on macOS, Ctrl elsewhere.
/// (`KeyBinding::new` takes a `&'static str` and does not know `secondary-`.)
macro_rules! sc {
    ($k:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $k)
        } else {
            concat!("ctrl-", $k)
        }
    };
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(sc!("s"), Save, Some("Workbench")),
        KeyBinding::new("f2", RenameEntry, Some("Workbench")),
        KeyBinding::new(sc!("o"), OpenFolder, Some("Workbench")),
        KeyBinding::new(sc!("w"), CloseTab, Some("Workbench")),
        KeyBinding::new(sc!("shift-p"), TogglePalette, Some("Workbench")),
        KeyBinding::new(sc!("shift-f"), FindInFiles, Some("Workbench")),
        KeyBinding::new(sc!("`"), ToggleTerminal, Some("Workbench")),
        // Inside the terminal these keys belong to the shell, not to the app.
        KeyBinding::new("ctrl-w", NoAction, Some("Terminal")),
        KeyBinding::new("ctrl-s", NoAction, Some("Terminal")),
        KeyBinding::new("ctrl-o", NoAction, Some("Terminal")),
        KeyBinding::new("ctrl-shift-f", NoAction, Some("Terminal")),
        KeyBinding::new("tab", NoAction, Some("Terminal")),
        KeyBinding::new("shift-tab", NoAction, Some("Terminal")),
    ]);
}

#[derive(Clone, Copy, PartialEq)]
pub enum Screen {
    Workbench,
    Accounts,
    Skills,
    Hosts,
    Settings,
    Extensions,
}

#[derive(Clone, Copy, PartialEq)]
pub enum SidebarMode {
    Files,
    Chats,
    Search,
}

#[derive(Clone, PartialEq)]
pub enum Status {
    Checking,
    Ready,
    SignedOut,
}

/// A pending file operation in the tree, shown as a small inline prompt.
#[derive(Clone)]
pub enum FsPrompt {
    NewFile { dir: PathBuf },
    NewFolder { dir: PathBuf },
    Rename { path: PathBuf },
    Delete { path: PathBuf },
}

pub struct AccountRow {
    pub account: Account,
    pub status: Status,
    pub usage: Option<UsageRecord>,
}

/// A tool call shown as a card while the turn streams.
pub struct ToolCard {
    pub id: String,
    pub summary: String,
    /// `None` while running, then whether it succeeded.
    pub ok: Option<bool>,
}

/// A file the agent changed during the latest turn, merged across its edits.
pub struct ChangeRow {
    pub path: PathBuf,
    /// Content before the first change; `None` if the agent created the file.
    pub original: Option<String>,
    pub diff: Vec<String>,
    pub show_diff: bool,
    pub reverted: bool,
}

/// An open file.
pub struct Tab {
    pub path: PathBuf,
    pub editor: Entity<gpui_kit::component::input::EditorState>,
    pub dirty: bool,
    /// Counts edits, so a delayed auto-save can tell whether the tab changed meanwhile.
    pub edit_gen: u64,
    /// A save of this tab is in flight (a second one must wait for it).
    pub saving: bool,
    /// Remote files: size+mtime when opened or last saved, to detect outside changes.
    pub stamp: Option<remote::FileStamp>,
    pub _sub: Subscription,
}

/// The turn currently streaming. Dropping it cancels the CLI process.
pub struct ActiveRun {
    pub chat_id: i64,
    pub account: Account,
    pub buf: String,
    pub session_id: Option<String>,
    /// Working directory the CLI session ran in (sessions are tied to it).
    pub cwd: PathBuf,
    pub tools: Vec<ToolCard>,
    pub _task: Task<()>,
}

pub struct Workbench {
    pub(crate) db: Db,
    pub(crate) root: PathBuf,
    pub(crate) screen: Screen,
    pub(crate) sidebar: SidebarMode,
    pub(crate) show_chat: bool,
    pub(crate) layout: Entity<gpui_kit::component::resizable::ResizableState>,
    // accounts
    pub(crate) accounts: Vec<AccountRow>,
    pub(crate) name_input: Entity<InputState>,
    pub(crate) busy_login: Option<String>,
    // chat
    pub(crate) chats: Vec<Chat>,
    pub(crate) current: Option<i64>,
    pub(crate) messages: Vec<ChatMessage>,
    pub(crate) chat_input: Entity<TextareaState>,
    pub(crate) search_input: Entity<InputState>,
    pub(crate) selected: Option<i64>,
    pub(crate) run: Option<ActiveRun>,
    pub(crate) notice: String,
    pub(crate) chat_scroll: ScrollHandle,
    pub(crate) allow_edits: bool,
    /// Changes from the latest agent turn, and the chat they belong to.
    pub(crate) changes: Vec<ChangeRow>,
    pub(crate) changes_chat: Option<i64>,
    // workspace and editor
    pub(crate) workspace: Option<PathBuf>,
    pub(crate) tree: HashMap<PathBuf, Vec<Entry>>,
    pub(crate) expanded: HashSet<PathBuf>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) active: usize,
    /// A dirty tab whose close was requested once; a second request discards it.
    pub(crate) pending_close: Option<PathBuf>,
    pub(crate) editor_notice: String,
    // tree operations
    pub(crate) tree_selected: Option<PathBuf>,
    pub(crate) fs_prompt: Option<FsPrompt>,
    /// The explorer's file clipboard: the path and whether it was cut (moved on paste).
    pub(crate) file_clip: Option<(PathBuf, bool)>,
    /// Folder the project search is limited to ("Find in Folder").
    pub(crate) search_scope: Option<PathBuf>,
    /// Folder the next terminal starts in ("Open in Integrated Terminal").
    pub(crate) pending_cwd: Option<PathBuf>,
    pub(crate) fs_input: Entity<InputState>,
    // project search
    pub(crate) search_files_input: Entity<InputState>,
    pub(crate) search_hits: Vec<crate::workspace::SearchHit>,
    pub(crate) search_note: String,
    pub(crate) search_running: bool,
    /// Line to jump to once a file finishes opening.
    pub(crate) pending_jump: Option<(PathBuf, usize)>,
    // command palette and quitting
    pub(crate) settings: crate::settings::Settings,
    pub(crate) tool_input: Entity<InputState>,
    pub(crate) settings_filter: Entity<InputState>,
    /// The open settings tab: an index into the categories, then About.
    pub(crate) settings_tab: usize,
    pub(crate) update_status: crate::update::UpdateStatus,
    /// When each account's usage was last read from the account itself (unix seconds).
    pub(crate) usage_asked: HashMap<i64, i64>,
    /// The reset times the account printed, as text, per account: (session, week).
    pub(crate) usage_resets: HashMap<i64, (Option<String>, Option<String>)>,
    pub(crate) settings_inputs: HashMap<&'static str, settings_view::SettingInput>,
    pub(crate) settings_notice: String,
    // extensions
    pub(crate) ext_root: PathBuf,
    pub(crate) extensions: Vec<::extensions::Installed>,
    pub(crate) ext: ext_page::ExtState,
    pub(crate) ext_review: Option<ext_page::ExtReview>,
    pub(crate) ext_notice: String,
    pub(crate) ext_git_input: Entity<InputState>,
    pub(crate) ext_busy: bool,
    pub(crate) ext_logs: HashMap<String, Vec<String>>,
    pub(crate) ext_picker: bool,
    pub(crate) ext_picker_filter: Entity<InputState>,
    /// The chosen color theme: `<extension id>::<theme name>`, empty for the default.
    pub(crate) theme_choice: String,
    // remote workspace (None = local)
    pub(crate) remote: Option<std::sync::Arc<remote::Session>>,
    /// A remote file whose save hit a conflict; the next save overwrites.
    pub(crate) overwrite_ok: Option<PathBuf>,
    /// The remote folder mounted (sshfs) for the AI, and whether a mount is in progress.
    pub(crate) mount: Option<remote_ai::RemoteMount>,
    pub(crate) mounting: bool,
    /// The connection the folder dialog browses (a fresh Connect, or the open workspace's).
    pub(crate) rf_session: Option<std::sync::Arc<remote::Session>>,
    /// Host whose login terminal is open, waiting for the connection to come up.
    pub(crate) login_host: Option<String>,
    /// The connection to the open remote folder dropped and needs a login.
    pub(crate) remote_lost: bool,
    pub(crate) rf_open: bool,
    pub(crate) rf_dir: String,
    pub(crate) rf_dirs: Vec<String>,
    pub(crate) rf_error: String,
    pub(crate) rf_loading: bool,
    pub(crate) rf_input: Entity<InputState>,
    // ssh hosts
    pub(crate) ssh_config_hosts: Vec<remote::ConfigHost>,
    pub(crate) ssh_manual_hosts: Vec<(i64, String)>,
    pub(crate) ssh_status: std::collections::HashMap<String, hosts::HostStatus>,
    pub(crate) host_input: Entity<InputState>,
    pub(crate) hosts_notice: String,
    // cursor model picker
    pub(crate) cursor_model: Option<String>,
    pub(crate) cursor_models: Vec<agents::cursor::Model>,
    pub(crate) model_picker: bool,
    pub(crate) model_error: String,
    pub(crate) model_filter: Entity<InputState>,
    pub(crate) palette: Option<Entity<gpui_kit::component::command::CommandState>>,
    pub(crate) quit_armed: bool,
    // skills
    pub(crate) library: Vec<::skills::Skill>,
    pub(crate) library_dir: PathBuf,
    /// Git URL each imported skill came from (for updates).
    pub(crate) skill_sources: HashMap<String, String>,
    pub(crate) git_input: Entity<InputState>,
    pub(crate) git_busy: bool,
    /// Skills found in a fetched repository, and the URL they came from.
    pub(crate) git_found: Vec<::skills::Skill>,
    pub(crate) git_found_url: String,
    /// Where the skill under review comes from, and whether it replaces an installed one.
    pub(crate) import_source: Option<String>,
    pub(crate) import_replaces: bool,
    pub(crate) skill_suggestions: Vec<::skills::Suggestion>,
    pub(crate) skills_off: HashMap<i64, HashSet<String>>,
    pub(crate) skill_preview: Option<String>,
    pub(crate) import_candidate: Option<::skills::Skill>,
    pub(crate) skills_notice: String,
    // terminal
    pub(crate) terminal: Option<terminal_view::TerminalPane>,
    /// Terminal tabs other than the active one (they keep running).
    pub(crate) term_tabs: Vec<terminal_view::TerminalPane>,
    pub(crate) next_term_id: u64,
    pub(crate) term_search: Option<terminal_view::TermSearch>,
    pub(crate) term_search_input: Entity<InputState>,
    pub(crate) rf_selected: Option<String>,
    pub(crate) show_terminal: bool,
    pub(crate) term_layout: Entity<gpui_kit::component::resizable::ResizableState>,
}

impl Workbench {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let root = directories::ProjectDirs::from("", "", crate::brand::DATA_DIR_NAME)
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let _ = std::fs::create_dir_all(root.join("accounts"));
        let _ = std::fs::create_dir_all(root.join("scratch"));
        let db = Db::open(&root.join("app.db")).expect("open database");

        let name_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Account name (e.g. Work)"));
        let cursor_model = db
            .get_setting("cursor_model")
            .ok()
            .flatten()
            .filter(|m| !m.is_empty());
        let ssh_manual_hosts = db.list_ssh_hosts().unwrap_or_default();
        let term_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search the terminal output…"));
        let rf_input = cx.new(|cx| InputState::new(window, cx).placeholder("/path/on/the/server"));
        let rf_input_sub = rf_input.clone();
        let term_search_input_sub = term_search_input.clone();
        let settings = crate::settings::Settings::load(&db);
        let ext_root = root.join("extensions");
        let ext_git_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://github.com/user/my-extension")
        });
        let ext_picker_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("Run an extension command…"));
        let ext_picker_filter_sub = ext_picker_filter.clone();
        let theme_choice = db.get_setting("theme").ok().flatten().unwrap_or_default();
        let settings_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search settings…"));
        let settings_filter_sub = settings_filter.clone();
        let tool_input = cx.new(|cx| InputState::new(window, cx).placeholder("Bash(git status:*)"));
        let host_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("user@host or user@host:2222"));
        let model_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter models…"));
        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("Search chats…"));
        let chat_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 10)
                .submit_on_enter(true)
                .placeholder("Message…   Enter to send, Shift+Enter for a new line")
        });
        let layout = cx.new(|_| Default::default());
        let term_layout = cx.new(|_| Default::default());
        let fs_input = cx.new(|cx| InputState::new(window, cx));
        let search_files_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search in files…  Enter"));
        cx.subscribe_in(&fs_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.confirm_fs(window, cx);
            }
        })
        .detach();
        cx.subscribe_in(
            &search_files_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.run_search(window, cx);
                }
            },
        )
        .detach();

        // Enter sends; typing in the search box filters chats.
        cx.subscribe_in(
            &chat_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                match ev {
                    InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                    // Re-render so the `/skill` suggestions follow what is typed.
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &rf_input_sub,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.rf_go(window, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &term_search_input_sub,
            window,
            |this, _, ev: &InputEvent, _window, cx| match ev {
                InputEvent::Change => this.run_term_search(cx),
                InputEvent::PressEnter { shift, .. } => this.step_term_search(!*shift, cx),
                _ => {}
            },
        )
        .detach();
        cx.subscribe_in(
            &settings_filter_sub,
            window,
            |_, _, ev: &InputEvent, _w, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &ext_picker_filter_sub,
            window,
            |_, _, ev: &InputEvent, _w, cx| {
                if matches!(ev, InputEvent::Change) {
                    cx.notify();
                }
            },
        )
        .detach();
        cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, _w, cx| {
            if matches!(ev, InputEvent::Change) {
                this.refresh_chats(cx);
            }
        })
        .detach();
        cx.subscribe_in(
            &name_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.add_account(store::Provider::Claude, window, cx);
                }
            },
        )
        .detach();

        let accounts_db = db.list_accounts().unwrap_or_default();
        let usages = db.list_usage().unwrap_or_default();
        let accounts: Vec<AccountRow> = accounts_db
            .into_iter()
            .map(|account| AccountRow {
                status: Status::Checking,
                usage: usages.iter().find(|u| u.account_id == account.id).cloned(),
                account,
            })
            .collect();
        let chats = db.list_chats().unwrap_or_default();
        let allow_edits = db.get_setting("allow_edits").ok().flatten().as_deref() != Some("off");
        let workspace = db
            .get_setting("workspace")
            .ok()
            .flatten()
            .map(PathBuf::from)
            .filter(|p| p.is_dir() && settings.bool("restore_workspace"));

        let library_dir = root.join("skills-library");
        let library = Self::load_skill_library(&library_dir);
        let skill_sources = Self::load_skill_sources(&library, &library_dir);
        let git_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("https://github.com/user/skills"));
        let skills_off: HashMap<i64, HashSet<String>> = accounts
            .iter()
            .map(|r| {
                let off = db.disabled_skills(r.account.id).unwrap_or_default();
                (r.account.id, off.into_iter().collect())
            })
            .collect();

        let mut this = Self {
            db,
            root,
            screen: Screen::Workbench,
            sidebar: SidebarMode::Files,
            show_chat: true,
            layout,
            accounts,
            name_input,
            busy_login: None,
            chats,
            current: None,
            messages: Vec::new(),
            chat_input,
            search_input,
            selected: None,
            run: None,
            notice: String::new(),
            chat_scroll: ScrollHandle::new(),
            allow_edits,
            changes: Vec::new(),
            changes_chat: None,
            workspace: None,
            tree: HashMap::new(),
            expanded: HashSet::new(),
            tabs: Vec::new(),
            active: 0,
            pending_close: None,
            editor_notice: String::new(),
            tree_selected: None,
            fs_prompt: None,
            file_clip: None,
            search_scope: None,
            pending_cwd: None,
            fs_input,
            search_files_input,
            search_hits: Vec::new(),
            search_note: String::new(),
            search_running: false,
            pending_jump: None,
            settings,
            ext_root,
            extensions: Vec::new(),
            ext: Default::default(),
            ext_review: None,
            ext_notice: String::new(),
            ext_git_input,
            ext_busy: false,
            ext_logs: HashMap::new(),
            ext_picker: false,
            ext_picker_filter,
            theme_choice,
            tool_input,
            settings_filter,
            settings_tab: 0,
            update_status: Default::default(),
            usage_asked: HashMap::new(),
            usage_resets: HashMap::new(),
            settings_inputs: HashMap::new(),
            settings_notice: String::new(),
            remote: None,
            overwrite_ok: None,
            mount: None,
            mounting: false,
            rf_session: None,
            login_host: None,
            remote_lost: false,
            rf_open: false,
            rf_dir: String::new(),
            rf_dirs: Vec::new(),
            rf_error: String::new(),
            rf_loading: false,
            rf_input,
            ssh_config_hosts: remote::read_user_config(),
            ssh_manual_hosts,
            ssh_status: Default::default(),
            host_input,
            hosts_notice: String::new(),
            cursor_model,
            cursor_models: Vec::new(),
            model_picker: false,
            model_error: String::new(),
            model_filter,
            palette: None,
            quit_armed: false,
            library,
            skill_sources,
            git_input,
            git_busy: false,
            git_found: Vec::new(),
            git_found_url: String::new(),
            import_source: None,
            import_replaces: false,
            skill_suggestions: Vec::new(),
            library_dir,
            skills_off,
            skill_preview: None,
            import_candidate: None,
            skills_notice: String::new(),
            terminal: None,
            term_tabs: Vec::new(),
            next_term_id: 0,
            term_search: None,
            term_search_input,
            rf_selected: None,
            show_terminal: false,
            term_layout,
        };
        // Warn before closing the window with unsaved edits (a second close discards).
        let me = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_window, cx| {
            me.update(cx, |this, cx| this.should_close(cx))
                .unwrap_or(true)
        });
        this.check_all_accounts(window, cx);
        // Usage changes while you work elsewhere (other tools share the account): ask again now and then.
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(180))
                .await;
            if this
                .update_in(cx, |this, window, cx| this.refresh_usage(None, window, cx))
                .is_err()
            {
                break;
            }
        })
        .detach();
        this.sync_all_skills(window, cx);
        // Developer aid: `CLAUDE_IDE_OPEN=/path/to/file` opens a file at startup.
        #[cfg(debug_assertions)] // developer aid: compiled out of release builds
        if let Ok(spec) = std::env::var("CLAUDE_IDE_OPEN") {
            let (path, line) = match spec.rsplit_once(':') {
                Some((p, l)) if l.parse::<usize>().is_ok() => {
                    (p.to_string(), l.parse::<usize>().ok())
                }
                _ => (spec.clone(), None),
            };
            this.open_file_at(
                PathBuf::from(path),
                line.map(|l| l.saturating_sub(1)),
                window,
                cx,
            );
        }
        this.apply_settings(window, cx);
        this.reload_extensions(window, cx);
        if this.settings.bool("check_updates") {
            this.check_for_updates(window, cx);
        }
        // Developer aids: install an extension folder / pick a theme without clicking.
        #[cfg(debug_assertions)] // developer aid: compiled out of release builds
        if let Ok(dir) = std::env::var("CLAUDE_IDE_EXT_INSTALL") {
            let report = ::extensions::inspect_dir(std::path::Path::new(&dir));
            match report.package {
                Some(pkg) => {
                    if let Err(e) = ::extensions::install(&pkg, &this.ext_root, None) {
                        eprintln!("extension install failed: {e}");
                    }
                    this.reload_extensions(window, cx);
                }
                None => eprintln!("extension rejected: {:?}", report.errors),
            }
        }
        #[cfg(debug_assertions)] // developer aid: compiled out of release builds
        if let Ok(t) = std::env::var("CLAUDE_IDE_SETTINGS_TAB") {
            this.settings_tab = t.parse().unwrap_or(0);
        }
        #[cfg(debug_assertions)] // developer aid: compiled out of release builds
        if let Ok(t) = std::env::var("CLAUDE_IDE_THEME") {
            this.theme_choice = t;
            this.apply_theme_choice(cx);
        }
        if let Some(dir) = workspace {
            this.set_workspace(dir, window, cx);
        }
        if this.settings.bool("restore_workspace") {
            this.restore_remote(window, cx);
        }
        // Developer aids for screenshot checks: open the palette / run a search at startup.
        #[cfg(debug_assertions)] // developer aid: compiled out of release builds
        match std::env::var("CLAUDE_IDE_SCREEN").as_deref() {
            Ok("skills") => this.screen = Screen::Skills,
            Ok("accounts") => this.screen = Screen::Accounts,
            Ok("hosts") => this.screen = Screen::Hosts,
            Ok("settings") => this.screen = Screen::Settings,
            Ok("extensions") => this.screen = Screen::Extensions,
            // Opens the remote folder dialog against a host that does not exist (layout check).
            Ok("rfdialog") => {
                if let Ok(t) = remote::Target::alias("devbox") {
                    let dir = remote::control_dir(&this.root);
                    let session = std::sync::Arc::new(remote::Session::new(t, dir));
                    this.open_remote_dialog(session, "~".into(), window, cx);
                }
            }
            Ok("chats") => {
                this.sidebar = SidebarMode::Chats;
                if let Some(id) = this.chats.first().map(|c| c.id) {
                    this.select_chat(id, window, cx);
                }
            }
            _ => {}
        }
        #[cfg(debug_assertions)] // developer aid: compiled out of release builds
        if std::env::var_os("CLAUDE_IDE_TERMINAL").is_some() {
            this.toggle_terminal(window, cx);
            if let Ok(cmd) = std::env::var("CLAUDE_IDE_TERMINAL_RUN") {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(1500))
                        .await;
                    this.update(cx, |this, _| {
                        if let Some(p) = this.terminal.as_ref() {
                            p.write_line(&cmd);
                        }
                    })
                    .ok();
                })
                .detach();
            }
        }
        #[cfg(debug_assertions)] // developer aid: compiled out of release builds
        if std::env::var_os("CLAUDE_IDE_PALETTE").is_some() {
            this.toggle_palette(window, cx);
        }
        #[cfg(debug_assertions)] // developer aid: compiled out of release builds
        if let Ok(q) = std::env::var("CLAUDE_IDE_SEARCH") {
            this.search_files_input
                .update(cx, |s, cx| s.set_value(q, window, cx));
            this.focus_search(window, cx);
            this.run_search(window, cx);
        }
        this
    }

    pub(crate) fn status_label(&self, id: i64, now: i64) -> Option<usage::Effective> {
        self.accounts
            .iter()
            .find(|r| r.account.id == id)?
            .usage
            .as_ref()
            .map(|u| usage::effective(u, now))
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let terminal_open = self.show_terminal && self.terminal.is_some();
        let has_editor = self.workspace.is_some() || !self.tabs.is_empty() || terminal_open;
        let show_chat = self.show_chat || !has_editor;
        let theme = cx.theme().clone();

        let main: AnyElement = match self.screen {
            Screen::Accounts => self.view_accounts(window, cx).into_any_element(),
            Screen::Skills => self.view_skills(window, cx).into_any_element(),
            Screen::Hosts => self.view_hosts(window, cx).into_any_element(),
            Screen::Settings => self.view_settings(window, cx).into_any_element(),
            Screen::Extensions => self.view_extensions(cx).into_any_element(),
            Screen::Workbench => {
                let mut panes = h_resizable("panes").with_state(&self.layout);
                if has_editor {
                    let editor = self.view_editor(window, cx);
                    let center: AnyElement = if terminal_open {
                        v_resizable("center")
                            .with_state(&self.term_layout)
                            .child(
                                resizable_panel()
                                    .size_range(px(120.)..px(4000.))
                                    .child(editor),
                            )
                            .child(
                                resizable_panel()
                                    .size(px(280.))
                                    .size_range(px(100.)..px(1400.))
                                    .child(self.view_terminal(window, cx)),
                            )
                            .into_any_element()
                    } else {
                        editor.into_any_element()
                    };
                    panes = panes.child(
                        resizable_panel()
                            .size_range(px(320.)..px(4000.))
                            .child(center),
                    );
                }
                if show_chat {
                    panes = panes.child(
                        resizable_panel()
                            .size(px(460.))
                            .size_range(px(300.)..px(4000.))
                            .child(self.view_chat(window, cx)),
                    );
                }
                div().size_full().child(panes).into_any_element()
            }
        };

        div()
            .id("workbench")
            .key_context("Workbench")
            .on_action(cx.listener(|this, _: &Save, window, cx| this.save_active(window, cx)))
            .on_action(cx.listener(|this, _: &OpenFolder, window, cx| this.pick_folder(window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if !this.tabs.is_empty() {
                    this.close_tab(this.active, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &TogglePalette, window, cx| this.toggle_palette(window, cx)),
            )
            .on_action(cx.listener(|this, _: &NewChatAction, _w, cx| this.new_chat(cx)))
            .on_action(cx.listener(|this, _: &ToggleChatPane, _w, cx| {
                this.show_chat = !this.show_chat;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleEdits, _w, cx| this.toggle_edits(cx)))
            .on_action(cx.listener(|this, _: &ShowAccounts, _w, cx| {
                this.screen = Screen::Accounts;
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &ToggleTerminal, window, cx| {
                    this.toggle_terminal(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &NewTerminal, window, cx| this.restart_terminal(window, cx)),
            )
            .on_action(cx.listener(|this, _: &DisconnectRemote, window, cx| {
                this.disconnect_remote(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowExtensions, _w, cx| {
                this.screen = Screen::Extensions;
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &PickExtCommand, window, cx| {
                    this.open_ext_picker(window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ShowSettings, _w, cx| {
                this.screen = Screen::Settings;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowHosts, _w, cx| {
                this.screen = Screen::Hosts;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowSkills, window, cx| this.open_skills(window, cx)))
            .on_action(
                cx.listener(|this, _: &ShowFiles, _w, cx| {
                    this.show_sidebar(SidebarMode::Files, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &ShowChats, _w, cx| {
                    this.show_sidebar(SidebarMode::Chats, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &FindInFiles, window, cx| this.focus_search(window, cx)),
            )
            .on_action(cx.listener(|this, _: &NewFile, window, cx| {
                this.begin_fs(FsKind::NewFile, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewFolder, window, cx| {
                this.begin_fs(FsKind::NewFolder, window, cx)
            }))
            .on_action(cx.listener(|this, _: &RenameEntry, window, cx| {
                this.begin_fs(FsKind::Rename, window, cx)
            }))
            .on_action(cx.listener(|this, _: &DeleteEntry, window, cx| {
                this.begin_fs(FsKind::Delete, window, cx)
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.view_titlebar(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.view_rail(cx))
                    .child(self.view_sidebar(window, cx))
                    .child(div().flex_1().min_w_0().h_full().child(main)),
            )
            .children(
                self.settings
                    .bool("show_status_bar")
                    .then(|| self.view_statusbar(window, cx)),
            )
            .children(self.view_palette(window, cx))
            .children(self.view_model_picker(window, cx))
            .children(self.view_remote_dialog(window, cx))
            .children(self.view_ext_picker(cx))
    }
}

/// Which file operation the tree toolbar or palette asked for.
#[derive(Clone, Copy)]
pub enum FsKind {
    NewFile,
    NewFolder,
    Rename,
    Delete,
}

#[cfg(test)]
mod key_tests {
    #[core::prelude::v1::test]
    fn workbench_shortcuts_parse_with_the_parser_the_app_uses() {
        // KeyBinding::new panics at startup on a string Keystroke::parse rejects.
        for k in [
            sc!("s"),
            sc!("o"),
            sc!("w"),
            sc!("shift-p"),
            sc!("shift-f"),
            sc!("`"),
            "f2",
        ] {
            assert!(gpui_kit::Keystroke::parse(k).is_ok(), "{k}");
        }
    }
}
