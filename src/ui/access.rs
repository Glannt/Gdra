//! Tells UI Automation what is in a window: the nodes of the last pass become an AccessKit tree. Nothing is built before
//! a screen reader (or a test) asks.
use super::core::{Id, Key, Node, Role};
use accesskit::{Action, ActionHandler, ActionRequest, ActivationHandler, Affine, NodeId, Rect, Role as To, Toggled, TreeId, TreeInfo, TreeUpdate};
use std::collections::HashSet;
use windows::Win32::{Foundation::{HWND, LPARAM, WPARAM}, UI::WindowsAndMessaging::{PostMessageW, WM_APP}};

/// From UI Automation, on its own threads: `wparam` = the node, `lparam` = one of the constants below.
pub const WM_ACTION: u32 = WM_APP + 1;
const PRESS: isize = 0;
const FOCUS: isize = 1;
const LESS: isize = 2;
const MORE: isize = 3;

pub enum Act { Press, Focus, Key(Key) }

pub fn act(lparam: LPARAM) -> Act {
    match lparam.0 { FOCUS => Act::Focus, LESS => Act::Key(Key::Left), MORE => Act::Key(Key::Right), _ => Act::Press }
}

/// Not a pointer to us: Windows checks the handle on every call, so a window that is gone does no harm.
pub struct Sender(isize);
impl Sender { pub fn new(window: HWND) -> Self { Self(window.0 as isize) } }

impl ActionHandler for Sender {
    fn do_action(&mut self, r: ActionRequest) {
        let what = match r.action { Action::Click | Action::Expand | Action::Collapse => PRESS, Action::Focus => FOCUS, Action::Decrement => LESS, Action::Increment => MORE, _ => return };
        // SAFETY: posting two numbers.
        unsafe { let _ = PostMessageW(Some(HWND(self.0 as _)), WM_ACTION, WPARAM(r.target_node.0 as usize), LPARAM(what)); }
    }
}

/// The tree for whoever asks first.
pub struct First(pub Option<TreeUpdate>);
impl ActivationHandler for First {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> { self.0.take() }
}

const WINDOW: NodeId = NodeId(0);

/// `scale`: pixels for one DIP. A node belongs to the last group, list or row before it that it lies in.
pub fn tree(nodes: &[Node], focus: Option<Id>, scale: f32, title: &str) -> TreeUpdate {
    let mut root = accesskit::Node::new(To::Window);
    root.set_label(title);
    root.set_transform(Affine::scale(scale as f64));
    let mut out = vec![(WINDOW, root)];
    // Open containers: place in `out`, and the node it came from.
    let mut open: Vec<(usize, &Node)> = Vec::new();
    let mut seen = HashSet::new();
    for n in nodes.iter().filter(|n| speaks(n)) {
        if !seen.insert(n.id) { continue; }
        while open.pop_if(|(_, o)| o.rect.intersect(n.rect) != n.rect).is_some() {}
        let id = NodeId(n.id.0);
        out[open.last().map_or(0, |o| o.0)].1.push_child(id);
        if matches!(n.role, Role::Group | Role::List | Role::ListItem) { open.push((out.len(), n)); }
        out.push((id, convert(n)));
        // A list row is called what is written on it.
        if n.role == Role::Text && let Some((row, _)) = open.iter().rev().find(|o| o.1.role == Role::ListItem) {
            let row = &mut out[*row].1;
            let name = match row.label() { Some(before) => format!("{before}, {}", n.name), None => n.name.clone() };
            row.set_label(name);
        }
    }
    let focus = focus.map(|f| NodeId(f.0)).filter(|f| out.iter().any(|(id, _)| id == f)).unwrap_or(WINDOW);
    TreeUpdate { nodes: out, tree: Some(TreeInfo::new(WINDOW)), tree_id: TreeId::ROOT, focus }
}

/// Cards without a name, scroll bars, and icons that are drawn as text say nothing.
fn speaks(n: &Node) -> bool {
    match n.role {
        Role::Thumb => false,
        Role::Text => n.name.chars().any(|c| !('\u{E000}'..='\u{F8FF}').contains(&c)),
        Role::Group => !n.name.is_empty(),
        _ => true,
    }
}

fn convert(n: &Node) -> accesskit::Node {
    let mut a = accesskit::Node::new(match n.role {
        Role::Text => To::Label,
        Role::Heading => To::Heading,
        Role::Image => To::Image,
        Role::Group | Role::Thumb => To::Group,
        Role::Progress => To::ProgressIndicator,
        Role::Button => To::Button,
        Role::Switch => To::Switch,
        Role::CheckBox => To::CheckBox,
        Role::Radio => To::RadioButton,
        Role::Choice => To::ComboBox,
        Role::Slider => To::Slider,
        Role::Field => To::TextInput,
        Role::Tab => To::Tab,
        Role::List => To::ListBox,
        Role::ListItem => To::ListBoxOption,
    });
    // What is scrolled away can be read and focused, but lies nowhere, so that it does not cover what shows there.
    let r = n.shown;
    a.set_bounds(Rect { x0: r.x as f64, y0: r.y as f64, x1: r.right() as f64, y1: r.bottom() as f64 });
    // AccessKit takes the words of a label from its value.
    if n.role == Role::Text { a.set_value(n.name.as_str()); return a; }
    if !n.name.is_empty() { a.set_label(n.name.as_str()); }
    if !n.value.is_empty() { if matches!(n.role, Role::Group | Role::Tab) { a.set_description(n.value.as_str()); } else { a.set_value(n.value.as_str()); } }
    if n.role == Role::Progress && let Some(done) = n.value.strip_suffix('%').and_then(|v| v.parse().ok()) {
        a.set_numeric_value(done); a.set_min_numeric_value(0.0); a.set_max_numeric_value(100.0);
    }
    match (n.role, n.checked) {
        (Role::Tab | Role::ListItem, Some(on)) => a.set_selected(on),
        (Role::Button, Some(open)) => a.set_expanded(open),
        (Role::Choice, _) => a.set_expanded(false), // its menu speaks for itself while it is open
        (_, Some(on)) => a.set_toggled(if on { Toggled::True } else { Toggled::False }),
        _ => {}
    }
    if !n.enabled { a.set_disabled(); return a; }
    if n.role.takes_focus() { a.add_action(Action::Focus); }
    if n.role == Role::Slider { a.add_action(Action::Increment); a.add_action(Action::Decrement); }
    else if n.role.takes_pointer() && n.role != Role::List { a.add_action(Action::Click); }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::{canvas::Rect as Box_, core::{Env, Event, Ui, UiState}, i18n::Lang, text::{Align, Overflow, Style, TextEngine}, theme, widgets::*};

    fn of(view: &mut dyn FnMut(&mut Ui)) -> TreeUpdate {
        let text = TextEngine::new().unwrap();
        let mut s = UiState::default();
        s.handle(Env { text: &text, theme: &theme::DARK, lang: Lang::En, scale: 1.0 }, (400.0, 300.0), Event::None, view);
        tree(s.nodes(), None, 1.5, "Gdra")
    }
    fn find(t: &TreeUpdate, role: To) -> Vec<&accesskit::Node> { t.nodes.iter().map(|n| &n.1).filter(|n| n.role() == role).collect() }

    #[test]
    fn a_list_row_is_called_what_is_written_on_it() {
        let t = of(&mut |ui| {
            virtual_list(ui, Id::new("l"), Box_::new(0.0, 0.0, 300.0, 200.0), "Images", &List { count: 3, height: 48.0, selected: Some(1) }, &mut |ui, i, r, _| {
                label(ui, r.at_left(16.0, 16.0), "\u{EB9F}", Style::Icon, Align::Left, Overflow::End, theme::DARK.text);
                label(ui, r.cut_left(20.0).at_left(100.0, 20.0), &format!("photo {i}.png"), Style::Body, Align::Left, Overflow::End, theme::DARK.text);
                label(ui, r.at_right(80.0, 20.0), "Waiting", Style::Body, Align::Left, Overflow::End, theme::DARK.text);
            });
        });
        let rows = find(&t, To::ListBoxOption);
        assert_eq!(rows.iter().map(|r| r.label().unwrap()).collect::<Vec<_>>(), ["photo 0.png, Waiting", "photo 1.png, Waiting", "photo 2.png, Waiting"]);
        assert_eq!(rows.iter().map(|r| r.is_selected()).collect::<Vec<_>>(), [Some(false), Some(true), Some(false)]);
        let list = find(&t, To::ListBox);
        assert_eq!((list[0].label(), list[0].children().len()), (Some("Images"), 3), "rows are in the list");
        assert_eq!(t.nodes[0].1.children().len(), 1, "and the list is in the window");
    }

    #[test]
    fn a_progress_bar_says_how_far_it_is() {
        for (done, said, number) in [(0.0, "0%", 0.0), (0.43, "43%", 43.0), (0.29, "29%", 29.0), (0.999, "99%", 99.0), (1.0, "100%", 100.0), (1.2, "100%", 100.0)] {
            let t = of(&mut |ui| { let r = ui.row(4.0); progress(ui, r, "Job", done); });
            let bar = find(&t, To::ProgressIndicator)[0];
            assert_eq!((bar.label(), bar.value(), bar.numeric_value(), bar.min_numeric_value(), bar.max_numeric_value()), (Some("Job"), Some(said), Some(number), Some(0.0), Some(100.0)));
        }
    }

    #[test]
    fn a_control_is_in_its_row_and_says_its_state() {
        let t = of(&mut |ui| ui.card(Id::new("card"), &mut |ui| {
            for (id, on) in [("a", true), ("b", false)] {
                let row = Row { name: id, help: "Help", ..Row::default() };
                ui.enabled(on, &mut |ui| setting_row(ui, Id::new(id), &row, 100.0, &mut |ui, r| { switch(ui, Id::new(id).at(0), r, id, on); }));
            }
        }));
        let switches = find(&t, To::Switch);
        assert_eq!(switches.iter().map(|s| (s.label(), s.toggled(), s.is_disabled(), s.supports_action(Action::Click))).collect::<Vec<_>>(),
            [(Some("a"), Some(Toggled::True), false, true), (Some("b"), Some(Toggled::False), true, false)]);
        let rows = find(&t, To::Group);
        assert_eq!(rows.iter().map(|r| (r.label(), r.description(), r.children().len())).collect::<Vec<_>>(), [(Some("a"), Some("Help"), 1), (Some("b"), Some("Help"), 1)]);
        assert_eq!(t.nodes[0].1.children().len(), 2, "the card has no name and is left out");
    }
}
