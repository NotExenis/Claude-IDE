//! Where the movable panels sit. The editor is always in the middle; the side bar, the chat
//! and the terminal each go left of it, right of it or below it. Panels in the same place
//! share it in a fixed order (top to bottom at a side, left to right at the bottom).

/// A panel the user can move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Sidebar,
    Chat,
    Terminal,
}

pub const PANELS: [Panel; 3] = [Panel::Sidebar, Panel::Chat, Panel::Terminal];

/// A place a panel can be docked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dock {
    Left,
    Right,
    Bottom,
}

/// Setting that stores the order of the panels (comma separated names).
pub const ORDER_SETTING: &str = "panel_order";

impl Dock {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "bottom" => Some(Self::Bottom),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Bottom => "Bottom",
        }
    }
}

impl Panel {
    /// The setting that stores where this panel is.
    pub fn setting(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar_side",
            Self::Chat => "chat_dock",
            Self::Terminal => "terminal_dock",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::Chat => "chat",
            Self::Terminal => "terminal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        PANELS.into_iter().find(|p| p.name() == s.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sidebar => "Side bar",
            Self::Chat => "Chat",
            Self::Terminal => "Terminal",
        }
    }
}

/// Where each panel is, and their order inside a shared place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub sidebar: Dock,
    pub chat: Dock,
    pub terminal: Dock,
    /// All three panels, first = outermost / top / left within a place.
    pub order: [Panel; 3],
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            sidebar: Dock::Left,
            chat: Dock::Right,
            terminal: Dock::Bottom,
            order: PANELS,
        }
    }
}

impl Layout {
    /// Reads the stored settings; bad or missing values fall back to the defaults.
    pub fn from_values(sidebar: &str, chat: &str, terminal: &str, order: &str) -> Self {
        let d = Self::default();
        let mut seen: Vec<Panel> = Vec::new();
        for p in order.split(',').filter_map(Panel::parse) {
            if !seen.contains(&p) {
                seen.push(p);
            }
        }
        for p in PANELS {
            if !seen.contains(&p) {
                seen.push(p);
            }
        }
        Self {
            sidebar: Dock::parse(sidebar).unwrap_or(d.sidebar),
            chat: Dock::parse(chat).unwrap_or(d.chat),
            terminal: Dock::parse(terminal).unwrap_or(d.terminal),
            order: [seen[0], seen[1], seen[2]],
        }
    }

    /// The order as stored in `ORDER_SETTING`.
    pub fn order_value(&self) -> String {
        self.order.map(Panel::name).join(",")
    }

    pub fn dock_of(&self, p: Panel) -> Dock {
        match p {
            Panel::Sidebar => self.sidebar,
            Panel::Chat => self.chat,
            Panel::Terminal => self.terminal,
        }
    }

    fn set_dock(&mut self, p: Panel, dock: Dock) {
        match p {
            Panel::Sidebar => self.sidebar = dock,
            Panel::Chat => self.chat = dock,
            Panel::Terminal => self.terminal = dock,
        }
    }

    /// The shown panels in `dock`, in drawing order.
    pub fn in_dock(&self, dock: Dock, shown: &[Panel]) -> Vec<Panel> {
        self.order
            .into_iter()
            .filter(|p| shown.contains(p) && self.dock_of(*p) == dock)
            .collect()
    }

    /// `a` takes `b`'s place and `b` takes `a`'s: their docks and their order swap.
    pub fn swap(&mut self, a: Panel, b: Panel) {
        if a == b {
            return;
        }
        let (da, db) = (self.dock_of(a), self.dock_of(b));
        self.set_dock(a, db);
        self.set_dock(b, da);
        let ia = self.order.iter().position(|p| *p == a);
        let ib = self.order.iter().position(|p| *p == b);
        if let (Some(ia), Some(ib)) = (ia, ib) {
            self.order.swap(ia, ib);
        }
    }

    /// Puts `p` in `dock`, after the panels already there.
    pub fn move_to(&mut self, p: Panel, dock: Dock) {
        self.set_dock(p, dock);
        let mut rest: Vec<Panel> = self.order.into_iter().filter(|x| *x != p).collect();
        rest.push(p);
        self.order = [rest[0], rest[1], rest[2]];
    }
}

/// Where a dragged panel would land if dropped now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// Move it to this side (after any panel already there).
    Edge(Dock),
    /// Swap places with this panel.
    Swap(Panel),
}

/// A plain rectangle (window pixels), so the hit test needs no UI types.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, (px, py): (f32, f32)) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

/// The target under the pointer: an edge of `area` when the pointer is within `edge`
/// pixels of it (the nearest edge wins in a corner), otherwise the shown panel under it,
/// unless that is the dragged panel itself.
pub fn pick_target(
    pointer: (f32, f32),
    area: Rect,
    panels: &[(Panel, Rect)],
    dragged: Panel,
    edge: f32,
) -> Option<DropTarget> {
    if !area.contains(pointer) {
        return None;
    }
    let (x, y) = pointer;
    let near = [
        (Dock::Left, x - area.x),
        (Dock::Right, area.x + area.w - x),
        (Dock::Bottom, area.y + area.h - y),
    ]
    .into_iter()
    .filter(|(_, d)| *d < edge)
    .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((dock, _)) = near {
        return Some(DropTarget::Edge(dock));
    }
    panels
        .iter()
        .find(|(p, r)| *p != dragged && r.contains(pointer))
        .map(|(p, _)| DropTarget::Swap(*p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn reads_settings_and_falls_back() {
        assert_eq!(Layout::from_values("", "", "", ""), Layout::default());
        let l = Layout::from_values("bottom", "left", "right", "terminal,chat");
        assert_eq!(
            (l.sidebar, l.chat, l.terminal),
            (Dock::Bottom, Dock::Left, Dock::Right)
        );
        assert_eq!(l.order, [Panel::Terminal, Panel::Chat, Panel::Sidebar]);
        let l = Layout::from_values("up", "x", "", "chat,chat,nope");
        assert_eq!(l.sidebar, Dock::Left);
        assert_eq!(l.order, [Panel::Chat, Panel::Sidebar, Panel::Terminal]);
        assert_eq!(
            Layout::from_values("", "", "", &l.order_value()).order,
            l.order
        );
        for d in [Dock::Left, Dock::Right, Dock::Bottom] {
            assert_eq!(Dock::parse(d.as_str()), Some(d));
        }
    }

    #[core::prelude::v1::test]
    fn swapping_exchanges_place_and_order() {
        let mut l = Layout::default();
        // Chat dropped on the side bar: chat goes left, side bar goes right.
        l.swap(Panel::Chat, Panel::Sidebar);
        assert_eq!((l.chat, l.sidebar), (Dock::Left, Dock::Right));
        assert_eq!(l.order[0], Panel::Chat);
        // Two panels sharing a place keep their slots when swapped.
        l.move_to(Panel::Terminal, Dock::Left);
        assert_eq!(
            l.in_dock(Dock::Left, &PANELS),
            [Panel::Chat, Panel::Terminal]
        );
        l.swap(Panel::Terminal, Panel::Chat);
        assert_eq!(
            l.in_dock(Dock::Left, &PANELS),
            [Panel::Terminal, Panel::Chat]
        );
        let before = l;
        l.swap(Panel::Chat, Panel::Chat);
        assert_eq!(l, before);
    }

    #[core::prelude::v1::test]
    fn moving_appends_and_hidden_panels_are_left_out() {
        let mut l = Layout::default();
        l.move_to(Panel::Sidebar, Dock::Bottom);
        assert_eq!(
            l.in_dock(Dock::Bottom, &PANELS),
            [Panel::Terminal, Panel::Sidebar]
        );
        assert_eq!(l.in_dock(Dock::Bottom, &[Panel::Sidebar]), [Panel::Sidebar]);
        assert!(l.in_dock(Dock::Left, &PANELS).is_empty());
    }

    #[core::prelude::v1::test]
    fn picks_edges_first_then_the_panel_under_the_pointer() {
        let area = Rect {
            x: 100.,
            y: 50.,
            w: 800.,
            h: 600.,
        };
        let chat = (
            Panel::Chat,
            Rect {
                x: 600.,
                y: 50.,
                w: 300.,
                h: 600.,
            },
        );
        let side = (
            Panel::Sidebar,
            Rect {
                x: 100.,
                y: 50.,
                w: 200.,
                h: 600.,
            },
        );
        let panels = [side, chat];
        let pick = |p| pick_target(p, area, &panels, Panel::Terminal, 36.);
        assert_eq!(pick((110., 300.)), Some(DropTarget::Edge(Dock::Left)));
        assert_eq!(pick((890., 300.)), Some(DropTarget::Edge(Dock::Right)));
        assert_eq!(pick((500., 640.)), Some(DropTarget::Edge(Dock::Bottom)));
        // In a corner the nearer edge wins.
        assert_eq!(pick((130., 645.)), Some(DropTarget::Edge(Dock::Bottom)));
        assert_eq!(pick((200., 300.)), Some(DropTarget::Swap(Panel::Sidebar)));
        assert_eq!(pick((700., 300.)), Some(DropTarget::Swap(Panel::Chat)));
        // Over the editor, or outside the area: nothing.
        assert_eq!(pick((450., 300.)), None);
        assert_eq!(pick((50., 300.)), None);
        // A panel is never a target for itself.
        assert_eq!(
            pick_target((700., 300.), area, &panels, Panel::Chat, 36.),
            None
        );
    }
}
