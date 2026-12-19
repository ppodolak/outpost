//! Normal-mode bindings (ADR-0008): one action table, defaults, and user
//! overrides from config. Key handling, which-key hints, the help overlay
//! and the palette's action entries all read the same `Keymap`.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use outpost_core::model::Presence;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Activity,
    Chat,
    Desk,
    Analytics,
}

/// Which tickets the Desk list shows.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeskView {
    /// Open and snoozed.
    #[default]
    All,
    Mine,
    Unassigned,
    Snoozed,
    Tag(String),
    Inbox(String),
}

impl DeskView {
    pub fn label(&self) -> String {
        match self {
            DeskView::All => "all".into(),
            DeskView::Mine => "mine".into(),
            DeskView::Unassigned => "unassigned".into(),
            DeskView::Snoozed => "snoozed".into(),
            DeskView::Tag(t) => format!("#{t}"),
            DeskView::Inbox(i) => i.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// `g x`: the links in the selected message (or ticket), to open one.
    OpenLinks,
    OpenUrl(String),
    /// Desk: the next of all / mine / unassigned / snoozed.
    NextDeskView,
    /// Desk: show or hide the customer beside the ticket.
    ToggleCustomer,
    /// Desk: reply with a saved reply.
    SavedReply(String),
    /// Every conversation and Activity item marked read.
    ReadAll,
    /// The threads you follow.
    ShowThreads,
    SetDeskView(DeskView),
    /// `g v`: the conversation in Inbox's web app, to start or join its call.
    JoinCall,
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
    /// Desk: mark or unmark the selected conversation for a bulk action.
    ToggleMark,
    Insert,
    ReplyInThread,
    CommandLine,
    Palette,
    Help,
    Search,
    EditMessage,
    DeleteMessage,
    TogglePin,
    RemindMessage,
    ShowPins,
    DeskNote,
    DeskReplyAll,
    DeskForward,
    DeskNew,
    TicketTags,
    SwitchProfile(String),
    AskAi,
    Suspend,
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
    /// Run a saved search (`[searches]`).
    RunSearch(String),
    /// Run a `:` command line, e.g. from the palette.
    Command(String),
    MarkRead,
    /// Show how to upgrade to the newer release.
    ShowUpgrade,
    OpenChannel(usize),
    OpenTicket(usize),
}

/// Every bindable action: config name, action, help text.
static ACTIONS: &[(&str, Action, &str)] = &[
    ("down", Action::Down, "down"),
    ("up", Action::Up, "up"),
    ("top", Action::Top, "first"),
    ("bottom", Action::Bottom, "last / follow new"),
    ("page-down", Action::PageDown, "page down"),
    ("page-up", Action::PageUp, "page up"),
    ("focus-left", Action::FocusLeft, "focus left pane"),
    ("focus-right", Action::FocusRight, "focus right pane"),
    ("cycle-focus", Action::CycleFocus, "cycle panes"),
    ("open", Action::Open, "open / jump / thread"),
    ("back", Action::Back, "close / back"),
    (
        "toggle-mark",
        Action::ToggleMark,
        "Desk: mark for a bulk action",
    ),
    ("insert", Action::Insert, "write a message"),
    (
        "reply-thread",
        Action::ReplyInThread,
        "reply in thread (Desk: reply by email)",
    ),
    ("command-line", Action::CommandLine, "command line"),
    ("palette", Action::Palette, "command palette"),
    ("help", Action::Help, "help"),
    ("search", Action::Search, "search messages"),
    (
        "open-attachment",
        Action::OpenAttachment,
        "open attachment / image",
    ),
    (
        "save-attachment",
        Action::SaveAttachment,
        "save attachment to Downloads",
    ),
    ("quit", Action::Quit, "close pane / quit"),
    ("suspend", Action::Suspend, "suspend to shell (fg resumes)"),
    ("tab-activity", Action::GoTab(Tab::Activity), "Activity tab"),
    ("tab-chat", Action::GoTab(Tab::Chat), "Chat tab"),
    ("tab-desk", Action::GoTab(Tab::Desk), "Desk tab"),
    (
        "open-links",
        Action::OpenLinks,
        "open a link in the message",
    ),
    (
        "join-call",
        Action::JoinCall,
        "start or join a call (in the browser)",
    ),
    (
        "tab-analytics",
        Action::GoTab(Tab::Analytics),
        "Analytics tab",
    ),
    (
        "desk-view",
        Action::NextDeskView,
        "Desk: all / mine / unassigned / snoozed",
    ),
    (
        "customer-panel",
        Action::ToggleCustomer,
        "Desk: show or hide the customer",
    ),
    ("threads", Action::ShowThreads, "threads you follow"),
    ("next-tab", Action::NextTab, "next tab"),
    ("prev-tab", Action::PrevTab, "previous tab"),
    ("next-unread", Action::NextUnread, "next unread"),
    ("prev-unread", Action::PrevUnread, "previous unread"),
    ("react", Action::React, "react"),
    (
        "edit-message",
        Action::EditMessage,
        "edit your message (Up in an empty composer: last one)",
    ),
    (
        "delete-message",
        Action::DeleteMessage,
        "delete your message",
    ),
    ("toggle-pin", Action::TogglePin, "pin / unpin"),
    (
        "remind-message",
        Action::RemindMessage,
        "remind me about this message",
    ),
    ("show-pins", Action::ShowPins, "pinned messages"),
    ("desk-note", Action::DeskNote, "Desk: internal note"),
    ("desk-reply-all", Action::DeskReplyAll, "Desk: reply to all"),
    (
        "desk-forward",
        Action::DeskForward,
        "Desk: forward the last email",
    ),
    ("desk-new", Action::DeskNew, "Desk: new email"),
    ("ticket-tags", Action::TicketTags, "Desk: tags"),
    ("ticket-close", Action::TicketClose, "close ticket"),
    ("ticket-snooze", Action::TicketSnooze, "snooze ticket"),
    ("ticket-reopen", Action::TicketReopen, "reopen ticket"),
    (
        "ticket-assign-me",
        Action::TicketAssignMe,
        "assign ticket to me",
    ),
];

/// Default Normal-mode keys (ADR-0008): key sequence, action name.
static DEFAULTS: &[(&str, &str)] = &[
    ("j", "down"),
    ("down", "down"),
    ("k", "up"),
    ("up", "up"),
    ("g g", "top"),
    ("G", "bottom"),
    ("ctrl-d", "page-down"),
    ("ctrl-u", "page-up"),
    ("h", "focus-left"),
    ("l", "focus-right"),
    ("tab", "cycle-focus"),
    ("enter", "open"),
    ("esc", "back"),
    ("x", "toggle-mark"),
    ("i", "insert"),
    ("a", "insert"),
    ("r", "reply-thread"),
    (":", "command-line"),
    ("ctrl-k", "palette"),
    ("?", "help"),
    ("/", "search"),
    ("o", "open-attachment"),
    ("D", "save-attachment"),
    ("q", "quit"),
    ("ctrl-z", "suspend"),
    ("1", "tab-activity"),
    ("2", "tab-chat"),
    ("3", "tab-desk"),
    ("4", "tab-analytics"),
    ("g t", "next-tab"),
    ("g T", "prev-tab"),
    ("g a", "tab-activity"),
    ("g c", "tab-chat"),
    ("g d", "tab-desk"),
    ("g n", "tab-analytics"),
    ("g x", "open-links"),
    ("g r", "threads"),
    ("g v", "join-call"),
    ("] u", "next-unread"),
    ("[ u", "prev-unread"),
    ("+", "react"),
    ("e", "edit-message"),
    ("d d", "delete-message"),
    ("p", "toggle-pin"),
    ("m", "remind-message"),
    ("g p", "show-pins"),
    ("n", "desk-note"),
    ("R", "desk-reply-all"),
    ("F", "desk-forward"),
    ("v", "desk-view"),
    ("I", "customer-panel"),
    ("N", "desk-new"),
    ("t", "ticket-tags"),
    ("c", "ticket-close"),
    ("s", "ticket-snooze"),
    ("O", "ticket-reopen"),
    ("A", "ticket-assign-me"),
];

fn named(name: &str) -> Option<&'static (&'static str, Action, &'static str)> {
    ACTIONS.iter().find(|(n, _, _)| *n == name)
}

#[derive(Debug, Clone)]
pub struct Binding {
    /// Space-separated key names, e.g. "g g", "ctrl-k", "] u".
    pub keys: String,
    pub action: Action,
    pub help: &'static str,
}

#[derive(Debug, Clone)]
pub struct Keymap {
    pub bindings: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::with_overrides(&Default::default()).expect("default keymap is valid")
    }
}

impl Keymap {
    /// Defaults with the `[keys]` section of config.toml applied:
    /// `"<keys>" = "<action>"`, or `"none"` to unbind.
    pub fn with_overrides(
        overrides: &std::collections::BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let bind = |keys: &str, name: &str| -> Result<Binding, String> {
            let (_, action, help) = named(name).ok_or_else(|| {
                let names: Vec<&str> = ACTIONS.iter().map(|(n, _, _)| *n).collect();
                format!(
                    "[keys] \"{keys}\": unknown action `{name}`; known: {}",
                    names.join(", ")
                )
            })?;
            Ok(Binding {
                keys: keys.to_owned(),
                action: action.clone(),
                help,
            })
        };
        let mut bindings = DEFAULTS
            .iter()
            .map(|(k, n)| bind(k, n))
            .collect::<Result<Vec<_>, _>>()?;
        for (raw, name) in overrides {
            let keys = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            bindings.retain(|b| b.keys != keys);
            if name != "none" {
                bindings.push(bind(&keys, name)?);
            }
        }
        // A sequence that is also a prefix of another could never complete.
        for a in &bindings {
            let prefix = format!("{} ", a.keys);
            if let Some(b) = bindings.iter().find(|b| b.keys.starts_with(&prefix)) {
                return Err(format!(
                    "[keys]: \"{}\" blocks \"{}\"; unbind one with \"none\"",
                    a.keys, b.keys
                ));
            }
        }
        Ok(Self { bindings })
    }

    pub fn lookup(&self, sequence: &str) -> Lookup<'_> {
        if let Some(found) = self.bindings.iter().find(|b| b.keys == sequence) {
            return Lookup::Action(found.action.clone());
        }
        let prefix = format!("{sequence} ");
        let next: Vec<&Binding> = self
            .bindings
            .iter()
            .filter(|b| b.keys.starts_with(&prefix))
            .collect();
        if next.is_empty() {
            Lookup::None
        } else {
            Lookup::Pending(next)
        }
    }
}

pub fn key_name(k: &KeyEvent) -> Option<String> {
    let base = match k.code {
        KeyCode::Char(' ') => "space".into(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect()
    }

    #[test]
    fn defaults_sequences_and_prefixes() {
        let k = Keymap::default();
        assert!(matches!(k.lookup("j"), Lookup::Action(Action::Down)));
        assert!(matches!(k.lookup("g"), Lookup::Pending(v) if v.len() == 11));
        assert!(matches!(k.lookup("g g"), Lookup::Action(Action::Top)));
        assert!(matches!(k.lookup("z"), Lookup::None));
        let mut seen = std::collections::HashSet::new();
        assert!(
            k.bindings.iter().all(|b| seen.insert(b.keys.clone())),
            "duplicate default key"
        );
    }

    #[test]
    fn overrides_rebind_unbind_and_report_errors() {
        let k = Keymap::with_overrides(&map(&[
            ("ctrl-p", "palette"),
            ("q", "none"),
            ("space  f", "search"),
        ]))
        .unwrap();
        assert!(matches!(
            k.lookup("ctrl-p"),
            Lookup::Action(Action::Palette)
        ));
        assert!(matches!(k.lookup("q"), Lookup::None));
        assert!(matches!(
            k.lookup("space f"),
            Lookup::Action(Action::Search)
        ));
        let err = Keymap::with_overrides(&map(&[("x", "explode")])).unwrap_err();
        assert!(err.contains("unknown action `explode`"), "{err}");
        let err = Keymap::with_overrides(&map(&[("g", "help")])).unwrap_err();
        assert!(err.contains("blocks"), "{err}");
    }

    #[test]
    fn ctrl_names() {
        let k = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert_eq!(key_name(&k).as_deref(), Some("ctrl-k"));
    }
}
