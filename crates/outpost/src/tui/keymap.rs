//! One table of Normal-mode bindings (ADR-0008). Key handling, which-key
//! hints, the help overlay and the palette's action entries all read it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use outpost_core::model::Presence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Activity,
    Chat,
    Desk,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Up,
    Down,
    Top,
    Bottom,
    PageUp,
    PageDown,
    FocusLeft,
    FocusRight,
    CycleFocus,
    Open,
    Back,
    Insert,
    ReplyInThread,
    CommandLine,
    Palette,
    Help,
    Search,
    OpenAttachment,
    SaveAttachment,
    Quit,
    GoTab(Tab),
    NextTab,
    PrevTab,
    NextUnread,
    PrevUnread,
    React,
    TicketClose,
    TicketSnooze,
    TicketReopen,
    TicketAssignMe,
    SetPresence(Presence),
    OpenChannel(usize),
    OpenTicket(usize),
}

pub struct Binding {
    /// Space-separated key names, e.g. "g g", "ctrl-k", "] u".
    pub keys: &'static str,
    pub action: Action,
    pub help: &'static str,
}

const fn b(keys: &'static str, action: Action, help: &'static str) -> Binding {
    Binding { keys, action, help }
}

pub static BINDINGS: &[Binding] = &[
    b("j", Action::Down, "down"),
    b("down", Action::Down, "down"),
    b("k", Action::Up, "up"),
    b("up", Action::Up, "up"),
    b("g g", Action::Top, "first"),
    b("G", Action::Bottom, "last / follow new"),
    b("ctrl-d", Action::PageDown, "page down"),
    b("ctrl-u", Action::PageUp, "page up"),
    b("h", Action::FocusLeft, "focus left pane"),
    b("l", Action::FocusRight, "focus right pane"),
    b("tab", Action::CycleFocus, "cycle panes"),
    b("enter", Action::Open, "open / jump / thread"),
    b("esc", Action::Back, "close / back"),
    b("i", Action::Insert, "write a message"),
    b("a", Action::Insert, "write a message"),
    b("r", Action::ReplyInThread, "reply in thread"),
    b(":", Action::CommandLine, "command line"),
    b("ctrl-k", Action::Palette, "command palette"),
    b("?", Action::Help, "help"),
    b("/", Action::Search, "search messages"),
    b("o", Action::OpenAttachment, "open attachment / image"),
    b("D", Action::SaveAttachment, "save attachment to Downloads"),
    b("q", Action::Quit, "close pane / quit"),
    b("1", Action::GoTab(Tab::Activity), "Activity tab"),
    b("2", Action::GoTab(Tab::Chat), "Chat tab"),
    b("3", Action::GoTab(Tab::Desk), "Desk tab"),
    b("g t", Action::NextTab, "next tab"),
    b("g T", Action::PrevTab, "previous tab"),
    b("g a", Action::GoTab(Tab::Activity), "go to Activity"),
    b("g c", Action::GoTab(Tab::Chat), "go to Chat"),
    b("g d", Action::GoTab(Tab::Desk), "go to Desk"),
    b("] u", Action::NextUnread, "next unread"),
    b("[ u", Action::PrevUnread, "previous unread"),
    b("+", Action::React, "react"),
    b("c", Action::TicketClose, "close ticket"),
    b("s", Action::TicketSnooze, "snooze ticket"),
    b("O", Action::TicketReopen, "reopen ticket"),
    b("A", Action::TicketAssignMe, "assign ticket to me"),
];

pub fn key_name(k: &KeyEvent) -> Option<String> {
    let base = match k.code {
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::BackTab => "backtab".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::PageUp => "pageup".into(),
        KeyCode::PageDown => "pagedown".into(),
        _ => return None,
    };
    Some(if k.modifiers.contains(KeyModifiers::CONTROL) {
        format!("ctrl-{base}")
    } else {
        base
    })
}

pub enum Lookup<'a> {
    Action(Action),
    /// A prefix of one or more bindings; these can follow.
    Pending(Vec<&'a Binding>),
    None,
}

pub fn lookup(sequence: &str) -> Lookup<'static> {
    if let Some(found) = BINDINGS.iter().find(|b| b.keys == sequence) {
        return Lookup::Action(found.action.clone());
    }
    let prefix = format!("{sequence} ");
    let next: Vec<&Binding> = BINDINGS
        .iter()
        .filter(|b| b.keys.starts_with(&prefix))
        .collect();
    if next.is_empty() {
        Lookup::None
    } else {
        Lookup::Pending(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequences_and_prefixes() {
        assert!(matches!(lookup("j"), Lookup::Action(Action::Down)));
        assert!(matches!(lookup("g"), Lookup::Pending(v) if v.len() == 6));
        assert!(matches!(lookup("g g"), Lookup::Action(Action::Top)));
        assert!(matches!(lookup("z"), Lookup::None));
    }

    #[test]
    fn no_binding_is_also_a_prefix_or_duplicate() {
        for a in BINDINGS {
            let prefix = format!("{} ", a.keys);
            assert!(
                !BINDINGS.iter().any(|b| b.keys.starts_with(&prefix)),
                "{} shadows a sequence",
                a.keys
            );
            assert_eq!(
                BINDINGS.iter().filter(|b| b.keys == a.keys).count(),
                1,
                "{} bound twice",
                a.keys
            );
        }
    }

    #[test]
    fn ctrl_names() {
        let k = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert_eq!(key_name(&k).as_deref(), Some("ctrl-k"));
    }
}
