//! The terminal pane: drawing the screen, keyboard, mouse, scrolling, copy and paste.
use super::Workbench;
use crate::terminal_keys::{keystroke_bytes, mouse_bytes, MouseEvent};
use gpui_kit::component::button::*;
use gpui_kit::component::input::Input;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::Path;
use terminal::{Color, MouseMode, Snapshot, SpawnOptions, Style, Terminal};

// Colors that match the app theme (0xRRGGBB).
const DEFAULT_FG: u32 = 0xd4d8e2;
const DEFAULT_BG: u32 = 0x0e1014;
const SELECTION_BG: u32 = 0x2f3a6b;
const CURSOR: u32 = 0x7b8cff;
const ANSI: [u32; 16] = [
    0x1b1e27, 0xf0707a, 0x62d394, 0xe8b86a, 0x7c9cff, 0xc792ea, 0x63d3c2, 0xc8cdd8, // normal
    0x5d667a, 0xff8f98, 0x85e5ae, 0xf5ce8a, 0x9db4ff, 0xdcb0ff, 0x86e6d8, 0xeef0f5, // bright
];

/// A selection in visible-screen cells (row, column).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Selection {
    anchor: (u16, u16),
    head: (u16, u16),
}

impl Selection {
    fn ordered(&self) -> ((u16, u16), (u16, u16)) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    fn contains(&self, row: u16, col: u16) -> bool {
        let (s, e) = self.ordered();
        (row, col) >= s && (row, col) <= e
    }
}

/// One match of a scrollback search: history line, first column (in characters) and length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TermMatch {
    line: usize,
    col: usize,
    len: usize,
}

/// The search bar's state for the active terminal.
#[derive(Default)]
pub(crate) struct TermSearch {
    matches: Vec<TermMatch>,
    current: usize,
}

/// Every case-insensitive, non-overlapping occurrence of `query` in `lines` (at most 1000).
fn find_matches(lines: &[String], query: &str) -> Vec<TermMatch> {
    let q = query.to_lowercase();
    let mut out = Vec::new();
    if q.is_empty() {
        return out;
    }
    for (line, text) in lines.iter().enumerate() {
        let lower = text.to_lowercase();
        for (byte, _) in lower.match_indices(&q) {
            out.push(TermMatch {
                line,
                col: lower[..byte].chars().count(),
                len: q.chars().count(),
            });
            if out.len() >= 1000 {
                return out;
            }
        }
    }
    out
}

pub(crate) struct TerminalPane {
    /// Stable number, so tabs keep their order when switching.
    id: u64,
    title: String,
    /// The ssh host this session is connected to (`None` for a local shell).
    pub(crate) host: Option<String>,
    /// The mouse button being reported to the program, and the last cell reported.
    mouse_button: Option<u8>,
    last_mouse_cell: Option<(u16, u16)>,
    term: Terminal,
    focus: FocusHandle,
    /// Grid area in window coordinates (set while painting).
    bounds: Bounds<Pixels>,
    /// Cell width and height in pixels.
    cell: (f32, f32),
    /// Current size in (rows, columns).
    size: (u16, u16),
    selection: Option<Selection>,
    dragging: bool,
    _task: Task<()>,
}

impl TerminalPane {
    /// Types a line into the shell (used by the developer startup aid).
    #[cfg(debug_assertions)]
    pub(crate) fn write_line(&self, line: &str) {
        self.term.write(format!("{line}\n").as_bytes());
    }
}

// ---- pure helpers (tested below) ----

/// A run of cells sharing one look.
#[derive(Debug, Clone, PartialEq)]
struct Span {
    text: String,
    cells: u16,
    fg: u32,
    bg: Option<u32>,
    bold: bool,
    italic: bool,
    underline: bool,
}

fn indexed_color(i: u8) -> u32 {
    match i {
        0..=15 => ANSI[i as usize],
        16..=231 => {
            let n = i - 16;
            let lvl = |v: u8| -> u32 { [0u32, 95, 135, 175, 215, 255][v as usize] };
            (lvl(n / 36) << 16) | (lvl(n % 36 / 6) << 8) | lvl(n % 6)
        }
        232..=255 => {
            let g = 8 + 10 * u32::from(i - 232);
            (g << 16) | (g << 8) | g
        }
    }
}

fn color_value(c: Color, default: u32) -> u32 {
    match c {
        Color::Default => default,
        Color::Indexed(i) => indexed_color(i),
        Color::Rgb(r, g, b) => (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b),
    }
}

/// Dims a color toward the background (for the "faint" attribute).
fn dim(c: u32) -> u32 {
    let mix = |fg: u32, bg: u32| (fg * 6 + bg * 4) / 10;
    let ch = |shift: u32| mix((c >> shift) & 0xff, (DEFAULT_BG >> shift) & 0xff) << shift;
    ch(16) | ch(8) | ch(0)
}

fn resolve(style: &Style, selected: bool) -> (u32, Option<u32>) {
    let mut fg = color_value(style.fg, DEFAULT_FG);
    let mut bg = match style.bg {
        Color::Default => None,
        other => Some(color_value(other, DEFAULT_BG)),
    };
    if style.inverse {
        let new_fg = bg.unwrap_or(DEFAULT_BG);
        bg = Some(fg);
        fg = new_fg;
    }
    if style.dim {
        fg = dim(fg);
    }
    if selected {
        bg = Some(SELECTION_BG);
    }
    (fg, bg)
}

fn build_rows(snap: &Snapshot, selection: Option<Selection>) -> Vec<Vec<Span>> {
    snap.rows
        .iter()
        .enumerate()
        .map(|(r, row)| {
            let mut spans: Vec<Span> = Vec::new();
            for (c, cell) in row.iter().enumerate() {
                if cell.continuation {
                    // The wide cell before it already accounts for both columns.
                    continue;
                }
                let selected = selection.is_some_and(|s| s.contains(r as u16, c as u16));
                let (fg, bg) = resolve(&cell.style, selected);
                let text = if cell.text.is_empty() {
                    " "
                } else {
                    cell.text.as_str()
                };
                let width: u16 = if cell.wide { 2 } else { 1 };
                match spans.last_mut() {
                    Some(last)
                        if last.fg == fg
                            && last.bg == bg
                            && last.bold == cell.style.bold
                            && last.italic == cell.style.italic
                            && last.underline == cell.style.underline =>
                    {
                        last.text.push_str(text);
                        last.cells += width;
                    }
                    _ => spans.push(Span {
                        text: text.to_string(),
                        cells: width,
                        fg,
                        bg,
                        bold: cell.style.bold,
                        italic: cell.style.italic,
                        underline: cell.style.underline,
                    }),
                }
            }
            spans
        })
        .collect()
}

fn hsla_of(rgb: u32) -> Hsla {
    rgb_to_hsla(rgb)
}

fn rgb_to_hsla(rgb: u32) -> Hsla {
    gpui_kit::rgb(rgb).into()
}

// ---- the pane ----

impl Workbench {
    pub(crate) fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal.is_none() {
            self.start_terminal(window, cx);
            self.show_terminal = self.terminal.is_some();
        } else {
            self.show_terminal = !self.show_terminal;
        }
        if self.show_terminal {
            if let Some(p) = &self.terminal {
                p.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    /// Starts a fresh shell in the active tab's place (or the first tab).
    pub(crate) fn start_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // In a remote folder the shell is an ssh session opened in that folder.
        let command = self.remote.as_ref().map(|r| {
            let dir = self
                .pending_cwd
                .as_ref()
                .or(self.workspace.as_ref())
                .map(|w| w.to_string_lossy().into_owned());
            let _ = std::fs::create_dir_all(remote::control_dir(&self.root));
            r.terminal_command(dir.as_deref())
        });
        let host = self.remote.as_ref().map(|r| r.label());
        self.start_terminal_with(command, host, window, cx);
    }

    /// Like `start_terminal`, but runs `command` (program + args) instead of the shell.
    pub(crate) fn start_terminal_with(
        &mut self,
        command: Option<Vec<String>>,
        host: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A remote workspace path does not exist locally; the local process starts in $HOME.
        let cwd = match (
            self.pending_cwd.as_ref().or(self.workspace.as_ref()),
            &self.remote,
        ) {
            (Some(w), None) => Some(w.clone()),
            _ => std::env::home_dir(),
        };
        // A shell chosen in the settings replaces the login shell for local sessions.
        let shell = self.settings.text("terminal_shell");
        let shell = shell.trim();
        let command = command.or_else(|| {
            (!shell.is_empty() && Path::new(shell).is_file()).then(|| vec![shell.to_string()])
        });
        let title = match &host {
            Some(h) => h.clone(),
            None => command
                .as_ref()
                .and_then(|c| c.first().cloned())
                .or_else(|| std::env::var("SHELL").ok())
                .and_then(|s| s.rsplit('/').next().map(str::to_owned))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "shell".into()),
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let spawned = Terminal::spawn(
            SpawnOptions {
                rows: 24,
                cols: 80,
                cwd,
                command,
                scrollback: Some(self.settings.int("terminal_scrollback") as usize),
            },
            move || {
                let _ = tx.send(());
            },
        );
        match spawned {
            Ok(term) => {
                let task = cx.spawn_in(window, async move |this, cx| {
                    while rx.recv().await.is_some() {
                        // Coalesce bursts of output into one redraw.
                        while rx.try_recv().is_ok() {}
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            break;
                        }
                    }
                });
                self.next_term_id += 1;
                self.term_search = None;
                self.terminal = Some(TerminalPane {
                    id: self.next_term_id,
                    title,
                    host,
                    mouse_button: None,
                    last_mouse_cell: None,
                    term,
                    focus: cx.focus_handle(),
                    bounds: Bounds::default(),
                    cell: (8.0, 18.0),
                    size: (24, 80),
                    selection: None,
                    dragging: false,
                    _task: task,
                });
            }
            Err(e) => {
                self.notice = format!("Could not start a terminal: {e}");
            }
        }
        cx.notify();
    }

    /// Opens a new tab with a shell; the current tab stays alive in the background.
    pub(crate) fn new_terminal_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.park_active_terminal();
        self.start_terminal(window, cx);
        self.show_terminal = self.terminal.is_some();
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    /// Runs `command` in a new tab and shows and focuses the terminal pane.
    pub(crate) fn run_in_terminal(
        &mut self,
        command: Vec<String>,
        host: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.park_active_terminal();
        self.start_terminal_with(Some(command), Some(host), window, cx);
        self.show_terminal = self.terminal.is_some();
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    /// Restarts the active tab in place (it keeps its position among the tabs).
    pub(crate) fn restart_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keep_id = self.terminal.as_ref().map(|p| p.id);
        self.terminal = None;
        self.start_terminal(window, cx);
        if let (Some(id), Some(p)) = (keep_id, self.terminal.as_mut()) {
            p.id = id;
        }
        self.show_terminal = self.terminal.is_some();
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    fn focus_active_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = &self.terminal {
            p.focus.focus(window, cx);
        }
    }

    /// Moves the active session into the background list (it keeps running).
    fn park_active_terminal(&mut self) {
        if let Some(p) = self.terminal.take() {
            self.term_tabs.push(p);
        }
    }

    /// All tabs in a stable order as (id, title, is_active).
    fn terminal_tab_list(&self) -> Vec<(u64, String, bool)> {
        let mut tabs: Vec<(u64, String, bool)> = self
            .term_tabs
            .iter()
            .map(|p| (p.id, p.title.clone(), false))
            .collect();
        if let Some(p) = &self.terminal {
            tabs.push((p.id, p.title.clone(), true));
        }
        tabs.sort_by_key(|t| t.0);
        tabs
    }

    pub(crate) fn switch_terminal(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal.as_ref().is_some_and(|p| p.id == id) {
            return;
        }
        let Some(pos) = self.term_tabs.iter().position(|p| p.id == id) else {
            return;
        };
        let next = self.term_tabs.remove(pos);
        self.park_active_terminal();
        self.terminal = Some(next);
        self.term_search = None;
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    /// Switches to the next (`1`) or previous (`-1`) tab.
    fn cycle_terminal(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.terminal_tab_list();
        let Some(i) = tabs.iter().position(|t| t.2) else {
            return;
        };
        let n = tabs.len() as isize;
        let next = ((i as isize + step).rem_euclid(n)) as usize;
        self.switch_terminal(tabs[next].0, window, cx);
    }

    /// Closes a tab (its program is stopped). Closing the last one hides the pane.
    pub(crate) fn close_terminal(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal.as_ref().is_some_and(|p| p.id == id) {
            self.terminal = self.term_tabs.pop();
            self.term_search = None;
            self.focus_active_terminal(window, cx);
        } else {
            self.term_tabs.retain(|p| p.id != id);
        }
        if self.terminal.is_none() {
            self.show_terminal = false;
        }
        cx.notify();
    }

    /// Stops every terminal session connected to `host` (e.g. when it is disconnected).
    pub(crate) fn close_terminals_for_host(&mut self, host: &str) {
        self.term_tabs.retain(|p| p.host.as_deref() != Some(host));
        if self
            .terminal
            .as_ref()
            .is_some_and(|p| p.host.as_deref() == Some(host))
        {
            self.terminal = self.term_tabs.pop();
            self.term_search = None;
        }
        if self.terminal.is_none() {
            self.show_terminal = false;
        }
    }

    pub(crate) fn has_terminal_for(&self, host: &str) -> bool {
        self.terminal
            .iter()
            .chain(self.term_tabs.iter())
            .any(|p| p.host.as_deref() == Some(host))
    }

    // ---- search in the scrollback ----

    pub(crate) fn open_term_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.terminal.is_none() {
            return;
        }
        self.term_search = Some(TermSearch::default());
        self.term_search_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn close_term_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.term_search = None;
        if let Some(p) = self.terminal.as_mut() {
            p.selection = None;
        }
        self.focus_active_terminal(window, cx);
        cx.notify();
    }

    /// Re-runs the search for the text in the search box and jumps to the newest match.
    pub(crate) fn run_term_search(&mut self, cx: &mut Context<Self>) {
        let query = self.term_search_input.read(cx).value().to_string();
        let (Some(p), Some(search)) = (self.terminal.as_ref(), self.term_search.as_mut()) else {
            return;
        };
        search.matches = find_matches(&p.term.history_lines(), &query);
        search.current = search.matches.len().saturating_sub(1);
        self.show_term_match();
        cx.notify();
    }

    pub(crate) fn step_term_search(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(search) = self.term_search.as_mut() else {
            return;
        };
        let n = search.matches.len();
        if n == 0 {
            return;
        }
        search.current = if forward {
            (search.current + 1) % n
        } else {
            (search.current + n - 1) % n
        };
        self.show_term_match();
        cx.notify();
    }

    /// Scrolls the current match into the middle of the view and marks it.
    fn show_term_match(&mut self) {
        let (Some(p), Some(search)) = (self.terminal.as_mut(), self.term_search.as_ref()) else {
            return;
        };
        let Some(m) = search.matches.get(search.current).copied() else {
            p.selection = None;
            return;
        };
        let rows = p.size.0 as usize;
        let hist = p.term.history_len();
        let top = m.line.saturating_sub(rows / 2).min(hist);
        let offset = p.term.scroll_to(hist - top);
        let first_visible = hist - offset;
        if let Some(row) = m.line.checked_sub(first_visible).filter(|r| *r < rows) {
            let (c0, c1) = (m.col as u16, (m.col + m.len.max(1) - 1) as u16);
            p.selection = Some(Selection {
                anchor: (row as u16, c0),
                head: (row as u16, c1.min(p.size.1.saturating_sub(1))),
            });
        }
    }

    fn on_terminal_bounds(&mut self, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let Some(p) = self.terminal.as_mut() else {
            return;
        };
        p.bounds = bounds;
        let (cw, ch) = p.cell;
        if cw <= 0.0 || ch <= 0.0 {
            return;
        }
        let cols = (f32::from(bounds.size.width) / cw).floor() as u16;
        let rows = (f32::from(bounds.size.height) / ch).floor() as u16;
        if cols >= 2 && rows >= 1 && (rows, cols) != p.size {
            p.size = (rows, cols);
            p.term.resize(rows, cols);
            cx.notify();
        }
    }

    fn cell_at(p: &TerminalPane, pos: Point<Pixels>) -> (u16, u16) {
        let x = (f32::from(pos.x) - f32::from(p.bounds.origin.x)) / p.cell.0;
        let y = (f32::from(pos.y) - f32::from(p.bounds.origin.y)) / p.cell.1;
        let col = (x.floor().max(0.0) as u16).min(p.size.1.saturating_sub(1));
        let row = (y.floor().max(0.0) as u16).min(p.size.0.saturating_sub(1));
        (row, col)
    }

    /// Sends a mouse report if the program asked for them. Shift always means "select
    /// text here instead". Returns true when the program owns the mouse.
    fn report_mouse(
        p: &mut TerminalPane,
        event: MouseEvent,
        cell: (u16, u16),
        m: Modifiers,
    ) -> bool {
        if m.shift {
            return false;
        }
        let modes = p.term.modes();
        if modes.mouse == MouseMode::Off {
            return false;
        }
        if let Some(bytes) = mouse_bytes(event, cell, (m.shift, m.alt, m.control), modes) {
            p.term.write(&bytes);
        }
        true
    }

    fn on_terminal_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.terminal.as_mut() else {
            return;
        };
        let k = &ev.keystroke;
        if p.term.exited() {
            if k.key == "enter" {
                self.restart_terminal(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if k.modifiers.control
            && !k.modifiers.shift
            && matches!(k.key.as_str(), "pageup" | "pagedown")
        {
            self.cycle_terminal(if k.key == "pagedown" { 1 } else { -1 }, window, cx);
            cx.stop_propagation();
            return;
        }
        if k.modifiers.control && k.modifiers.shift {
            match k.key.as_str() {
                "f" => {
                    self.open_term_search(window, cx);
                    cx.stop_propagation();
                    return;
                }
                "t" => {
                    self.new_terminal_tab(window, cx);
                    cx.stop_propagation();
                    return;
                }
                "w" => {
                    if let Some(id) = self.terminal.as_ref().map(|p| p.id) {
                        self.close_terminal(id, window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                "c" => {
                    if let Some(sel) = p.selection {
                        let (s, e) = sel.ordered();
                        let text = p.term.snapshot().text_between(s, e);
                        if !text.is_empty() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                    }
                    cx.stop_propagation();
                    return;
                }
                "v" => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        let text = text.replace("\r\n", "\r").replace('\n', "\r");
                        p.term.scroll_to_bottom();
                        if p.term.modes().bracketed_paste {
                            p.term.write(format!("\x1b[200~{text}\x1b[201~").as_bytes());
                        } else {
                            p.term.write(text.as_bytes());
                        }
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }
        if let Some(bytes) = keystroke_bytes(k, p.term.modes()) {
            p.term.scroll_to_bottom();
            p.selection = None;
            p.term.write(&bytes);
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(crate) fn view_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let me = cx.entity().downgrade();

        // Measure one monospace cell.
        let font_size = px(self.settings.int("terminal_font_size") as f32);
        let cursor_style = self.settings.text("terminal_cursor");
        let font = gpui_kit::font(theme.mono_font_family.clone());
        let ts = window.text_system();
        let fid = ts.resolve_font(&font);
        let cell_w = ts
            .advance(fid, font_size, 'm')
            .map(|s| f32::from(s.width))
            .unwrap_or(8.0);
        let cell_h = f32::from((font_size * 1.45).round());

        let Some(p) = self.terminal.as_mut() else {
            return div().into_any_element();
        };
        p.cell = (cell_w, cell_h);
        let snap = p.term.snapshot();
        let exited = p.term.exited();
        let focused = p.focus.is_focused(window);
        let rows = build_rows(&snap, p.selection);
        let focus = p.focus.clone();
        let scrolled = snap.scrolled;
        let cursor = snap.cursor_visible.then_some(snap.cursor);

        let mut grid = div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .flex()
            .flex_col()
            .font_family(theme.mono_font_family.clone())
            .text_size(font_size)
            .line_height(px(cell_h));
        for row in rows {
            grid = grid.child(
                div()
                    .flex()
                    .h(px(cell_h))
                    .w_full()
                    .overflow_hidden()
                    .children(row.into_iter().map(|s| {
                        div()
                            .flex_none()
                            .h(px(cell_h))
                            .w(px(cell_w * f32::from(s.cells)))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_color(hsla_of(s.fg))
                            .when_some(s.bg, |d, bg| d.bg(hsla_of(bg)))
                            .when(s.bold, |d| d.font_weight(FontWeight::BOLD))
                            .when(s.italic, |d| d.italic())
                            .when(s.underline, |d| d.underline())
                            .child(s.text)
                    })),
            );
        }

        let mut body = div()
            .id("terminal-grid")
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&focus)
            .key_context("Terminal")
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                this.on_terminal_key(ev, window, cx)
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    if let Some(p) = this.terminal.as_mut() {
                        p.focus.focus(window, cx);
                        let cell = Self::cell_at(p, ev.position);
                        if Self::report_mouse(p, MouseEvent::Press(0), cell, ev.modifiers) {
                            p.mouse_button = Some(0);
                            p.selection = None;
                            cx.notify();
                            return;
                        }
                        p.selection = Some(Selection {
                            anchor: cell,
                            head: cell,
                        });
                        p.dragging = true;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _w, cx| {
                if let Some(p) = this.terminal.as_mut() {
                    if p.term.modes().mouse != MouseMode::Off && !ev.modifiers.shift {
                        let cell = Self::cell_at(p, ev.position);
                        if p.last_mouse_cell != Some(cell) {
                            p.last_mouse_cell = Some(cell);
                            let held = p.mouse_button;
                            Self::report_mouse(p, MouseEvent::Motion(held), cell, ev.modifiers);
                        }
                        return;
                    }
                }
                if let Some(p) = this.terminal.as_mut().filter(|p| p.dragging) {
                    let cell = Self::cell_at(p, ev.position);
                    if let Some(sel) = p.selection.as_mut() {
                        if sel.head != cell {
                            sel.head = cell;
                            cx.notify();
                        }
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, _w, cx| {
                    let copy_on_select = this.settings.bool("terminal_copy_on_select");
                    if let Some(p) = this.terminal.as_mut() {
                        if p.mouse_button == Some(0) {
                            p.mouse_button = None;
                            let cell = Self::cell_at(p, ev.position);
                            Self::report_mouse(p, MouseEvent::Release(0), cell, ev.modifiers);
                            cx.notify();
                            return;
                        }
                        p.dragging = false;
                        // A plain click selects nothing.
                        if p.selection.is_some_and(|s| s.anchor == s.head) {
                            p.selection = None;
                        }
                        if let (true, Some(sel)) = (copy_on_select, p.selection) {
                            let (a, b) = sel.ordered();
                            let text = p.term.snapshot().text_between(a, b);
                            if !text.is_empty() {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }
                        }
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _w, _cx| {
                    if let Some(p) = this.terminal.as_mut() {
                        let cell = Self::cell_at(p, ev.position);
                        if Self::report_mouse(p, MouseEvent::Press(2), cell, ev.modifiers) {
                            p.mouse_button = Some(2);
                        }
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseUpEvent, _w, _cx| {
                    if let Some(p) = this.terminal.as_mut().filter(|p| p.mouse_button == Some(2)) {
                        p.mouse_button = None;
                        let cell = Self::cell_at(p, ev.position);
                        Self::report_mouse(p, MouseEvent::Release(2), cell, ev.modifiers);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseDownEvent, _w, _cx| {
                    if let Some(p) = this.terminal.as_mut() {
                        let cell = Self::cell_at(p, ev.position);
                        if Self::report_mouse(p, MouseEvent::Press(1), cell, ev.modifiers) {
                            p.mouse_button = Some(1);
                        }
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, ev: &MouseUpEvent, _w, _cx| {
                    if let Some(p) = this.terminal.as_mut().filter(|p| p.mouse_button == Some(1)) {
                        p.mouse_button = None;
                        let cell = Self::cell_at(p, ev.position);
                        Self::report_mouse(p, MouseEvent::Release(1), cell, ev.modifiers);
                    }
                }),
            )
            .on_scroll(cx.listener(|this, ev: &ScrollEvent, _w, cx| {
                let Some(p) = this.terminal.as_mut() else {
                    return;
                };
                let ch = px(p.cell.1);
                let dy = ev.delta.pixel_delta(ch).y;
                let mut lines = (dy / ch).round() as isize;
                if lines == 0 && dy != px(0.) {
                    lines = if dy > px(0.) { 1 } else { -1 };
                }
                if lines == 0 {
                    return;
                }
                // A program that uses the mouse gets the wheel as mouse events.
                let cell = Self::cell_at(p, ev.position);
                let wheel = if lines > 0 {
                    MouseEvent::WheelUp
                } else {
                    MouseEvent::WheelDown
                };
                if p.term.modes().mouse != MouseMode::Off && !ev.modifiers.shift {
                    for _ in 0..lines.unsigned_abs().min(6) {
                        Self::report_mouse(p, wheel, cell, ev.modifiers);
                    }
                    return;
                }
                if p.term.modes().alternate_screen {
                    // Full-screen programs (less, vim) have no scrollback: send arrow keys.
                    let key = if lines > 0 {
                        &b"\x1b[A"[..]
                    } else {
                        &b"\x1b[B"[..]
                    };
                    for _ in 0..lines.unsigned_abs().min(6) {
                        p.term.write(key);
                    }
                } else {
                    p.term.scroll_by(lines);
                }
                cx.notify();
            }))
            .child(
                canvas(
                    move |bounds, _window, cx| {
                        me.update(cx, |this, cx| this.on_terminal_bounds(bounds, cx))
                            .ok();
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(grid);

        if let Some((r, c)) = cursor {
            let (w, h, dy) = match cursor_style.as_str() {
                "bar" => (2.0, cell_h, 0.0),
                "underline" => (cell_w, 2.0, cell_h - 2.0),
                _ => (cell_w, cell_h, 0.0),
            };
            body = body.child(
                div()
                    .absolute()
                    .left(px(c as f32 * cell_w))
                    .top(px(r as f32 * cell_h + dy))
                    .w(px(w))
                    .h(px(h))
                    .when(focused, |d| d.bg(hsla_of(CURSOR)).opacity(0.75))
                    .when(!focused, |d| d.border_1().border_color(hsla_of(CURSOR))),
            );
        }
        if scrolled > 0 {
            body = body.child(
                div()
                    .absolute()
                    .right_2()
                    .top_1()
                    .px_2()
                    .py_0p5()
                    .rounded_md()
                    .bg(theme.secondary)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("scrolled back {scrolled} lines")),
            );
        }
        if exited {
            body = body.child(
                div()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.secondary)
                    .text_sm()
                    .text_color(theme.warning)
                    .child("Process exited. Press Enter to start a new shell."),
            );
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(hsla_of(DEFAULT_BG))
            .border_t_1()
            .border_color(theme.border)
            .child({
                let mut strip = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_hidden();
                for (id, title, active) in self.terminal_tab_list() {
                    let ids = (id as usize) * 10;
                    strip = strip.child(
                        div()
                            .id(("term-tab", id as usize))
                            .flex()
                            .items_center()
                            .gap_1()
                            .h(px(22.))
                            .pl_2()
                            .pr_0p5()
                            .rounded_md()
                            .text_xs()
                            .cursor_pointer()
                            .when(active, |d| {
                                d.bg(theme.list_active).text_color(theme.foreground)
                            })
                            .when(!active, |d| {
                                d.text_color(theme.muted_foreground)
                                    .hover(|d| d.bg(theme.list_hover))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.switch_terminal(id, window, cx)
                            }))
                            .on_mouse_up(
                                MouseButton::Middle,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_terminal(id, window, cx)
                                }),
                            )
                            .child(title)
                            .child(
                                crate::widgets::icon_button(
                                    ("term-close", ids),
                                    gpui_kit::assets::IconName::X,
                                    "Close terminal",
                                )
                                .xsmall()
                                .on_click(cx.listener(
                                    move |this, _, window, cx| this.close_terminal(id, window, cx),
                                )),
                            ),
                    );
                }
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .child(strip)
                    .child(
                        crate::widgets::icon_button(
                            "term-new",
                            gpui_kit::assets::IconName::Plus,
                            "New terminal (Ctrl+Shift+T)",
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.new_terminal_tab(window, cx)),
                        ),
                    )
                    .child(
                        crate::widgets::icon_button(
                            "term-find",
                            gpui_kit::assets::IconName::Search,
                            "Search the output (Ctrl+Shift+F)",
                        )
                        .selected(self.term_search.is_some())
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.term_search.is_some() {
                                this.close_term_search(window, cx);
                            } else {
                                this.open_term_search(window, cx);
                            }
                        })),
                    )
                    .child(
                        Button::new("term-hide")
                            .ghost()
                            .xsmall()
                            .label("Hide")
                            .on_click(cx.listener(|this, _, _w, cx| {
                                this.show_terminal = false;
                                cx.notify();
                            })),
                    )
            })
            .children(self.term_search.as_ref().map(|search| {
                let status = if search.matches.is_empty() {
                    if self.term_search_input.read(cx).value().is_empty() {
                        String::new()
                    } else {
                        "No matches".to_string()
                    }
                } else {
                    format!("{} of {}", search.current + 1, search.matches.len())
                };
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .pb_1()
                    .child(div().flex_1().child(Input::new(&self.term_search_input)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .min_w(px(64.))
                            .child(status),
                    )
                    .child(
                        crate::widgets::icon_button(
                            "term-prev",
                            gpui_kit::assets::IconName::ChevronUp,
                            "Previous match",
                        )
                        .on_click(cx.listener(|this, _, _w, cx| this.step_term_search(false, cx))),
                    )
                    .child(
                        crate::widgets::icon_button(
                            "term-next",
                            gpui_kit::assets::IconName::ChevronDown,
                            "Next match",
                        )
                        .on_click(cx.listener(|this, _, _w, cx| this.step_term_search(true, cx))),
                    )
                    .child(
                        crate::widgets::icon_button(
                            "term-find-close",
                            gpui_kit::assets::IconName::X,
                            "Close search",
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.close_term_search(window, cx)),
                        ),
                    )
            }))
            .child(div().flex_1().min_h_0().px_2().pb_1().child(body))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terminal::Cell;

    #[core::prelude::v1::test]
    fn finds_matches_case_insensitively_per_line() {
        let lines: Vec<String> = ["Error: boom", "ok", "an ERROR and another error", ""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let m = find_matches(&lines, "error");
        let got: Vec<_> = m.iter().map(|m| (m.line, m.col, m.len)).collect();
        assert_eq!(got, [(0, 0, 5), (2, 3, 5), (2, 21, 5)]);
        assert!(find_matches(&lines, "").is_empty());
        assert!(find_matches(&lines, "zzz").is_empty());
        // Wide characters before the match count as one column each.
        let wide = vec!["日本 x".to_string()];
        assert_eq!(find_matches(&wide, "x")[0].col, 3);
    }

    fn cell(text: &str, style: Style) -> Cell {
        Cell {
            text: text.into(),
            wide: false,
            continuation: false,
            style,
        }
    }

    fn snap(rows: Vec<Vec<Cell>>) -> Snapshot {
        Snapshot {
            rows,
            cursor: (0, 0),
            cursor_visible: true,
            scrolled: 0,
            history: 0,
        }
    }

    #[core::prelude::v1::test]
    fn palette_colors() {
        assert_eq!(indexed_color(1), 0xf0707a);
        assert_eq!(indexed_color(16), 0x000000);
        assert_eq!(indexed_color(21), 0x0000ff);
        assert_eq!(indexed_color(196), 0xff0000);
        assert_eq!(indexed_color(231), 0xffffff);
        assert_eq!(indexed_color(232), 0x080808);
        assert_eq!(indexed_color(255), 0xeeeeee);
    }

    #[core::prelude::v1::test]
    fn inverse_selection_and_dim() {
        let plain = Style::default();
        assert_eq!(resolve(&plain, false), (DEFAULT_FG, None));
        assert_eq!(resolve(&plain, true), (DEFAULT_FG, Some(SELECTION_BG)));
        let inv = Style {
            inverse: true,
            ..Style::default()
        };
        assert_eq!(resolve(&inv, false), (DEFAULT_BG, Some(DEFAULT_FG)));
        let red_bg = Style {
            bg: Color::Indexed(1),
            fg: Color::Rgb(1, 2, 3),
            inverse: true,
            ..Style::default()
        };
        assert_eq!(resolve(&red_bg, false), (0xf0707a, Some(0x010203)));
        let faint = Style {
            dim: true,
            ..Style::default()
        };
        assert_ne!(resolve(&faint, false).0, DEFAULT_FG);
    }

    #[core::prelude::v1::test]
    fn spans_group_by_style_and_count_wide_cells() {
        let red_style = Style {
            fg: Color::Indexed(1),
            ..Style::default()
        };
        let mut wide = cell("日", Style::default());
        wide.wide = true;
        let mut cont = cell("", Style::default());
        cont.continuation = true;
        let rows = vec![vec![
            cell("a", Style::default()),
            cell("b", Style::default()),
            cell("c", red_style),
            cell("", Style::default()),
            wide,
            cont,
        ]];
        let spans = build_rows(&snap(rows), None).remove(0);
        assert_eq!(spans.len(), 3);
        assert_eq!((spans[0].text.as_str(), spans[0].cells), ("ab", 2));
        assert_eq!((spans[1].text.as_str(), spans[1].fg), ("c", 0xf0707a));
        // blank cell + wide char (2 cells) share the default look.
        assert_eq!((spans[2].text.as_str(), spans[2].cells), (" 日", 3));
    }

    #[core::prelude::v1::test]
    fn selection_highlights_cells_across_rows() {
        let row = || {
            (0..3)
                .map(|_| cell("x", Style::default()))
                .collect::<Vec<_>>()
        };
        let sel = Selection {
            anchor: (1, 1),
            head: (0, 2),
        };
        let rows = build_rows(&snap(vec![row(), row()]), Some(sel));
        // Row 0: col 2 selected; row 1: cols 0..=1 selected.
        assert_eq!(rows[0].iter().map(|s| s.cells).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(rows[0][1].bg, Some(SELECTION_BG));
        assert_eq!(rows[1][0].bg, Some(SELECTION_BG));
        assert_eq!(rows[1][0].cells, 2);
        assert_eq!(rows[1][1].bg, None);
    }
}
