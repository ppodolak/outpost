//! UI state and its update functions (ADR-0008). No terminal access here:
//! keys and backend events go in, backend commands come out.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use outpost_core::compose::Recipients;
use outpost_core::model::*;

use super::keymap::{self, Action, Binding, DeskView, Keymap, Lookup, Tab};

pub const REACTIONS: [&str; 8] = ["👍", "🎉", "😂", "👀", "🚀", "✅", "🙏", "🔥"];
const TYPING_FOR: Duration = Duration::from_secs(5);
const FLASH_FOR: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Command,
    Palette,
    React,
    Help,
    Search,
    Results,
    /// Choosing one of several attachments.
    Attach,
    Viewer,
    Preview,
    /// Waiting for y/n on a destructive action.
    Confirm,
    /// Choosing a ticket's tags.
    Tags,
}

/// Work the run loop does for the UI: file I/O and external programs.
#[derive(Debug, Clone)]
pub enum MediaRequest {
    OpenUrl(String),
    Save(Attachment),
    OpenExternal(Attachment),
    Preview(Attachment),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachAction {
    Open,
    Save,
}

pub struct Viewer {
    pub items: Vec<Attachment>,
    pub index: usize,
    pub paused: bool,
}

pub struct Preview {
    pub title: String,
    pub lang: String,
    pub text: String,
    pub scroll: usize,
}

#[derive(Debug, Clone)]
pub struct NotifySettings {
    pub enabled: bool,
    /// Minutes since midnight, local time; may wrap midnight.
    pub quiet: Option<(u32, u32)>,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            quiet: None,
        }
    }
}

fn now_secs() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn in_quiet_hours(window: (u32, u32)) -> bool {
    let t = jiff::ZonedDateTime::now();
    quiet_at(t.hour() as u32 * 60 + t.minute() as u32, window)
}

/// Whether `minute` (since midnight) falls in a window that may wrap midnight.
fn quiet_at(minute: u32, (start, end): (u32, u32)) -> bool {
    if start <= end {
        minute >= start && minute < end
    } else {
        minute >= start || minute < end
    }
}

/// A Desk reply or note being written in `$EDITOR`.
#[derive(Debug, Clone)]
pub struct DeskCompose {
    pub ticket_id: Id,
    pub note: bool,
    /// Forwarding this email instead of replying.
    pub forward: Option<Id>,
    /// A new email (no conversation yet): From and Subject are in the editor.
    pub new_email: bool,
    /// Email gets a To/Cc/Bcc header; live chat and SMS are just the text.
    pub channel: outpost_core::model::TicketChannel,
    /// Recipients the header block started with.
    pub defaults: Recipients,
}

impl DeskCompose {
    fn draft_key(&self) -> String {
        match &self.forward {
            _ if self.new_email => "desk/new".into(),
            Some(_) => format!("desk/{}/forward", self.ticket_id),
            None => format!("desk/{}/{}", self.ticket_id, self.note),
        }
    }
}

/// The files a terminal pastes for a drag and drop: one or more paths,
/// space-separated, each quoted or backslash-escaped, or `file://` URLs.
/// `None` unless every word is an existing absolute file.
pub fn dropped_files(text: &str) -> Option<Vec<PathBuf>> {
    let mut words = vec![];
    let (mut cur, mut quote, mut chars) = (String::new(), None, text.trim().chars());
    while let Some(c) = chars.next() {
        match (c, quote) {
            // `\ ` escapes on Unix; on Windows `\` is the path separator.
            ('\\', None) if cfg!(unix) => cur.extend(chars.next()),
            ('\'' | '"', None) => quote = Some(c),
            (c, Some(q)) if c == q => quote = None,
            (c, None) if c.is_whitespace() => {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
            }
            (c, _) => cur.push(c),
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    let paths: Vec<PathBuf> = words
        .into_iter()
        .map(|w| match w.strip_prefix("file://") {
            // `file:///C:/x` on Windows: drop the slash before the drive letter.
            Some(rest) => {
                let path = percent_decode(rest);
                let windows_drive = cfg!(windows) && path.as_bytes().get(2) == Some(&b':');
                PathBuf::from(if windows_drive { &path[1..] } else { &path })
            }
            None => PathBuf::from(w),
        })
        .collect();
    (!paths.is_empty() && paths.iter().all(|p| p.is_absolute() && p.is_file())).then_some(paths)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Written, parsed, waiting for y/e/n.
#[derive(Debug, Clone)]
pub struct DeskPending {
    pub compose: DeskCompose,
    /// The editor text as written (header included), for `e` and drafts.
    pub raw: String,
    pub body: String,
    pub recipients: Recipients,
    /// New email only: (from, subject).
    pub header: Option<(String, String)>,
}

/// Largest upload the client accepts (ADR-0015).
pub const MAX_UPLOAD: u64 = 25 * 1024 * 1024;

pub fn is_text_like(a: &Attachment) -> bool {
    a.mime.starts_with("text/") || a.mime == "application/json"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Sidebar,
    Messages,
    Thread,
}

pub struct PaletteItem {
    pub label: String,
    pub hint: String,
    pub action: Action,
}

pub struct App {
    pub data: Snapshot,
    pub demo: bool,
    pub tab: Tab,
    pub mode: Mode,
    pub focus: Focus,
    /// Index into `data.channels`; also the open channel.
    pub channel: usize,
    /// Index into the open channel's top-level messages.
    pub msg_sel: usize,
    /// Keep the newest message selected as messages arrive.
    pub follow: bool,
    pub thread: Option<Id>,
    pub thread_sel: usize,
    pub activity_sel: usize,
    pub ticket_sel: usize,
    pub composer: String,
    pub cmdline: String,
    pub palette_query: String,
    pub palette_sel: usize,
    pub react_sel: usize,
    pub pending: Vec<String>,
    pub typing: BTreeMap<Id, Vec<(Id, Instant)>>,
    pub flash: Option<(String, Instant)>,
    pub quit: bool,
    /// Profiles from config, for switching; and the one in use.
    pub profiles: Vec<String>,
    /// `[[sidebar]]` sections from config, in order.
    pub sections: Vec<outpost_core::config::SidebarSection>,
    /// `[searches]` from config.
    pub searches: std::collections::BTreeMap<String, String>,
    /// `[ui] mark_read`.
    pub mark_read: outpost_core::config::MarkRead,
    /// A newer outpost release, when one is out.
    pub update_available: Option<String>,
    /// Desk conversations marked with `x` for a bulk action.
    pub marked: Vec<Id>,
    /// The Analytics tab: the last reports loaded, and the range shown.
    pub analytics: Option<outpost_core::model::Analytics>,
    pub analytics_days: u32,
    /// `g x` with several links: the palette lists just these.
    pub link_choices: Option<Vec<(String, String)>>,
    /// Calls going on now: conversation → who is in it.
    pub calls: std::collections::HashMap<Id, Vec<Id>>,
    /// Inbox's web app, where calls happen (`g v`).
    pub web_url: String,
    /// Which tickets the Desk list shows (`v`, or the palette).
    pub desk_view: DeskView,
    /// Desk: the customer panel is open (`I`), and customers loaded so far
    /// by ticket (`None`: Inbox has no contact for it).
    pub customer_panel: bool,
    pub customers: std::collections::HashMap<Id, Option<Customer>>,
    /// Saved Desk replies from the config: name → text.
    pub replies: BTreeMap<String, String>,
    pub profile: String,
    /// Set by `:profile <name>`: the run loop restarts outpost on that profile.
    pub switch_to: Option<String>,
    requested: std::collections::HashSet<Id>,
    /// Set by ctrl-z; the run loop hands the terminal back to the shell.
    pub suspend: bool,
    /// Set by ctrl-e / `:e`; the run loop opens `$EDITOR` on the composer.
    pub editor_request: bool,
    /// Set by `:paste-image`; the run loop reads the clipboard.
    pub paste_image_request: bool,
    pub keymap: Keymap,
    /// Unsent text per conversation key (channel, or channel/thread root).
    pub drafts: BTreeMap<String, String>,
    composer_key: String,
    dirty_drafts: Vec<String>,
    pub search_query: String,
    /// Set when the user submits a search; the run loop answers with `set_results`.
    pub search_request: Option<String>,
    pub results: Vec<Message>,
    pub results_sel: usize,
    pub pending_files: Vec<PathBuf>,
    pub attach_action: AttachAction,
    pub attach_sel: usize,
    pub viewer: Option<Viewer>,
    pub preview: Option<Preview>,
    pub media_requests: Vec<MediaRequest>,
    /// The message the composer is editing instead of writing a new one.
    pub editing: Option<(Id, Id)>,
    /// (channel, message) a pending `dd` will delete once confirmed.
    pub confirm_delete: Option<(Id, Id)>,
    /// Help desk reply (false) or note (true) being written in `$EDITOR` for a ticket.
    pub desk_compose: Option<DeskCompose>,
    /// Written and waiting for y/n: ticket, note?, text.
    pub desk_pending: Option<DeskPending>,
    pub results_title: String,
    /// The results list holds followed threads: Enter opens the thread.
    pub results_threads: bool,
    pub tag_sel: usize,
    /// Tag names ticked in the picker.
    pub tag_marks: Vec<String>,
    typing_sent: Option<Instant>,
    /// Desktop notifications waiting for the run loop.
    pub notices: Vec<super::notify::Notice>,
    pub notify: NotifySettings,
    /// Whether the terminal window has focus (focus events, ADR-0013).
    pub focused: bool,
    /// Do not disturb until this Unix time.
    pub dnd_until: Option<i64>,
    last_notice: BTreeMap<String, Instant>,
    /// Tickets the user just assigned to themselves: no "assigned to you" notice.
    self_assigned: Vec<Id>,
}

impl App {
    pub fn new(data: Snapshot, demo: bool) -> Self {
        let mut app = Self {
            data,
            demo,
            tab: Tab::Chat,
            mode: Mode::Normal,
            focus: Focus::Messages,
            channel: 0,
            msg_sel: 0,
            follow: true,
            thread: None,
            thread_sel: 0,
            activity_sel: 0,
            ticket_sel: 0,
            composer: String::new(),
            cmdline: String::new(),
            palette_query: String::new(),
            palette_sel: 0,
            react_sel: 0,
            pending: Vec::new(),
            typing: BTreeMap::new(),
            flash: None,
            quit: false,
            profiles: Vec::new(),
            sections: Vec::new(),
            searches: Default::default(),
            mark_read: Default::default(),
            update_available: None,
            marked: Vec::new(),
            analytics: None,
            analytics_days: 7,
            link_choices: None,
            calls: std::collections::HashMap::new(),
            web_url: "https://inbox.elasticemail.com".into(),
            desk_view: DeskView::All,
            customer_panel: false,
            customers: std::collections::HashMap::new(),
            replies: BTreeMap::new(),
            profile: String::new(),
            switch_to: None,
            requested: std::collections::HashSet::new(),
            suspend: false,
            editor_request: false,
            paste_image_request: false,
            keymap: Keymap::default(),
            drafts: BTreeMap::new(),
            composer_key: String::new(),
            dirty_drafts: Vec::new(),
            search_query: String::new(),
            search_request: None,
            results: Vec::new(),
            results_sel: 0,
            pending_files: Vec::new(),
            attach_action: AttachAction::Open,
            attach_sel: 0,
            viewer: None,
            preview: None,
            media_requests: Vec::new(),
            editing: None,
            confirm_delete: None,
            desk_compose: None,
            desk_pending: None,
            results_title: String::new(),
            results_threads: false,
            tag_sel: 0,
            tag_marks: Vec::new(),
            typing_sent: None,
            notices: Vec::new(),
            notify: NotifySettings::default(),
            focused: true,
            dnd_until: None,
            last_notice: BTreeMap::new(),
            self_assigned: Vec::new(),
        };
        app.sort_tickets();
        app.msg_sel = app.top_level().len().saturating_sub(1);
        app.composer_key = app.target_key();
        app
    }

    pub fn with_drafts(mut self, drafts: BTreeMap<String, String>) -> Self {
        self.drafts = drafts;
        self.composer = self
            .drafts
            .get(&self.composer_key)
            .cloned()
            .unwrap_or_default();
        self
    }

    /// Where the composer sends to: the channel, or a thread in it.
    fn target_key(&self) -> String {
        let channel = self.current_channel().map(|c| c.id.as_str()).unwrap_or("");
        match (&self.thread, self.focus) {
            (Some(root), Focus::Thread) => format!("{channel}/{root}"),
            _ => channel.to_owned(),
        }
    }

    /// Keeps one draft per conversation: stores the composer under its key
    /// and loads the draft of the conversation now in focus.
    fn sync_composer(&mut self) {
        if self.editing.is_some() || self.desk_compose.is_some() || self.desk_pending.is_some() {
            return;
        }
        let stored = self
            .drafts
            .get(&self.composer_key)
            .map(String::as_str)
            .unwrap_or("");
        if stored != self.composer {
            self.drafts
                .insert(self.composer_key.clone(), self.composer.clone());
            self.dirty_drafts.push(self.composer_key.clone());
        }
        let key = self.target_key();
        if key != self.composer_key {
            self.composer = self.drafts.get(&key).cloned().unwrap_or_default();
            self.composer_key = key;
        }
    }

    /// Drafts changed since the last call, for the cache.
    pub fn take_dirty_drafts(&mut self) -> Vec<(String, String)> {
        self.sync_composer();
        let mut keys = std::mem::take(&mut self.dirty_drafts);
        keys.sort();
        keys.dedup();
        keys.into_iter()
            .map(|k| {
                let text = self.drafts.get(&k).cloned().unwrap_or_default();
                (k, text)
            })
            .collect()
    }

    pub fn set_results(&mut self, results: Vec<Message>) {
        self.results_title = format!("{} results for “{}”", results.len(), self.search_query);
        self.results = results;
        self.results_sel = 0;
        self.mode = Mode::Results;
    }

    // ---- derived views ----------------------------------------------------

    pub fn current_channel(&self) -> Option<&Channel> {
        self.data.channels.get(self.channel)
    }

    /// Top-level messages of the open channel, oldest first.
    pub fn top_level(&self) -> Vec<&Message> {
        self.current_channel()
            .and_then(|c| self.data.messages.get(&c.id))
            .map(|l| l.iter().filter(|m| m.thread_root.is_none()).collect())
            .unwrap_or_default()
    }

    /// Thread root followed by its replies.
    pub fn thread_messages(&self) -> Vec<&Message> {
        let (Some(root), Some(c)) = (&self.thread, self.current_channel()) else {
            return vec![];
        };
        self.data
            .messages
            .get(&c.id)
            .map(|l| {
                l.iter()
                    .filter(|m| &m.id == root || m.thread_root.as_ref() == Some(root))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn selected_message(&self) -> Option<&Message> {
        match self.focus {
            Focus::Thread => self.thread_messages().get(self.thread_sel).copied(),
            _ => self.top_level().get(self.msg_sel).copied(),
        }
    }

    /// Tickets shown in the Desk list: open and snoozed, longest waiting first.
    /// Tickets in the Desk list: the current view of open and snoozed ones.
    pub fn visible_tickets(&self) -> Vec<&Ticket> {
        let me = &self.data.me;
        self.data
            .tickets
            .iter()
            .filter(|t| t.status != TicketStatus::Closed)
            .filter(|t| match &self.desk_view {
                DeskView::All => true,
                DeskView::Mine => t.assignee.as_ref() == Some(me),
                DeskView::Unassigned => t.assignee.is_none(),
                DeskView::Snoozed => t.status == TicketStatus::Snoozed,
                DeskView::Tag(tag) => t.tags.iter().any(|x| x == tag),
                DeskView::Inbox(inbox) => &t.inbox == inbox,
            })
            .collect()
    }

    fn set_desk_view(&mut self, view: DeskView) -> Vec<Command> {
        self.desk_view = view;
        self.ticket_sel = 0;
        let n = self.visible_tickets().len();
        self.say(format!(
            "Desk: {} · {n} ticket{}",
            self.desk_view.label(),
            if n == 1 { "" } else { "s" }
        ))
    }

    pub fn selected_ticket(&self) -> Option<&Ticket> {
        self.visible_tickets().get(self.ticket_sel).copied()
    }

    pub fn user_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.data
            .users
            .get(id)
            .map(|u| u.name.as_str())
            .unwrap_or(id)
    }

    pub fn unread_counts(&self) -> (usize, u32, usize) {
        (
            self.data.activity.iter().filter(|a| !a.read).count(),
            self.data.channels.iter().map(|c| c.unread).sum(),
            self.data
                .tickets
                .iter()
                .filter(|t| t.unread && t.status != TicketStatus::Closed)
                .count(),
        )
    }

    /// Who is typing in a channel (`thread` None) or in one of its threads.
    pub fn typing_in(&self, channel_id: &str, thread: Option<&str>) -> Vec<&str> {
        self.typing
            .get(&typing_bucket(channel_id, thread))
            .map(|v| v.iter().map(|(u, _)| self.user_name(u)).collect())
            .unwrap_or_default()
    }

    pub fn which_key(&self) -> Vec<&Binding> {
        if self.pending.is_empty() {
            return vec![];
        }
        match self.keymap.lookup(&self.pending.join(" ")) {
            Lookup::Pending(next) => next,
            _ => vec![],
        }
    }

    pub fn with_mark_read(mut self, m: outpost_core::config::MarkRead) -> Self {
        self.mark_read = m;
        self
    }

    pub fn with_layout(
        mut self,
        sections: Vec<outpost_core::config::SidebarSection>,
        searches: std::collections::BTreeMap<String, String>,
    ) -> Self {
        self.sections = sections;
        self.searches = searches;
        self.arrange_channels();
        self
    }

    /// Which sidebar group a conversation is in: a `[[sidebar]]` section by
    /// index, then Channels, then Direct messages.
    pub fn channel_group(&self, c: &Channel) -> usize {
        let name = c.name.to_lowercase();
        self.sections
            .iter()
            .position(|s| {
                s.channels
                    .iter()
                    .any(|n| n.trim_start_matches(['#', '@']).to_lowercase() == name)
            })
            .unwrap_or(match c.kind {
                ChannelKind::Channel => self.sections.len(),
                ChannelKind::Direct => self.sections.len() + 1,
            })
    }

    /// Group titles in display order (see `channel_group`).
    pub fn group_titles(&self) -> Vec<String> {
        self.sections
            .iter()
            .map(|s| s.name.clone())
            .chain(["Channels".into(), "Direct messages".into()])
            .collect()
    }

    /// Orders conversations as the sidebar shows them, so j/k follow the
    /// screen; keeps the open one selected.
    fn arrange_channels(&mut self) {
        let open = self.current_channel().map(|c| c.id.clone());
        let mut channels = std::mem::take(&mut self.data.channels);
        // Within a section, the order written in the config.
        let rank = |c: &Channel| {
            let g = self.channel_group(c);
            let pos = self.sections.get(g).and_then(|s| {
                s.channels.iter().position(|n| {
                    n.trim_start_matches(['#', '@'])
                        .eq_ignore_ascii_case(&c.name)
                })
            });
            (g, pos.unwrap_or(0))
        };
        channels.sort_by_key(rank);
        self.data.channels = channels;
        if let Some(i) = open.and_then(|id| self.data.channels.iter().position(|c| c.id == id)) {
            self.channel = i;
        }
    }

    pub fn palette_items(&self) -> Vec<PaletteItem> {
        let items = match &self.link_choices {
            Some(links) => links
                .iter()
                .map(|(label, url)| PaletteItem {
                    label: if label.is_empty() {
                        url.clone()
                    } else {
                        label.clone()
                    },
                    hint: if label.is_empty() {
                        "link".into()
                    } else {
                        url.clone()
                    },
                    action: Action::OpenUrl(url.clone()),
                })
                .collect(),
            None => self.all_palette_items(),
        };
        if self.palette_query.is_empty() {
            return items;
        }
        let mut scored: Vec<(i64, PaletteItem)> = items
            .into_iter()
            .filter_map(|it| fuzzy_score(&self.palette_query, &it.label).map(|s| (s, it)))
            .collect();
        scored.sort_by_key(|(s, _)| -s);
        scored.into_iter().map(|(_, it)| it).collect()
    }

    fn all_palette_items(&self) -> Vec<PaletteItem> {
        let mut items: Vec<PaletteItem> = Vec::new();
        for (i, c) in self.data.channels.iter().enumerate() {
            let (label, hint) = match c.kind {
                ChannelKind::Channel => (format!("#{}", c.name), "channel"),
                ChannelKind::Direct => (format!("@{}", c.name), "direct message"),
            };
            items.push(PaletteItem {
                label,
                hint: hint.into(),
                action: Action::OpenChannel(i),
            });
        }
        for (i, t) in self.visible_tickets().iter().enumerate() {
            items.push(PaletteItem {
                label: format!("{} — {}", t.subject, t.customer),
                hint: "ticket".into(),
                action: Action::OpenTicket(i),
            });
        }
        for (label, presence) in [
            ("online", Presence::Online),
            ("away", Presence::Away),
            ("do not disturb", Presence::Dnd),
        ] {
            items.push(PaletteItem {
                label: format!("Set status: {label}"),
                hint: "action".into(),
                action: Action::SetPresence(presence),
            });
        }
        if self.tab == Tab::Chat {
            items.push(PaletteItem {
                label: "Mark this channel read".into(),
                hint: ":read".into(),
                action: Action::MarkRead,
            });
        }
        if self.tab == Tab::Chat
            && let Some(c) = self.current_channel()
        {
            for (label, arg) in [
                ("Notify for every message here", "all"),
                ("Notify only for @mentions here", "mentions"),
                ("Mute this conversation", "mute"),
            ] {
                if (arg == "mute" && c.muted)
                    || (!c.muted
                        && c.notify.map(|l| format!("{l:?}").to_lowercase()) == Some(arg.into()))
                {
                    continue;
                }
                items.push(PaletteItem {
                    label: label.into(),
                    hint: format!(":notify {arg}"),
                    action: Action::Command(format!("notify {arg}")),
                });
            }
        }
        if let Some(v) = &self.update_available {
            items.push(PaletteItem {
                label: format!("outpost {v} is out: how to upgrade"),
                hint: "update".into(),
                action: Action::ShowUpgrade,
            });
        }
        // Desk views: the fixed ones, then one per tag and per inbox in the queue.
        let mut views = vec![
            DeskView::All,
            DeskView::Mine,
            DeskView::Unassigned,
            DeskView::Snoozed,
        ];
        for t in self
            .data
            .tickets
            .iter()
            .filter(|t| t.status != TicketStatus::Closed)
        {
            for tag in &t.tags {
                let v = DeskView::Tag(tag.clone());
                if !views.contains(&v) {
                    views.push(v);
                }
            }
            let v = DeskView::Inbox(t.inbox.clone());
            if !t.inbox.is_empty() && !views.contains(&v) {
                views.push(v);
            }
        }
        for v in views {
            items.push(PaletteItem {
                label: format!("Desk view: {}", v.label()),
                hint: "tickets".into(),
                action: Action::SetDeskView(v),
            });
        }
        items.push(PaletteItem {
            label: "Mark everything read".into(),
            hint: ":read all".into(),
            action: Action::ReadAll,
        });
        if self.tab == Tab::Chat
            && let Some(d) = self
                .selected_message()
                .and_then(|m| m.ticket_draft.as_ref())
            && !matches!(d.status.as_str(), "Accepted" | "Rejected")
        {
            for (label, cmd) in [
                ("Jira draft: create the ticket", "jira accept"),
                ("Jira draft: reject", "jira reject"),
                ("Jira draft: redraft", "jira refresh"),
            ] {
                items.push(PaletteItem {
                    label: label.into(),
                    hint: format!(":{cmd}"),
                    action: Action::Command(cmd.into()),
                });
            }
        }
        if self.tab == Tab::Desk && self.selected_ticket().is_some() {
            for (label, action) in [
                ("Mark as spam", Action::Command("spam".into())),
                (
                    "Mark as spam and block the sender",
                    Action::Command("spam block".into()),
                ),
                ("Block the customer", Action::Command("block".into())),
                ("Unblock the customer", Action::Command("unblock".into())),
            ] {
                items.push(PaletteItem {
                    label: label.into(),
                    hint: "ticket".into(),
                    action,
                });
            }
        }
        if self.tab == Tab::Desk {
            for name in self.replies.keys() {
                items.push(PaletteItem {
                    label: format!("Saved reply: {name}"),
                    hint: ":reply".into(),
                    action: Action::SavedReply(name.clone()),
                });
            }
        }
        for (name, query) in &self.searches {
            items.push(PaletteItem {
                label: format!("Saved search: {name}"),
                hint: query.clone(),
                action: Action::RunSearch(query.clone()),
            });
        }
        if self.data.channels.iter().any(|c| c.agent) {
            items.push(PaletteItem {
                label: "Ask the AI teammate".into(),
                hint: ":ai".into(),
                action: Action::AskAi,
            });
        }
        for p in self.profiles.iter().filter(|p| **p != self.profile) {
            items.push(PaletteItem {
                label: format!("Switch to profile: {p}"),
                hint: "workspace".into(),
                action: Action::SwitchProfile(p.clone()),
            });
        }
        let mut seen = Vec::new();
        for b in &self.keymap.bindings {
            let useful = !matches!(
                b.action,
                Action::Up
                    | Action::Down
                    | Action::Palette
                    | Action::Back
                    | Action::PageUp
                    | Action::PageDown
            );
            if useful && !seen.contains(&b.help) {
                seen.push(b.help);
                items.push(PaletteItem {
                    label: capitalise(b.help),
                    hint: b.keys.clone(),
                    action: b.action.clone(),
                });
            }
        }
        items
    }

    /// `g x`: one link opens at once; several open the palette with just them.
    fn open_links(&mut self) -> Vec<Command> {
        let links = match self.tab {
            Tab::Chat => self
                .selected_message()
                .map(super::markdown::message_links)
                .unwrap_or_default(),
            Tab::Desk => self
                .visible_tickets()
                .get(self.ticket_sel)
                .map(|t| {
                    super::markdown::dedupe_links(
                        t.messages
                            .iter()
                            .flat_map(|m| super::markdown::bare_urls(&m.body))
                            .collect(),
                    )
                })
                .unwrap_or_default(),
            _ => vec![],
        };
        match links.len() {
            0 => return self.say("no links here".to_owned()),
            1 => self
                .media_requests
                .push(MediaRequest::OpenUrl(links[0].1.clone())),
            _ => {
                self.link_choices = Some(links);
                self.palette_query.clear();
                self.palette_sel = 0;
                self.mode = Mode::Palette;
            }
        }
        vec![]
    }

    // ---- input ------------------------------------------------------------

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let mut cmds = self.dispatch_key(key);
        self.sync_composer();
        cmds.extend(self.load_requests());
        cmds
    }

    /// Asks the backend for history the UI is about to show and does not
    /// have: the open channel, the selected ticket. Each is asked for once.
    pub fn load_requests(&mut self) -> Vec<Command> {
        let mut out = Vec::new();
        let channel = self.current_channel().map(|c| c.id.clone());
        // Once per session for every channel opened, cached or not: the cache
        // may hold only a few messages that arrived live, or a stale page.
        if self.tab == Tab::Chat
            && let Some(id) = channel
            && self.requested.insert(id.clone())
        {
            out.push(Command::LoadChannel { channel_id: id });
        }
        let ticket = self
            .selected_ticket()
            .filter(|t| t.messages.is_empty())
            .map(|t| t.id.clone());
        if self.tab == Tab::Desk
            && let Some(id) = ticket
            && self.requested.insert(id.clone())
        {
            out.push(Command::LoadTicket { ticket_id: id });
        }
        // The customer of the selected ticket, once, while the panel is open.
        let customer = self.selected_ticket().map(|t| t.id.clone());
        if self.tab == Tab::Desk
            && self.customer_panel
            && let Some(id) = customer
            && self.requested.insert(format!("customer-{id}"))
        {
            out.push(Command::LoadCustomer { ticket_id: id });
        }
        out
    }

    fn dispatch_key(&mut self, key: KeyEvent) -> Vec<Command> {
        match self.mode {
            Mode::Search => self.on_search_key(key),
            Mode::Attach => self.on_attach_key(key),
            Mode::Viewer => self.on_viewer_key(key),
            Mode::Preview => self.on_preview_key(key),
            Mode::Confirm => {
                self.mode = Mode::Normal;
                if let Some(p) = self.desk_pending.take() {
                    let key_name = p.compose.draft_key();
                    return match key.code {
                        KeyCode::Char('y') => {
                            self.drafts.insert(key_name.clone(), String::new());
                            self.dirty_drafts.push(key_name);
                            // Explicit recipients only when the user changed them.
                            if let Some((from, subject)) = p.header {
                                return vec![Command::DeskSend {
                                    from,
                                    subject,
                                    text: p.body,
                                    recipients: p.recipients,
                                }];
                            }
                            if let Some(message_id) = p.compose.forward {
                                return vec![Command::DeskForward {
                                    ticket_id: p.compose.ticket_id,
                                    message_id,
                                    comment: p.body,
                                    recipients: p.recipients,
                                }];
                            }
                            let changed = p.recipients != p.compose.defaults;
                            vec![Command::DeskReply {
                                ticket_id: p.compose.ticket_id,
                                text: p.body,
                                note: p.compose.note,
                                files: std::mem::take(&mut self.pending_files),
                                recipients: changed.then_some(p.recipients),
                            }]
                        }
                        KeyCode::Char('e') => {
                            // Back to the editor with the text kept.
                            self.composer = p.raw;
                            self.desk_compose = Some(p.compose);
                            self.editor_request = true;
                            vec![]
                        }
                        _ => {
                            self.drafts.insert(key_name.clone(), p.raw);
                            self.dirty_drafts.push(key_name);
                            self.say("not sent; kept as a draft".into())
                        }
                    };
                }
                match (key.code, self.confirm_delete.take()) {
                    (KeyCode::Char('y'), Some((channel_id, message_id))) => vec![Command::Delete {
                        channel_id,
                        message_id,
                    }],
                    _ => self.say("kept".into()),
                }
            }
            Mode::Results => self.on_results_key(key),
            Mode::Tags => self.on_tags_key(key),
            Mode::Normal => self.on_normal_key(key),
            Mode::Insert => self.on_insert_key(key),
            Mode::Command => self.on_command_key(key),
            Mode::Palette => self.on_palette_key(key),
            Mode::React => self.on_react_key(key),
            Mode::Help => {
                self.mode = Mode::Normal;
                vec![]
            }
        }
    }

    fn on_normal_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let Some(name) = keymap::key_name(&key) else {
            return vec![];
        };
        if name == "esc" && !self.pending.is_empty() {
            self.pending.clear();
            return vec![];
        }
        self.pending.push(name);
        match self.keymap.lookup(&self.pending.join(" ")) {
            Lookup::Action(a) => {
                self.pending.clear();
                self.apply(a)
            }
            Lookup::Pending(_) => vec![],
            Lookup::None => {
                self.pending.clear();
                vec![]
            }
        }
    }

    fn on_insert_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let before = self.composer.len();
        let mut out = self.insert_key(key, ctrl);
        if self.mode == Mode::Insert
            && self.composer.len() != before
            && !self.composer.is_empty()
            && self.editing.is_none()
        {
            out.extend(self.typing(true));
        }
        if self.mode != Mode::Insert {
            out.extend(self.typing(false));
        }
        out
    }

    /// Typing notices: at most one "typing" every 3 s, one "stopped" at the end.
    fn typing(&mut self, typing: bool) -> Vec<Command> {
        let due = match (typing, self.typing_sent) {
            (true, Some(at)) => at.elapsed() >= Duration::from_secs(3),
            (true, None) => true,
            (false, sent) => sent.is_some(),
        };
        let Some(channel_id) = self.current_channel().filter(|_| due).map(|c| c.id.clone()) else {
            return vec![];
        };
        self.typing_sent = typing.then(Instant::now);
        let thread_root = if self.focus == Focus::Thread {
            self.thread.clone()
        } else {
            None
        };
        vec![Command::Typing {
            channel_id,
            thread_root,
            typing,
        }]
    }

    fn insert_key(&mut self, key: KeyEvent, ctrl: bool) -> Vec<Command> {
        match key.code {
            KeyCode::Esc if self.editing.is_some() => {
                self.editing = None;
                self.composer = self
                    .drafts
                    .get(&self.composer_key)
                    .cloned()
                    .unwrap_or_default();
                self.mode = Mode::Normal;
                return self.say("edit cancelled".into());
            }
            KeyCode::Up if self.composer.is_empty() => return self.edit_last_own(),
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Enter
                if key
                    .modifiers
                    .intersects(KeyModifiers::ALT | KeyModifiers::SHIFT) =>
            {
                self.composer.push('\n')
            }
            KeyCode::Enter => return self.send(),
            KeyCode::Backspace => {
                self.composer.pop();
            }
            KeyCode::Char('w') if ctrl => {
                let trimmed = self.composer.trim_end().len();
                let cut = self.composer[..trimmed]
                    .rfind(char::is_whitespace)
                    .map(|i| i + 1)
                    .unwrap_or(0);
                self.composer.truncate(cut);
            }
            KeyCode::Char('u') if ctrl => self.composer.clear(),
            KeyCode::Char('e') if ctrl => self.editor_request = true,
            KeyCode::Tab => return self.complete(),
            KeyCode::Char('c') if ctrl => self.mode = Mode::Normal,
            KeyCode::Char(c) if !ctrl => self.composer.push(c),
            _ => {}
        }
        vec![]
    }

    /// Bracketed paste. Dropped files arrive as their paths: attach them
    /// (Chat messages and Desk replies); anything else is text.
    pub fn on_paste(&mut self, text: &str) {
        if matches!(self.tab, Tab::Chat | Tab::Desk)
            && let Some(paths) = dropped_files(text)
        {
            for p in paths {
                self.attach_file(&p.to_string_lossy());
            }
            if self.tab == Tab::Chat {
                if self.focus == Focus::Sidebar {
                    self.focus = Focus::Messages;
                }
                self.mode = Mode::Insert;
            }
            return;
        }
        if self.mode == Mode::Insert {
            self.composer.push_str(&text.replace('\r', ""));
        }
    }

    /// The clipboard image is saved; attach it and go to the composer.
    pub fn attach_pasted(&mut self, path: &std::path::Path) {
        self.attach_file(&path.to_string_lossy());
        if self.focus == Focus::Sidebar {
            self.focus = Focus::Messages;
        }
        self.mode = Mode::Insert;
    }

    fn attach_file(&mut self, raw: &str) {
        let expanded = match raw.strip_prefix("~/") {
            Some(rest) => std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(rest),
            None => PathBuf::from(raw),
        };
        let msg = match std::fs::metadata(&expanded) {
            Ok(m) if !m.is_file() => format!("not a file: {raw}"),
            Ok(m) if m.len() > MAX_UPLOAD => format!("{raw} is larger than 25 MB"),
            Ok(_) if self.pending_files.len() >= 15 => "at most 15 files per message".to_owned(),
            Ok(_) => {
                let name = expanded
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.pending_files.push(expanded);
                let how = if self.tab == Tab::Desk {
                    "goes with the next reply (r)"
                } else {
                    "enter sends"
                };
                format!("attached {name} — {how}, :detach removes all")
            }
            Err(e) => format!("{raw}: {e}"),
        };
        self.flash = Some((msg, Instant::now()));
    }

    /// Attachments of the selected message.
    fn selected_attachments(&self) -> Vec<Attachment> {
        self.selected_message()
            .map(|m| m.attachments.clone())
            .unwrap_or_default()
    }

    fn attachment_action(&mut self, action: AttachAction) {
        if self.tab != Tab::Chat || self.focus == Focus::Sidebar {
            return;
        }
        let atts = self.selected_attachments();
        match atts.len() {
            0 => {
                self.flash = Some(("this message has no attachments".into(), Instant::now()));
            }
            1 => self.act_on(atts[0].clone(), action),
            _ => {
                self.attach_action = action;
                self.attach_sel = 0;
                self.mode = Mode::Attach;
            }
        }
    }

    /// A click on an image in the chat: open it full size.
    pub fn open_image(&mut self, a: Attachment) {
        self.act_on(a, AttachAction::Open);
    }

    /// The mouse wheel: through messages (or tickets, or the activity list).
    pub fn on_scroll(&mut self, up: bool) -> Vec<Command> {
        if self.mode != Mode::Normal {
            return vec![];
        }
        self.apply(if up { Action::Up } else { Action::Down })
    }

    fn act_on(&mut self, a: Attachment, action: AttachAction) {
        match action {
            AttachAction::Save => self.media_requests.push(MediaRequest::Save(a)),
            AttachAction::Open if a.mime.starts_with("image/") => {
                // All images of the conversation, so n/p can step through them.
                let channel = self
                    .current_channel()
                    .map(|c| c.id.clone())
                    .unwrap_or_default();
                let items: Vec<Attachment> = self
                    .data
                    .messages
                    .get(&channel)
                    .into_iter()
                    .flatten()
                    .flat_map(|m| {
                        m.attachments
                            .iter()
                            .filter(|x| x.mime.starts_with("image/"))
                            .cloned()
                    })
                    .collect();
                let index = items.iter().position(|x| x.id == a.id).unwrap_or(0);
                self.viewer = Some(Viewer {
                    items,
                    index,
                    paused: false,
                });
                self.mode = Mode::Viewer;
            }
            AttachAction::Open if is_text_like(&a) && a.size <= 1024 * 1024 => {
                self.media_requests.push(MediaRequest::Preview(a))
            }
            AttachAction::Open => self.media_requests.push(MediaRequest::OpenExternal(a)),
        }
    }

    pub fn set_preview(&mut self, title: String, lang: String, text: String) {
        self.preview = Some(Preview {
            title,
            lang,
            text,
            scroll: 0,
        });
        self.mode = Mode::Preview;
    }

    fn on_attach_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let atts = self.selected_attachments();
        let pick = match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Normal;
                None
            }
            KeyCode::Char(c @ '1'..='9') => Some(c as usize - '1' as usize),
            KeyCode::Char('j') | KeyCode::Down => {
                self.attach_sel = (self.attach_sel + 1).min(atts.len().saturating_sub(1));
                None
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.attach_sel = self.attach_sel.saturating_sub(1);
                None
            }
            KeyCode::Enter => Some(self.attach_sel),
            _ => None,
        };
        if let Some(a) = pick.and_then(|i| atts.get(i).cloned()) {
            self.mode = Mode::Normal;
            self.act_on(a, self.attach_action);
        }
        vec![]
    }

    fn on_viewer_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let Some(v) = self.viewer.as_mut() else {
            self.mode = Mode::Normal;
            return vec![];
        };
        let n = v.items.len();
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.viewer = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Char('n') | KeyCode::Char('l') | KeyCode::Right if n > 0 => {
                v.index = (v.index + 1) % n
            }
            KeyCode::Char('p') | KeyCode::Char('h') | KeyCode::Left if n > 0 => {
                v.index = (v.index + n - 1) % n
            }
            KeyCode::Char(' ') => v.paused = !v.paused,
            KeyCode::Char('D') => {
                if let Some(a) = v.items.get(v.index).cloned() {
                    self.media_requests.push(MediaRequest::Save(a));
                }
            }
            KeyCode::Char('O') => {
                if let Some(a) = v.items.get(v.index).cloned() {
                    self.media_requests.push(MediaRequest::OpenExternal(a));
                }
            }
            _ => {}
        }
        vec![]
    }

    fn on_preview_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let Some(p) = self.preview.as_mut() else {
            self.mode = Mode::Normal;
            return vec![];
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let max = p.text.lines().count().saturating_sub(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.preview = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Char('d') if ctrl => p.scroll = (p.scroll + 15).min(max),
            KeyCode::Char('u') if ctrl => p.scroll = p.scroll.saturating_sub(15),
            KeyCode::Char('j') | KeyCode::Down => p.scroll = (p.scroll + 1).min(max),
            KeyCode::Char('k') | KeyCode::Up => p.scroll = p.scroll.saturating_sub(1),
            KeyCode::Char('g') => p.scroll = 0,
            KeyCode::Char('G') => p.scroll = max,
            _ => {}
        }
        vec![]
    }

    fn on_tags_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let n = self.data.tags.len();
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.mode = Mode::Normal,
            KeyCode::Char('j') | KeyCode::Down if n > 0 => {
                self.tag_sel = (self.tag_sel + 1).min(n - 1)
            }
            KeyCode::Char('k') | KeyCode::Up => self.tag_sel = self.tag_sel.saturating_sub(1),
            KeyCode::Char(' ') | KeyCode::Char('x') => {
                if let Some(t) = self.data.tags.get(self.tag_sel) {
                    match self.tag_marks.iter().position(|m| m == &t.name) {
                        Some(i) => {
                            self.tag_marks.remove(i);
                        }
                        None => self.tag_marks.push(t.name.clone()),
                    }
                }
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                let Some(t) = self.selected_ticket() else {
                    return vec![];
                };
                let add: Vec<String> = self
                    .tag_marks
                    .iter()
                    .filter(|m| !t.tags.contains(m))
                    .cloned()
                    .collect();
                let remove: Vec<String> = t
                    .tags
                    .iter()
                    .filter(|m| !self.tag_marks.contains(m))
                    .cloned()
                    .collect();
                if add.is_empty() && remove.is_empty() {
                    return vec![];
                }
                return vec![Command::SetTicketTags {
                    ticket_id: t.id.clone(),
                    add,
                    remove,
                }];
            }
            _ => {}
        }
        vec![]
    }

    fn on_search_key(&mut self, key: KeyEvent) -> Vec<Command> {
        match key.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Backspace if self.search_query.is_empty() => self.mode = Mode::Normal,
            KeyCode::Backspace => {
                self.search_query.pop();
            }
            KeyCode::Enter if !self.search_query.trim().is_empty() => {
                return self.run_search(self.search_query.trim().to_owned());
            }
            KeyCode::Char(c) => self.search_query.push(c),
            _ => {}
        }
        vec![]
    }

    fn run_search(&mut self, q: String) -> Vec<Command> {
        self.search_query = q.clone();
        self.search_request = Some(q.clone());
        self.mode = Mode::Normal;
        // Local results show at once; the server's are merged in when they arrive.
        if self.demo {
            return vec![];
        }
        vec![Command::Search { query: q }]
    }

    fn on_results_key(&mut self, key: KeyEvent) -> Vec<Command> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.mode = Mode::Normal;
                self.results_threads = false;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                self.results_sel = (self.results_sel + 1).min(self.results.len().saturating_sub(1))
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.results_sel = self.results_sel.saturating_sub(1)
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                let threads = std::mem::take(&mut self.results_threads);
                if let Some(m) = self.results.get(self.results_sel).cloned() {
                    let cmds = self.jump_to_message(&m.channel_id, &m.id);
                    if threads {
                        self.open_thread(m.id.clone());
                    }
                    return cmds;
                }
            }
            _ => {}
        }
        vec![]
    }

    fn on_command_key(&mut self, key: KeyEvent) -> Vec<Command> {
        match key.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Backspace if self.cmdline.is_empty() => self.mode = Mode::Normal,
            KeyCode::Backspace => {
                self.cmdline.pop();
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                let line = std::mem::take(&mut self.cmdline);
                return self.run_command(line.trim());
            }
            KeyCode::Char(c) => self.cmdline.push(c),
            _ => {}
        }
        vec![]
    }

    fn on_palette_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.link_choices = None;
            }
            KeyCode::Char('k') if ctrl => {
                self.mode = Mode::Normal;
                self.link_choices = None;
            }
            KeyCode::Up => self.palette_sel = self.palette_sel.saturating_sub(1),
            KeyCode::Char('p') if ctrl => self.palette_sel = self.palette_sel.saturating_sub(1),
            KeyCode::Down | KeyCode::Tab => self.palette_sel += 1,
            KeyCode::Char('n') if ctrl => self.palette_sel += 1,
            KeyCode::Backspace => {
                self.palette_query.pop();
                self.palette_sel = 0;
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                let item = self.palette_items().into_iter().nth(self.palette_sel);
                self.link_choices = None;
                return item.map(|i| self.apply(i.action)).unwrap_or_default();
            }
            KeyCode::Char(c) if !ctrl => {
                self.palette_query.push(c);
                self.palette_sel = 0;
            }
            _ => {}
        }
        let n = self.palette_items().len();
        self.palette_sel = self.palette_sel.min(n.saturating_sub(1));
        vec![]
    }

    fn on_react_key(&mut self, key: KeyEvent) -> Vec<Command> {
        let pick = match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                return vec![];
            }
            KeyCode::Char(c @ '1'..='8') => Some(c as usize - '1' as usize),
            KeyCode::Enter => Some(self.react_sel),
            KeyCode::Char('h') | KeyCode::Left => {
                self.react_sel = self.react_sel.saturating_sub(1);
                None
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.react_sel = (self.react_sel + 1).min(REACTIONS.len() - 1);
                None
            }
            _ => None,
        };
        let Some(i) = pick else { return vec![] };
        self.mode = Mode::Normal;
        match self.selected_message() {
            Some(m) => vec![Command::React {
                channel_id: m.channel_id.clone(),
                message_id: m.id.clone(),
                emoji: REACTIONS[i].into(),
            }],
            None => vec![],
        }
    }

    fn run_command(&mut self, line: &str) -> Vec<Command> {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("q" | "q!" | "quit" | "qa"), _) => self.quit = true,
            // `:status away` sets availability; anything else is a custom status.
            (Some("status"), Some(s))
                if line.split_whitespace().count() == 2
                    && ["online", "away", "dnd"].contains(&s) =>
            {
                let p = match s {
                    "online" => Presence::Online,
                    "away" => Presence::Away,
                    _ => Presence::Dnd,
                };
                return self.apply(Action::SetPresence(p));
            }
            (Some("status"), Some(_)) => {
                let rest = line
                    .split_once(char::is_whitespace)
                    .map(|(_, r)| r.trim())
                    .unwrap_or("");
                return self.custom_status(rest);
            }
            (Some("help" | "h"), _) => self.mode = Mode::Help,
            (Some("attach" | "a"), Some(_)) => {
                let path = line
                    .split_once(char::is_whitespace)
                    .map(|(_, p)| p.trim())
                    .unwrap_or("");
                self.attach_file(path);
                if self.tab == Tab::Chat {
                    if self.focus == Focus::Sidebar {
                        self.focus = Focus::Messages;
                    }
                    self.mode = Mode::Insert;
                }
            }
            (Some("pins"), _) => return self.apply(Action::ShowPins),
            (Some("dnd"), arg) => return self.dnd(arg),
            (Some("remind"), arg) => return self.remind(arg),
            (Some("notify"), arg) => return self.set_notify(arg),
            (Some("snooze"), arg) => return self.snooze(arg),
            (Some("read"), Some("all")) => return self.read_all(),
            (Some("read"), _) => {
                let cmds = self.mark_channel_read_now();
                if cmds.is_empty() {
                    return self.say("nothing unread here".into());
                }
                return cmds;
            }
            // Any reaction, including the organisation's own emoji: `:react :frytka:` or `:react 🎉`.
            (Some("react"), Some(emoji)) => {
                if let Some(m) = self.selected_message() {
                    let known = emoji.strip_prefix(':').and_then(|e| e.strip_suffix(':'));
                    let emoji = match known
                        .and_then(|k| super::markdown::SHORTCODES.iter().find(|(n, _)| *n == k))
                    {
                        Some((_, e)) => (*e).to_owned(),
                        None => emoji.to_owned(),
                    };
                    return vec![Command::React {
                        channel_id: m.channel_id.clone(),
                        message_id: m.id.clone(),
                        emoji,
                    }];
                }
                return self.say("select a message first (Chat)".into());
            }
            (Some("ai"), Some(_)) => {
                let question = line
                    .split_once(char::is_whitespace)
                    .map(|(_, q)| q.trim())
                    .unwrap_or("")
                    .to_owned();
                return self.ask_ai(question);
            }
            (Some("ai"), None) => return self.apply(Action::AskAi),
            (Some("spam"), block) => return self.mark_spam(block == Some("block")),
            (Some("threads"), None) => return self.apply(Action::ShowThreads),
            (Some("jira"), what) => {
                let rest = |n: usize| {
                    line.split_whitespace()
                        .skip(n)
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                let action = match what {
                    None => DraftAction::Create,
                    Some("accept") => DraftAction::Accept {
                        title: Some(rest(2)).filter(|t| !t.is_empty()),
                    },
                    Some("reject") => DraftAction::Reject,
                    Some("refresh") => DraftAction::Refresh,
                    Some("title") if !rest(2).is_empty() => DraftAction::Retitle { title: rest(2) },
                    _ => return self.say("jira: accept [title], reject, refresh, title <text>, or nothing to draft one".into()),
                };
                return self.ticket_draft(action);
            }
            (Some(w @ ("follow" | "unfollow")), None) => {
                let Some(m) = self.selected_message() else {
                    return self.say("select a message first (Chat)".into());
                };
                let thread_id = m.thread_root.clone().unwrap_or_else(|| m.id.clone());
                return vec![Command::FollowThread {
                    thread_id,
                    follow: w == "follow",
                }];
            }
            (Some("block"), None) => return self.set_blocked(true),
            (Some("unblock"), None) => return self.set_blocked(false),
            (Some("reply"), Some(name)) => return self.saved_reply(name),
            (Some("reply"), None) => return self.saved_reply(""),
            (Some("cnote"), Some(_)) => {
                let text = line
                    .split_once(char::is_whitespace)
                    .map(|(_, t)| t.trim())
                    .unwrap_or("")
                    .to_owned();
                let Some(t) = self.selected_ticket() else {
                    return self.say("select a ticket first (Desk)".into());
                };
                let ticket_id = t.id.clone();
                let Some(Some(c)) = self.customers.get(&ticket_id) else {
                    return self.say("no customer loaded for this ticket: I shows it".into());
                };
                let contact_id = c.id.clone();
                self.say(format!("adding a note about {}…", c.name));
                return vec![Command::AddCustomerNote {
                    ticket_id,
                    contact_id,
                    text,
                }];
            }
            (Some("profile" | "ws"), None) => {
                let list = if self.profiles.is_empty() {
                    "none in config".to_owned()
                } else {
                    self.profiles.join(", ")
                };
                return self.say(format!("profile {} · others: {list}", self.profile));
            }
            (Some("profile" | "ws"), Some(name)) => {
                return self.apply(Action::SwitchProfile(name.to_owned()));
            }
            (Some("e" | "edit"), None) if self.tab == Tab::Chat => {
                if self.focus == Focus::Sidebar {
                    self.focus = Focus::Messages;
                }
                self.mode = Mode::Insert;
                self.editor_request = true;
            }
            (Some("paste-image" | "pi"), _) => {
                if self.tab == Tab::Chat {
                    self.paste_image_request = true;
                } else {
                    return self.say("images attach to chat messages; switch to Chat (2)".into());
                }
            }
            (Some("detach"), _) => {
                self.pending_files.clear();
                return self.say("attachments removed".into());
            }
            (None, _) => {}
            (Some(other), _) => return self.say(format!("unknown command `{other}`")),
        }
        vec![]
    }

    /// `:dnd` (1 h), `:dnd 30m`, `:dnd 2h`, `:dnd off`: silences notifications
    /// and shows you as "do not disturb" to others.
    /// `:snooze [30m|2h|1d|tomorrow|14:30]` on the selected ticket; 4 hours without a time.
    fn snooze(&mut self, arg: Option<&str>) -> Vec<Command> {
        let Some(t) = self
            .selected_ticket()
            .cloned()
            .filter(|_| self.tab == Tab::Desk)
        else {
            return self.say("select a help desk conversation first (Desk)".into());
        };
        let until = match arg {
            None => None,
            Some(w) => match outpost_core::model::parse_when(w, now_secs()) {
                Some(at) => Some(at),
                None => return self.say(format!("`{w}`: use 30m, 2h, 1d, tomorrow or 14:30")),
            },
        };
        if !self.marked.is_empty() {
            return vec![Command::BulkTicketStatus {
                ticket_ids: std::mem::take(&mut self.marked),
                status: TicketStatus::Snoozed,
                until,
            }];
        }
        vec![Command::SetTicketStatus {
            ticket_id: t.id,
            status: TicketStatus::Snoozed,
            until,
        }]
    }

    /// `:notify all|mentions|mute` for the open channel, saved in Inbox.
    fn set_notify(&mut self, arg: Option<&str>) -> Vec<Command> {
        use outpost_core::model::NotifyLevel;
        let Some(c) = self
            .current_channel()
            .filter(|_| self.tab == Tab::Chat)
            .cloned()
        else {
            return self.say("open a channel first (Chat)".into());
        };
        let level = match arg {
            Some("all") => Some(NotifyLevel::All),
            Some("mentions") => Some(NotifyLevel::Mentions),
            Some("mute" | "muted" | "off" | "none") => None,
            _ => {
                let now = match self.data.notify.level_for(&c) {
                    _ if c.muted => "muted",
                    Some(NotifyLevel::All) => "every message",
                    Some(NotifyLevel::Mentions) => "@mentions and direct messages",
                    None => "nothing (notifications are paused in Inbox)",
                };
                return self.say(format!(
                    "{} notifies for {now} · :notify all | mentions | mute",
                    c.name
                ));
            }
        };
        vec![Command::SetChannelNotify {
            channel_id: c.id,
            level,
        }]
    }

    /// `:remind 30m|2h|1d|tomorrow|14:30|done` on the selected message.
    fn remind(&mut self, arg: Option<&str>) -> Vec<Command> {
        let Some(m) = self.selected_message().cloned() else {
            return self.say("select a message first (Chat)".into());
        };
        let now = now_secs();
        let at = match arg {
            Some("done" | "off" | "clear") => {
                if m.reminder.is_none() {
                    return self.say("no reminder on this message".into());
                }
                None
            }
            Some(when) => match outpost_core::model::parse_when(when, now) {
                // Inbox needs at least 5 minutes of lead time.
                Some(at) if at - now < 5 * 60 => {
                    return self.say("a reminder needs at least 5 minutes".into());
                }
                Some(at) => Some(at),
                None => return self.say(format!("`{when}`: use 30m, 2h, 1d, tomorrow or 14:30")),
            },
            None => {
                return self.say("usage: :remind 30m | 2h | 1d | tomorrow | 14:30 | done".into());
            }
        };
        vec![Command::Remind {
            channel_id: m.channel_id,
            message_id: m.id,
            at,
        }]
    }

    fn dnd(&mut self, arg: Option<&str>) -> Vec<Command> {
        if arg == Some("off") {
            self.dnd_until = None;
            self.say("do not disturb is off".into());
            return vec![Command::SetPresence(Presence::Online)];
        }
        let minutes = match arg {
            None => 60,
            Some(a) => {
                let (n, unit) =
                    a.split_at(a.find(|c: char| !c.is_ascii_digit()).unwrap_or(a.len()));
                match (n.parse::<i64>(), unit) {
                    (Ok(n), "m" | "min" | "") if n > 0 => n,
                    (Ok(n), "h") if n > 0 => n * 60,
                    _ => return self.say(format!("`{a}`: use e.g. :dnd 30m, :dnd 2h or :dnd off")),
                }
            }
        };
        let until = now_secs() + minutes * 60;
        self.dnd_until = Some(until);
        let clock = jiff::Timestamp::from_second(until)
            .map(|t| {
                t.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        self.say(format!("do not disturb until {clock}"));
        vec![Command::SetPresence(Presence::Dnd)]
    }

    /// `:ai <question>`: posts to the AI teammate's home channel and opens it;
    /// the answer arrives there like any message.
    fn ask_ai(&mut self, question: String) -> Vec<Command> {
        let Some(i) = self.data.channels.iter().position(|c| c.agent) else {
            return self.say("no AI teammate channel in this workspace".into());
        };
        let mut cmds = self.open_channel(i);
        let channel_id = self.data.channels[i].id.clone();
        cmds.push(Command::Send {
            channel_id,
            text: question,
            thread_root: None,
            files: vec![],
        });
        cmds
    }

    fn say(&mut self, text: String) -> Vec<Command> {
        self.flash = Some((text, Instant::now()));
        vec![]
    }

    // ---- actions ----------------------------------------------------------

    pub fn apply(&mut self, action: Action) -> Vec<Command> {
        match action {
            Action::Up => self.move_by(-1),
            Action::Down => self.move_by(1),
            Action::PageUp => self.move_by(-10),
            Action::PageDown => self.move_by(10),
            Action::Top => self.move_by(i64::MIN / 2),
            Action::Bottom => self.move_by(i64::MAX / 2),
            Action::FocusLeft => {
                self.focus = match self.focus {
                    Focus::Thread => Focus::Messages,
                    _ => Focus::Sidebar,
                }
            }
            Action::FocusRight => {
                self.focus = match self.focus {
                    Focus::Sidebar => Focus::Messages,
                    _ if self.thread.is_some() => Focus::Thread,
                    f => f,
                }
            }
            Action::CycleFocus => {
                self.focus = match (self.focus, self.thread.is_some()) {
                    (Focus::Sidebar, _) => Focus::Messages,
                    (Focus::Messages, true) => Focus::Thread,
                    _ => Focus::Sidebar,
                }
            }
            Action::Open => return self.open(),
            Action::Back if self.tab == Tab::Desk && !self.marked.is_empty() => {
                self.marked.clear();
                return self.say("marks cleared".into());
            }
            Action::ToggleMark => {
                if self.tab == Tab::Desk
                    && let Some(id) = self.selected_ticket().map(|t| t.id.clone())
                {
                    match self.marked.iter().position(|m| *m == id) {
                        Some(i) => {
                            self.marked.remove(i);
                        }
                        None => self.marked.push(id),
                    }
                    // On to the next one, like marking in a mail client.
                    self.ticket_sel =
                        (self.ticket_sel + 1).min(self.visible_tickets().len().saturating_sub(1));
                    let n = self.marked.len();
                    return self.say(format!(
                        "{n} marked · x marks more · c s O A act on all · esc clears"
                    ));
                }
            }
            Action::Back => {
                if self.focus == Focus::Thread || self.thread.is_some() {
                    self.thread = None;
                    self.focus = Focus::Messages;
                }
            }
            Action::Insert if self.tab == Tab::Chat => {
                if self.focus == Focus::Sidebar {
                    self.focus = Focus::Messages;
                }
                self.mode = Mode::Insert;
            }
            Action::Insert => return self.say("switch to Chat (2) to write a message".into()),
            Action::ReplyInThread if self.tab == Tab::Analytics => {
                return self.next_analytics_range();
            }
            Action::ReplyInThread if self.tab == Tab::Desk => {
                return self.desk_write(false, false, "");
            }
            Action::DeskReplyAll if self.tab == Tab::Desk => {
                return self.desk_write(false, true, "");
            }
            Action::DeskNote if self.tab == Tab::Desk => return self.desk_write(true, false, ""),
            Action::SavedReply(name) => return self.saved_reply(&name),
            Action::ReadAll => return self.read_all(),
            Action::ShowThreads => {
                self.say("loading the threads you follow…".into());
                return vec![Command::LoadThreads];
            }
            Action::DeskForward if self.tab == Tab::Desk => return self.desk_forward(),
            Action::DeskNew if self.tab == Tab::Desk => return self.desk_new(),
            Action::DeskNote | Action::DeskReplyAll | Action::DeskForward | Action::DeskNew => {}
            Action::ReplyInThread => {
                if self.tab == Tab::Chat
                    && let Some(m) = self.selected_message()
                {
                    let root = m.thread_root.clone().unwrap_or_else(|| m.id.clone());
                    self.open_thread(root);
                    self.mode = Mode::Insert;
                }
            }
            Action::RunSearch(q) => return self.run_search(q),
            Action::Command(line) => return self.run_command(&line),
            Action::MarkRead => return self.run_command("read"),
            Action::ShowUpgrade => {
                if let Some(v) = self.update_available.clone() {
                    self.flash = Some((outpost_core::update::notice(&v), Instant::now()));
                }
            }
            Action::CommandLine => {
                self.cmdline.clear();
                self.mode = Mode::Command;
            }
            Action::OpenLinks => return self.open_links(),
            Action::JoinCall => return self.join_call(),
            Action::NextDeskView if self.tab == Tab::Desk => {
                let next = match self.desk_view {
                    DeskView::All => DeskView::Mine,
                    DeskView::Mine => DeskView::Unassigned,
                    DeskView::Unassigned => DeskView::Snoozed,
                    _ => DeskView::All,
                };
                return self.set_desk_view(next);
            }
            Action::NextDeskView => {}
            Action::ToggleCustomer if self.tab == Tab::Desk => {
                self.customer_panel = !self.customer_panel;
            }
            Action::ToggleCustomer => {}
            Action::SetDeskView(v) => {
                self.tab = Tab::Desk;
                return self.set_desk_view(v);
            }
            Action::OpenUrl(url) => self.media_requests.push(MediaRequest::OpenUrl(url)),
            Action::Palette => {
                self.link_choices = None;
                self.palette_query.clear();
                self.palette_sel = 0;
                self.mode = Mode::Palette;
            }
            Action::Help => self.mode = Mode::Help,
            Action::Suspend if cfg!(windows) => {
                return self
                    .say("Windows has no job control; open another terminal tab instead".into());
            }
            Action::Suspend => self.suspend = true,
            Action::EditMessage
            | Action::DeleteMessage
            | Action::TogglePin
            | Action::RemindMessage
                if self.tab != Tab::Chat || self.focus == Focus::Sidebar => {}
            Action::RemindMessage => {
                self.cmdline = "remind ".into();
                self.mode = Mode::Command;
                return self.say("remind in 30m, 2h, 1d, tomorrow, at 14:30, or `done`".into());
            }
            Action::EditMessage => {
                if let Some(m) = self.selected_message().cloned() {
                    return self.start_edit(m);
                }
            }
            Action::DeleteMessage => {
                if let Some(m) = self.selected_message() {
                    if m.author_id != self.data.me {
                        return self.say("you can only delete your own messages".into());
                    }
                    self.confirm_delete = Some((m.channel_id.clone(), m.id.clone()));
                    self.mode = Mode::Confirm;
                }
            }
            Action::TogglePin => {
                if let Some(m) = self.selected_message() {
                    return vec![Command::Pin {
                        channel_id: m.channel_id.clone(),
                        message_id: m.id.clone(),
                        pinned: !m.pinned,
                    }];
                }
            }
            Action::ShowPins => {
                let pins: Vec<Message> = self
                    .current_channel()
                    .and_then(|c| self.data.messages.get(&c.id))
                    .into_iter()
                    .flatten()
                    .filter(|m| m.pinned)
                    .cloned()
                    .collect();
                let name = self
                    .current_channel()
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                self.results_title = format!("{} pinned in {name}", pins.len());
                self.results = pins;
                self.results_sel = 0;
                self.mode = Mode::Results;
            }
            Action::OpenAttachment => self.attachment_action(AttachAction::Open),
            Action::SaveAttachment => self.attachment_action(AttachAction::Save),
            Action::Search => {
                self.search_query.clear();
                self.mode = Mode::Search;
            }
            Action::Quit => {
                if self.thread.is_some() {
                    self.thread = None;
                    self.focus = Focus::Messages;
                } else {
                    self.quit = true;
                }
            }
            Action::GoTab(t) => return self.go_tab(t),
            Action::NextTab => {
                return self.go_tab(match self.tab {
                    Tab::Activity => Tab::Chat,
                    Tab::Chat => Tab::Desk,
                    Tab::Desk => Tab::Analytics,
                    Tab::Analytics => Tab::Activity,
                });
            }
            Action::PrevTab => {
                return self.go_tab(match self.tab {
                    Tab::Activity => Tab::Analytics,
                    Tab::Chat => Tab::Activity,
                    Tab::Desk => Tab::Chat,
                    Tab::Analytics => Tab::Desk,
                });
            }
            Action::NextUnread | Action::PrevUnread => {
                let n = self.data.channels.len();
                let forward = action == Action::NextUnread;
                let found = (1..n)
                    .map(|i| {
                        if forward {
                            (self.channel + i) % n
                        } else {
                            (self.channel + n - i) % n
                        }
                    })
                    .find(|&i| self.data.channels[i].unread > 0);
                return match found {
                    Some(i) => self.open_channel(i),
                    None => self.say("no unread conversations".into()),
                };
            }
            Action::React => {
                if self.tab == Tab::Chat
                    && self.focus != Focus::Sidebar
                    && self.selected_message().is_some()
                {
                    self.react_sel = 0;
                    self.mode = Mode::React;
                }
            }
            Action::TicketClose => return self.ticket_status(TicketStatus::Closed),
            // `s` asks until when; `:snooze 2h` does it directly.
            Action::TicketSnooze if self.tab == Tab::Desk && self.selected_ticket().is_some() => {
                self.cmdline = "snooze ".into();
                self.mode = Mode::Command;
                return self
                    .say("snooze until: 30m, 2h, 1d, tomorrow, 14:30 (enter alone: 4h)".into());
            }
            Action::TicketSnooze => {}
            Action::TicketReopen => return self.ticket_status(TicketStatus::Open),
            Action::TicketTags => {
                if self.tab == Tab::Desk
                    && let Some(t) = self.selected_ticket()
                {
                    if self.data.tags.is_empty() {
                        return self.say("this workspace has no tags".into());
                    }
                    self.tag_marks = t.tags.clone();
                    self.tag_sel = 0;
                    self.mode = Mode::Tags;
                }
            }
            Action::TicketAssignMe if self.tab == Tab::Desk && !self.marked.is_empty() => {
                let ticket_ids = std::mem::take(&mut self.marked);
                self.self_assigned.extend(ticket_ids.iter().cloned());
                return vec![Command::BulkAssign {
                    ticket_ids,
                    user_id: self.data.me.clone(),
                }];
            }
            Action::TicketAssignMe => {
                if self.tab == Tab::Desk
                    && let Some(id) = self.selected_ticket().map(|t| t.id.clone())
                {
                    self.self_assigned.push(id.clone());
                    return vec![Command::AssignTicket {
                        ticket_id: id,
                        user_id: self.data.me.clone(),
                    }];
                }
            }
            Action::SetPresence(p) => return vec![Command::SetPresence(p)],
            Action::AskAi => {
                self.cmdline = "ai ".into();
                self.mode = Mode::Command;
            }
            Action::SwitchProfile(name) => {
                if name == self.profile {
                    return self.say(format!("already on {name}"));
                }
                if !self.profiles.contains(&name) {
                    return self.say(format!(
                        "no profile `{name}` in config ({})",
                        self.profiles.join(", ")
                    ));
                }
                self.switch_to = Some(name);
            }
            Action::OpenChannel(i) => return self.open_channel(i),
            Action::OpenTicket(i) => {
                self.tab = Tab::Desk;
                self.ticket_sel = i;
                self.mark_ticket_read();
            }
        }
        vec![]
    }

    fn go_tab(&mut self, tab: Tab) -> Vec<Command> {
        self.tab = tab;
        match tab {
            Tab::Chat => self.mark_channel_read(),
            Tab::Desk => {
                self.mark_ticket_read();
                vec![]
            }
            Tab::Activity => vec![],
            // Fresh numbers each time the tab is opened.
            Tab::Analytics => vec![Command::LoadAnalytics {
                days: self.analytics_days,
            }],
        }
    }

    /// `r` in Analytics: the next range (7 → 30 → 90 days), loaded at once.
    fn next_analytics_range(&mut self) -> Vec<Command> {
        self.analytics_days = match self.analytics_days {
            7 => 30,
            30 => 90,
            _ => 7,
        };
        self.say(format!("loading the last {} days…", self.analytics_days));
        vec![Command::LoadAnalytics {
            days: self.analytics_days,
        }]
    }

    fn move_by(&mut self, delta: i64) {
        let step = |cur: usize, len: usize| -> usize {
            if len == 0 {
                return 0;
            }
            (cur as i64 + delta).clamp(0, len as i64 - 1) as usize
        };
        match self.tab {
            Tab::Analytics => {}
            Tab::Activity => self.activity_sel = step(self.activity_sel, self.data.activity.len()),
            Tab::Desk => {
                self.ticket_sel = step(self.ticket_sel, self.visible_tickets().len());
                self.mark_ticket_read();
            }
            Tab::Chat => match self.focus {
                Focus::Sidebar => {
                    let i = step(self.channel, self.data.channels.len());
                    if i != self.channel {
                        // Opening is local; the read marker is sent on Enter.
                        self.channel = i;
                        self.thread = None;
                        self.follow = true;
                        self.msg_sel = self.top_level().len().saturating_sub(1);
                    }
                }
                Focus::Messages => {
                    let len = self.top_level().len();
                    self.msg_sel = step(self.msg_sel, len);
                    self.follow = self.msg_sel + 1 >= len;
                }
                Focus::Thread => {
                    self.thread_sel = step(self.thread_sel, self.thread_messages().len())
                }
            },
        }
    }

    fn open(&mut self) -> Vec<Command> {
        match self.tab {
            Tab::Analytics => vec![],
            Tab::Activity => {
                let Some(a) = self.data.activity.get_mut(self.activity_sel) else {
                    return vec![];
                };
                a.read = true;
                match a.target.clone() {
                    Target::Ticket(id) => {
                        let i = self.visible_tickets().iter().position(|t| t.id == id);
                        match i {
                            Some(i) => self.apply(Action::OpenTicket(i)),
                            None => self.say("that ticket is closed".into()),
                        }
                    }
                    Target::Message {
                        channel_id,
                        message_id,
                    } => self.jump_to_message(&channel_id, &message_id),
                }
            }
            Tab::Chat => match self.focus {
                Focus::Sidebar => {
                    self.focus = Focus::Messages;
                    self.mark_channel_read()
                }
                Focus::Messages => {
                    if let Some(m) = self.selected_message() {
                        let id = m.id.clone();
                        self.open_thread(id);
                    }
                    vec![]
                }
                Focus::Thread => vec![],
            },
            Tab::Desk => vec![],
        }
    }

    fn open_thread(&mut self, root: Id) {
        self.thread = Some(root);
        self.focus = Focus::Thread;
        self.thread_sel = self.thread_messages().len().saturating_sub(1);
    }

    fn open_channel(&mut self, i: usize) -> Vec<Command> {
        if i >= self.data.channels.len() {
            return vec![];
        }
        self.tab = Tab::Chat;
        self.channel = i;
        self.thread = None;
        self.focus = Focus::Messages;
        self.follow = true;
        self.msg_sel = self.top_level().len().saturating_sub(1);
        self.mark_channel_read()
    }

    fn jump_to_message(&mut self, channel_id: &str, message_id: &str) -> Vec<Command> {
        let Some(ci) = self.data.channels.iter().position(|c| c.id == channel_id) else {
            return vec![];
        };
        let cmds = self.open_channel(ci);
        let msg = self
            .data
            .messages
            .get(channel_id)
            .and_then(|l| l.iter().find(|m| m.id == message_id))
            .cloned();
        match msg.and_then(|m| m.thread_root.clone().map(|r| (r, m.id))) {
            Some((root, reply)) => {
                if let Some(i) = self.top_level().iter().position(|m| m.id == root) {
                    self.msg_sel = i;
                    self.follow = false;
                }
                self.open_thread(root);
                if let Some(i) = self.thread_messages().iter().position(|m| m.id == reply) {
                    self.thread_sel = i;
                }
            }
            None => {
                if let Some(i) = self.top_level().iter().position(|m| m.id == message_id) {
                    self.msg_sel = i;
                    self.follow = i + 1 >= self.top_level().len();
                }
            }
        }
        cmds
    }

    /// Opening a channel: marks it read unless `[ui] mark_read = "manual"`.
    fn mark_channel_read(&mut self) -> Vec<Command> {
        if self.mark_read == outpost_core::config::MarkRead::Manual {
            return vec![];
        }
        self.mark_channel_read_now()
    }

    /// `:read`: marks the open channel read whatever the setting.
    /// `:status 🏖 On holiday for week`, `:status clear`. The first word is the
    /// emoji when it isn't a plain word (else 💬); a trailing `for 30m|1h|2h|
    /// today|week` sets when it clears.
    fn custom_status(&mut self, rest: &str) -> Vec<Command> {
        if rest == "clear" {
            self.say("clearing your status…".into());
            return vec![Command::ClearCustomStatus];
        }
        let mut words: Vec<&str> = rest.split_whitespace().collect();
        let mut clear_after = "never".to_owned();
        if words.len() >= 2 && words[words.len() - 2] == "for" {
            let when = words[words.len() - 1];
            if ["30m", "1h", "2h", "today", "week"].contains(&when) {
                clear_after = when.to_owned();
                words.truncate(words.len() - 2);
            }
        }
        let emoji = match words.first() {
            Some(w) if !w.chars().any(|c| c.is_alphanumeric()) => words.remove(0).to_owned(),
            _ => "💬".to_owned(),
        };
        let text = (!words.is_empty()).then(|| words.join(" "));
        let shown = CustomStatus {
            emoji: emoji.clone(),
            text: text.clone(),
        }
        .line();
        self.say(format!(
            "status: {shown}{}",
            if clear_after == "never" {
                String::new()
            } else {
                format!(" · clears after {clear_after}")
            }
        ));
        vec![Command::SetCustomStatus {
            emoji,
            text,
            clear_after,
        }]
    }

    /// `:jira …` on the selected message: Inbox's Jira ticket draft for it.
    fn ticket_draft(&mut self, action: DraftAction) -> Vec<Command> {
        let Some(m) = self.selected_message() else {
            return self.say("select a message first (Chat)".into());
        };
        let has_draft = m.ticket_draft.is_some();
        let message_id = m.id.clone();
        let text = match (&action, has_draft) {
            (DraftAction::Create, true) => {
                return self.say(
                    "this message has a draft: :jira accept, reject, refresh or title".into(),
                );
            }
            (DraftAction::Create, false) => "asking Inbox to draft a Jira ticket…",
            (_, false) => {
                return self.say("no Jira draft on this message: :jira drafts one".into());
            }
            (DraftAction::Accept { .. }, _) => "creating the Jira ticket…",
            (DraftAction::Reject, _) => "rejecting the draft…",
            (DraftAction::Refresh, _) => "redrafting…",
            (DraftAction::Retitle { .. }, _) => "renaming the draft…",
        };
        self.say(text.into());
        vec![Command::TicketDraft { message_id, action }]
    }

    /// `:spam`, `:spam block`: the selected ticket to Spam (and its sender blocked).
    fn mark_spam(&mut self, block: bool) -> Vec<Command> {
        if self.tab != Tab::Desk {
            return self.say("spam is for help desk tickets (Desk)".into());
        }
        let Some(t) = self.selected_ticket() else {
            return self.say("select a ticket first".into());
        };
        let ticket_id = t.id.clone();
        let who = t.customer.clone();
        self.say(if block {
            format!("marking as spam and blocking {who}…")
        } else {
            format!("marking as spam (from {who})…")
        });
        vec![Command::MarkSpam { ticket_id, block }]
    }

    /// `:block`, `:unblock`: the selected ticket's customer (loaded with `I`).
    fn set_blocked(&mut self, blocked: bool) -> Vec<Command> {
        let Some(t) = self.selected_ticket().filter(|_| self.tab == Tab::Desk) else {
            return self.say("select a ticket first (Desk)".into());
        };
        let ticket_id = t.id.clone();
        let Some(Some(c)) = self.customers.get(&ticket_id) else {
            self.customer_panel = true;
            return self.say("loading the customer (I); run it again once it shows".into());
        };
        let contact_id = c.id.clone();
        self.say(format!(
            "{} {}…",
            if blocked { "blocking" } else { "unblocking" },
            c.name
        ));
        vec![Command::SetCustomerBlocked {
            ticket_id,
            contact_id,
            blocked,
        }]
    }

    /// `:read all`: every conversation and the whole Activity list marked read.
    fn read_all(&mut self) -> Vec<Command> {
        let mut cmds = Vec::new();
        for c in self
            .data
            .channels
            .iter_mut()
            .filter(|c| c.unread > 0 || c.mentions > 0)
        {
            c.unread = 0;
            c.mentions = 0;
            cmds.push(Command::MarkRead {
                channel_id: c.id.clone(),
            });
        }
        let activity = self.data.activity.iter().filter(|a| !a.read).count();
        for a in &mut self.data.activity {
            a.read = true;
        }
        let n = cmds.len();
        let text = match (n, activity) {
            (0, 0) => "nothing unread".to_owned(),
            _ => format!(
                "marked {n} conversation{} and {activity} activity item{} read",
                if n == 1 { "" } else { "s" },
                if activity == 1 { "" } else { "s" }
            ),
        };
        self.say(text);
        cmds
    }

    fn mark_channel_read_now(&mut self) -> Vec<Command> {
        let Some(c) = self.data.channels.get_mut(self.channel) else {
            return vec![];
        };
        if c.unread == 0 && c.mentions == 0 {
            return vec![];
        }
        c.unread = 0;
        c.mentions = 0;
        vec![Command::MarkRead {
            channel_id: c.id.clone(),
        }]
    }

    fn mark_ticket_read(&mut self) {
        let id = self.selected_ticket().map(|t| t.id.clone());
        if let Some(t) = id.and_then(|id| self.data.tickets.iter_mut().find(|t| t.id == id)) {
            t.unread = false;
        }
    }

    fn ticket_status(&mut self, status: TicketStatus) -> Vec<Command> {
        if self.tab != Tab::Desk {
            return vec![];
        }
        if !self.marked.is_empty() {
            return vec![Command::BulkTicketStatus {
                ticket_ids: std::mem::take(&mut self.marked),
                status,
                until: None,
            }];
        }
        match self.selected_ticket() {
            Some(t) if t.status != status => vec![Command::SetTicketStatus {
                ticket_id: t.id.clone(),
                status,
                until: None,
            }],
            _ => vec![],
        }
    }

    /// Text back from `$EDITOR`: replaces the composer, keeps insert mode.
    pub fn set_composer_from_editor(&mut self, text: String) {
        let text = text.trim_end_matches('\n').to_owned();
        let Some(compose) = self.desk_compose.take() else {
            self.composer = text;
            self.mode = Mode::Insert;
            return;
        };
        // Desk replies go out as email: parse the header, then confirm (ADR-0010).
        let mut header = None;
        let parsed = if compose.note || compose.channel != outpost_core::model::TicketChannel::Email
        {
            Ok((compose.defaults.clone(), text.trim().to_owned()))
        } else if compose.new_email {
            outpost_core::compose::parse_new_email(&text).map(|(from, subject, r, body)| {
                header = Some((from, subject));
                (r, body)
            })
        } else {
            outpost_core::compose::parse_reply(&text, &compose.defaults)
        };
        self.composer = self
            .drafts
            .get(&self.composer_key)
            .cloned()
            .unwrap_or_default();
        match parsed {
            Err(e) => {
                // Reopen the editor with the problem written at the top.
                self.composer = outpost_core::compose::with_error(&text, &e);
                self.desk_compose = Some(compose);
                self.editor_request = true;
                self.flash = Some((e, Instant::now()));
            }
            Ok((_, body)) if body.is_empty() => {
                self.mode = Mode::Normal;
                self.say("empty, nothing sent".into());
            }
            Ok((recipients, body)) => {
                self.desk_pending = Some(DeskPending {
                    compose,
                    raw: text,
                    body,
                    recipients,
                    header,
                });
                self.mode = Mode::Confirm;
            }
        }
    }

    /// The editor gave up: forget a Desk compose in progress.
    pub fn editor_failed(&mut self) {
        if self.desk_compose.take().is_some() {
            self.composer = self
                .drafts
                .get(&self.composer_key)
                .cloned()
                .unwrap_or_default();
            self.mode = Mode::Normal;
        }
    }

    /// `:reply <name>`: a reply to the selected ticket, starting from a saved reply.
    fn saved_reply(&mut self, name: &str) -> Vec<Command> {
        let Some(text) = self.replies.get(name).cloned() else {
            let names: Vec<&str> = self.replies.keys().map(String::as_str).collect();
            return self.say(if names.is_empty() {
                "no saved replies: add them under [replies] in the config".into()
            } else {
                format!("no saved reply `{name}`; there are: {}", names.join(", "))
            });
        };
        let Some(t) = self.selected_ticket() else {
            return self.say("select a ticket first (Desk)".into());
        };
        let customer = match self.customers.get(&t.id) {
            Some(Some(c)) => c.name.clone(),
            _ => t.customer.clone(),
        };
        self.desk_write(false, false, &text.replace("{customer}", &customer))
    }

    fn desk_write(&mut self, note: bool, all: bool, body: &str) -> Vec<Command> {
        let Some(t) = self.selected_ticket().cloned() else {
            return vec![];
        };
        let email = t.channel == outpost_core::model::TicketChannel::Email;
        if all && !email {
            return self.say("reply-all is for email; r replies to this chat".into());
        }
        let defaults = if note || !email {
            Recipients::default()
        } else {
            outpost_core::compose::reply_recipients(&t, all)
        };
        // The editor works on the composer buffer; park the chat draft first.
        self.sync_composer();
        let compose = DeskCompose {
            ticket_id: t.id.clone(),
            note,
            forward: None,
            new_email: false,
            defaults: defaults.clone(),
            channel: t.channel,
        };
        let draft = self
            .drafts
            .get(&compose.draft_key())
            .filter(|d| !d.trim().is_empty())
            .cloned();
        self.composer = match (draft, note || !email) {
            (Some(d), _) if body.is_empty() => d,
            (Some(d), _) => format!("{}\n\n{body}", d.trim_end()),
            (None, true) => body.to_owned(),
            (None, false) => outpost_core::compose::header_template(&defaults, body),
        };
        self.desk_compose = Some(compose);
        self.editor_request = true;
        vec![]
    }

    /// `N`: a new email; From starts as the selected conversation's inbox.
    fn desk_new(&mut self) -> Vec<Command> {
        let from = self
            .selected_ticket()
            .or(self.data.tickets.first())
            .map(|t| t.inbox.clone())
            .unwrap_or_default();
        self.sync_composer();
        let compose = DeskCompose {
            ticket_id: String::new(),
            note: false,
            forward: None,
            new_email: true,
            channel: Default::default(),
            defaults: Recipients::default(),
        };
        self.composer = self
            .drafts
            .get(&compose.draft_key())
            .filter(|d| !d.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| outpost_core::compose::new_email_template(&from));
        self.desk_compose = Some(compose);
        self.editor_request = true;
        vec![]
    }

    /// `F`: forward the conversation's last email; the editor body is the comment.
    fn desk_forward(&mut self) -> Vec<Command> {
        let Some(t) = self.selected_ticket().cloned() else {
            return vec![];
        };
        if t.channel != outpost_core::model::TicketChannel::Email {
            return self.say("forwarding is for email conversations".into());
        }
        let Some(m) = t
            .messages
            .iter()
            .rev()
            .find(|m| !m.note && !m.id.is_empty())
        else {
            return self
                .say("open the conversation first (Enter), then F forwards its last email".into());
        };
        self.sync_composer();
        let compose = DeskCompose {
            ticket_id: t.id.clone(),
            note: false,
            forward: Some(m.id.clone()),
            new_email: false,
            channel: Default::default(),
            defaults: Recipients::default(),
        };
        self.composer = self
            .drafts
            .get(&compose.draft_key())
            .filter(|d| !d.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| outpost_core::compose::header_template(&compose.defaults, ""));
        self.desk_compose = Some(compose);
        self.editor_request = true;
        vec![]
    }

    /// Tab: complete `@person`, `#channel` or `:emoji:` at the cursor (end).
    fn complete(&mut self) -> Vec<Command> {
        let start = self
            .composer
            .rfind(char::is_whitespace)
            .map(|i| i + 1)
            .unwrap_or(0);
        let word = self.composer[start..].to_owned();
        let (sigil, prefix) = match word.chars().next() {
            Some(c @ ('@' | '#' | ':')) => (c, word[1..].to_lowercase()),
            _ => return vec![],
        };
        let mut options: Vec<String> = match sigil {
            '@' => self
                .data
                .users
                .values()
                .filter(|u| u.id != self.data.me)
                .map(|u| format!("@{} ", u.name))
                .collect(),
            '#' => self
                .data
                .channels
                .iter()
                .filter(|c| c.kind == ChannelKind::Channel)
                .map(|c| format!("#{} ", c.name))
                .collect(),
            _ => super::markdown::SHORTCODES
                .iter()
                .map(|(k, _)| format!(":{k}: "))
                .chain(self.data.custom_emoji.iter().map(|n| format!(":{n}: ")))
                .collect(),
        };
        options.retain(|o| o[1..].to_lowercase().starts_with(&prefix));
        options.sort();
        options.dedup();
        match options.as_slice() {
            [] => self.say(format!("nothing matches {word}")),
            [one] => {
                self.composer.replace_range(start.., one);
                vec![]
            }
            many => {
                // Extend to the common prefix and show the candidates.
                let common = many
                    .iter()
                    .skip(1)
                    .fold(many[0].trim_end().to_owned(), |acc, o| {
                        acc.chars()
                            .zip(o.chars())
                            .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
                            .map(|(a, _)| a)
                            .collect()
                    });
                if common.len() > word.len() {
                    self.composer.replace_range(start.., &common);
                }
                let shown: Vec<&str> = many.iter().take(8).map(|o| o.trim_end()).collect();
                self.say(shown.join("  "))
            }
        }
    }

    fn start_edit(&mut self, m: Message) -> Vec<Command> {
        if m.author_id != self.data.me {
            return self.say("you can only edit your own messages".into());
        }
        // Park the draft; the composer holds the message being edited.
        self.sync_composer();
        self.editing = Some((m.channel_id.clone(), m.id.clone()));
        self.composer = m.text.clone();
        if self.focus == Focus::Sidebar {
            self.focus = Focus::Messages;
        }
        self.mode = Mode::Insert;
        vec![]
    }

    fn edit_last_own(&mut self) -> Vec<Command> {
        let list = if self.focus == Focus::Thread {
            self.thread_messages()
        } else {
            self.top_level()
        };
        match list
            .iter()
            .rev()
            .find(|m| m.author_id == self.data.me)
            .map(|m| (*m).clone())
        {
            Some(m) => self.start_edit(m),
            None => vec![],
        }
    }

    fn send(&mut self) -> Vec<Command> {
        if let Some((channel_id, message_id)) = self.editing.take() {
            let text = std::mem::take(&mut self.composer).trim().to_owned();
            self.composer = self
                .drafts
                .get(&self.composer_key)
                .cloned()
                .unwrap_or_default();
            self.mode = Mode::Normal;
            if text.is_empty() {
                return self.say("empty edit ignored; dd deletes a message".into());
            }
            return vec![Command::Edit {
                channel_id,
                message_id,
                text,
            }];
        }
        let text = self.composer.trim().to_owned();
        let Some(c) = self.current_channel() else {
            return vec![];
        };
        if text.is_empty() && self.pending_files.is_empty() {
            return vec![];
        }
        let thread_root = if self.focus == Focus::Thread {
            self.thread.clone()
        } else {
            None
        };
        let cmd = Command::Send {
            channel_id: c.id.clone(),
            text,
            thread_root,
            files: std::mem::take(&mut self.pending_files),
        };
        self.composer.clear();
        if self.focus != Focus::Thread {
            self.follow = true;
        }
        let mut out = vec![cmd];
        out.extend(self.typing(false));
        out
    }

    fn sort_tickets(&mut self) {
        self.data.tickets.sort_by_key(|t| t.waiting_since);
    }

    // ---- backend events and time -------------------------------------------

    pub fn on_event(&mut self, event: Event) {
        match event {
            Event::SearchResults { query, messages } => {
                if self.mode == Mode::Results && query == self.search_query.trim() {
                    for m in messages {
                        if !self.results.iter().any(|r| r.id == m.id) {
                            self.results.push(m);
                        }
                    }
                    self.results.sort_by_key(|m| std::cmp::Reverse(m.at));
                    self.results_title = format!(
                        "{} results for “{}” (this device + server)",
                        self.results.len(),
                        query
                    );
                }
            }
            Event::MessageDeleted {
                channel_id,
                message_id,
            } => {
                if let Some(list) = self.data.messages.get_mut(&channel_id) {
                    list.retain(|m| m.id != message_id);
                }
                self.clamp_selection();
            }
            Event::MessagesLoaded {
                channel_id,
                mut messages,
            } => {
                // Keep what arrived live while the page loaded (newer than it, not in it).
                let newest = messages.iter().map(|m| m.at).max().unwrap_or(i64::MIN);
                if let Some(old) = self.data.messages.get(&channel_id) {
                    let extra: Vec<Message> = old
                        .iter()
                        .filter(|o| o.at >= newest && !messages.iter().any(|m| m.id == o.id))
                        .cloned()
                        .collect();
                    messages.extend(extra);
                }
                messages.sort_by_key(|m| m.at);
                self.data.messages.insert(channel_id.clone(), messages);
                if self.current_channel().is_some_and(|c| c.id == channel_id) && self.follow {
                    self.msg_sel = self.top_level().len().saturating_sub(1);
                }
            }
            Event::ChannelsUpdated(channels) => {
                let open = self.current_channel().map(|c| c.id.clone());
                self.data.channels = channels;
                self.channel = open
                    .and_then(|id| self.data.channels.iter().position(|c| c.id == id))
                    .unwrap_or(0);
                self.arrange_channels();
                self.clamp_selection();
            }
            Event::Resynced(snap) => {
                // Keep the user where they were: same channel, same ticket, loaded history.
                let open = self.current_channel().map(|c| c.id.clone());
                let ticket = self.selected_ticket().map(|t| t.id.clone());
                let mut snap = snap;
                for (k, v) in std::mem::take(&mut self.data.messages) {
                    snap.messages.entry(k).or_insert(v);
                }
                self.data = snap;
                self.requested.clear();
                self.sort_tickets();
                self.channel = open
                    .and_then(|id| self.data.channels.iter().position(|c| c.id == id))
                    .unwrap_or(0);
                self.arrange_channels();
                if let Some(i) =
                    ticket.and_then(|id| self.visible_tickets().iter().position(|t| t.id == id))
                {
                    self.ticket_sel = i;
                }
                self.clamp_selection();
            }
            Event::MessageCreated(m) => self.message_created(m),
            Event::MessageUpdated(m) => {
                if let Some(slot) = self
                    .data
                    .messages
                    .get_mut(&m.channel_id)
                    .and_then(|l| l.iter_mut().find(|x| x.id == m.id))
                {
                    *slot = m;
                }
            }
            Event::Typing {
                channel_id,
                thread_root,
                user_id,
            } => {
                let list = self
                    .typing
                    .entry(typing_bucket(&channel_id, thread_root.as_deref()))
                    .or_default();
                list.retain(|(u, _)| u != &user_id);
                list.push((user_id, Instant::now() + TYPING_FOR));
            }
            Event::PresenceChanged { user_id, presence } => {
                if let Some(u) = self.data.users.get_mut(&user_id) {
                    u.presence = presence;
                }
            }
            Event::TicketUpdated(t) => {
                let was_mine = self
                    .data
                    .tickets
                    .iter()
                    .find(|x| x.id == t.id)
                    .is_some_and(|x| x.assignee.as_deref() == Some(self.data.me.as_str()));
                let now_mine = t.assignee.as_deref() == Some(self.data.me.as_str());
                if now_mine && !was_mine && !self.self_assigned.contains(&t.id) {
                    self.notify_about(
                        &t.id,
                        t.customer.clone(),
                        "assigned to you",
                        &t.subject,
                        None,
                    );
                }
                self.self_assigned.retain(|id| id != &t.id);
                let selected = self.selected_ticket().map(|x| x.id.clone());
                match self.data.tickets.iter_mut().find(|x| x.id == t.id) {
                    Some(slot) => *slot = t,
                    None => self.data.tickets.push(t),
                }
                self.sort_tickets();
                if let Some(i) =
                    selected.and_then(|id| self.visible_tickets().iter().position(|x| x.id == id))
                {
                    self.ticket_sel = i;
                }
                self.ticket_sel = self
                    .ticket_sel
                    .min(self.visible_tickets().len().saturating_sub(1));
            }
            Event::CustomEmojiUpdated(names) => self.data.custom_emoji = names,
            Event::AnalyticsLoaded(a) => {
                self.analytics = Some(a);
                if self
                    .flash
                    .as_ref()
                    .is_some_and(|(m, _)| m.starts_with("loading the last"))
                {
                    self.flash = None;
                }
            }
            Event::Notice(text) => self.flash = Some((text, Instant::now())),
            Event::ThreadsLoaded(threads) => {
                let new = threads.iter().filter(|t| t.unread > 0).count();
                self.results = threads
                    .into_iter()
                    .map(|t| {
                        let mut m = t.root;
                        let head = match (t.unread, t.mention) {
                            (0, _) => format!("{} replies", t.replies),
                            (n, true) => format!("● {n} new, mentions you"),
                            (n, false) => format!("● {n} new of {}", t.replies),
                        };
                        m.text = format!("{head} · {}", m.text);
                        m
                    })
                    .collect();
                self.results_sel = 0;
                self.results_title = format!(
                    "{} threads you follow · {new} with new replies · enter opens",
                    self.results.len()
                );
                self.results_threads = true;
                self.mode = Mode::Results;
            }
            Event::TicketRemoved { ticket_id } => {
                self.data.tickets.retain(|t| t.id != ticket_id);
                self.ticket_sel = self
                    .ticket_sel
                    .min(self.visible_tickets().len().saturating_sub(1));
            }
            Event::StatusChanged { user_id, status } => {
                if let Some(u) = self.data.users.get_mut(&user_id) {
                    u.status = status;
                }
            }
            Event::CustomerLoaded {
                ticket_id,
                customer,
            } => {
                self.customers.insert(ticket_id, customer);
            }
            Event::CallChanged {
                channel_id,
                active,
                video,
                participants,
                started_at,
            } => self.call_changed(channel_id, active, video, participants, started_at),
            Event::ActivityAdded(a) => {
                if a.kind == ActivityKind::Reminder {
                    let place = match &a.target {
                        Target::Message { channel_id, .. } => self
                            .data
                            .channels
                            .iter()
                            .find(|c| &c.id == channel_id)
                            .map(|c| match c.kind {
                                ChannelKind::Channel => format!("#{}", c.name),
                                ChannelKind::Direct => c.name.clone(),
                            })
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    let key = format!("reminder-{}", a.at);
                    self.notify_about(&key, "⏰ Reminder".into(), &place, &a.summary.clone(), None);
                }
                self.data.activity.insert(0, a)
            }
        }
    }

    /// A call started, changed or ended. A call you're not in that started in
    /// the last two minutes notifies, unless the conversation is muted or
    /// notifications are paused in Inbox. Calls already going on when outpost
    /// connects (the server lists them) only get the 📹.
    fn call_changed(
        &mut self,
        channel_id: Id,
        active: bool,
        video: bool,
        participants: Vec<Id>,
        started_at: i64,
    ) {
        if !active || participants.is_empty() {
            self.calls.remove(&channel_id);
            return;
        }
        let new = !self.calls.contains_key(&channel_id);
        let me_in = participants.contains(&self.data.me);
        let caller = participants.first().cloned();
        self.calls.insert(channel_id.clone(), participants);
        let Some(c) = self.data.channels.iter().find(|c| c.id == channel_id) else {
            return;
        };
        let fresh = started_at == 0 || now_secs() * 1000 - started_at < 120_000;
        if !new || !fresh || me_in || c.muted || self.data.notify.paused {
            return;
        }
        let place = match c.kind {
            ChannelKind::Channel => format!("#{}", c.name),
            ChannelKind::Direct => String::new(),
        };
        let who = caller
            .as_deref()
            .map(|u| self.user_name(u).to_owned())
            .unwrap_or_default();
        let kind = if video {
            "📹 video call"
        } else {
            "📞 call"
        };
        let title = format!("{kind} · {who}");
        self.notify_about(
            &format!("call-{channel_id}"),
            title,
            &place,
            "g v in outpost joins it in the browser",
            caller.as_deref(),
        );
    }

    /// `g v`: the conversation in Inbox's web app, where its call starts or joins.
    fn join_call(&mut self) -> Vec<Command> {
        let Some(c) = self.data.channels.get(self.channel) else {
            return vec![];
        };
        let url = format!(
            "{}/dashboard/teamchat/{}",
            self.web_url.trim_end_matches('/'),
            c.id
        );
        let hint = if self.calls.contains_key(&c.id) {
            "click Join there"
        } else {
            "start the call there"
        };
        self.media_requests.push(MediaRequest::OpenUrl(url));
        self.say(format!("opening the conversation in Inbox: {hint}"))
    }

    /// Queues a desktop notification unless notifications are off, do not
    /// disturb or quiet hours apply, or the same conversation notified in the
    /// last 5 seconds.
    fn notify_about(
        &mut self,
        key: &str,
        title: String,
        subtitle: &str,
        body: &str,
        from: Option<&str>,
    ) {
        let dnd = self.dnd_until.is_some_and(|u| u > now_secs());
        if !self.notify.enabled || dnd || self.notify.quiet.is_some_and(in_quiet_hours) {
            return;
        }
        if self
            .last_notice
            .get(key)
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        self.last_notice.insert(key.to_owned(), Instant::now());
        // The beginning of the message, on one line.
        let clean = super::markdown::clean(body)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let mut body: String = clean.chars().take(140).collect();
        if clean.chars().count() > 140 {
            body.push('…');
        }
        let avatar = from.and_then(|id| {
            let url = self.data.users.get(id)?.avatar.clone()?;
            Some((id.to_owned(), url))
        });
        self.notices.push(super::notify::Notice {
            title,
            subtitle: subtitle.to_owned(),
            body,
            avatar,
            image: None,
        });
    }

    fn message_created(&mut self, m: Message) {
        // A message already on screen (sent here, then echoed back) is replaced, never shown twice.
        if let Some(slot) = self
            .data
            .messages
            .get_mut(&m.channel_id)
            .and_then(|l| l.iter_mut().find(|x| x.id == m.id))
        {
            *slot = m;
            return;
        }
        // Events ("joined the channel", calls) are shown, never announced or counted.
        let event = m.system.is_some();
        if m.author_id != self.data.me && !event {
            let me_tag = format!("@{}", self.user_name(&self.data.me));
            let channel = self
                .data
                .channels
                .iter()
                .find(|c| c.id == m.channel_id)
                .cloned();
            let direct = channel
                .as_ref()
                .is_some_and(|c| c.kind == ChannelKind::Direct);
            let reply_to_me = m.thread_root.as_ref().is_some_and(|r| {
                self.data
                    .messages
                    .get(&m.channel_id)
                    .and_then(|l| l.iter().find(|x| &x.id == r))
                    .is_some_and(|root| root.author_id == self.data.me)
            });
            let visible = self.focused
                && self.tab == Tab::Chat
                && self.current_channel().is_some_and(|c| c.id == m.channel_id);
            let mentioned = m.mentions_me || m.text.contains(&me_tag);
            // Inbox's own settings: paused or muted → nothing; "All" → every
            // message; "Mentions" → mentions, direct messages, replies to you.
            let wanted = match channel.as_ref().and_then(|c| self.data.notify.level_for(c)) {
                None if channel.is_some() => false,
                Some(outpost_core::model::NotifyLevel::All) => true,
                _ => direct || reply_to_me || mentioned,
            };
            if wanted && !visible {
                let who = self.user_name(&m.author_id).to_owned();
                let title = match &channel {
                    Some(c) if !direct => format!("{who} · #{}", c.name),
                    _ => who,
                };
                let why = if direct {
                    "direct message"
                } else if mentioned {
                    "mentioned you"
                } else if reply_to_me {
                    "replied to your thread"
                } else {
                    "new message"
                };
                let text = if m.text.trim().is_empty() && !m.attachments.is_empty() {
                    format!("📎 {}", m.attachments[0].name)
                } else {
                    m.text.clone()
                };
                self.notify_about(&m.channel_id, title, why, &text, Some(&m.author_id));
            }
        }
        for bucket in [
            m.channel_id.clone(),
            typing_bucket(&m.channel_id, m.thread_root.as_deref()),
        ] {
            if let Some(list) = self.typing.get_mut(&bucket) {
                list.retain(|(u, _)| u != &m.author_id);
            }
        }
        let mine = m.author_id == self.data.me;
        let viewing =
            self.tab == Tab::Chat && self.current_channel().is_some_and(|c| c.id == m.channel_id);
        if !mine && !viewing && !event {
            let mentioned = m.mentions_me
                || m.text
                    .contains(&format!("@{}", self.user_name(&self.data.me)));
            if let Some(c) = self.data.channels.iter_mut().find(|c| c.id == m.channel_id) {
                c.unread += 1;
                let direct = c.kind == ChannelKind::Direct;
                if mentioned || direct {
                    c.mentions += 1;
                    let kind = if direct {
                        ActivityKind::Direct
                    } else {
                        ActivityKind::Mention
                    };
                    let actor = self.user_name(&m.author_id).to_owned();
                    let target = Target::Message {
                        channel_id: m.channel_id.clone(),
                        message_id: m.id.clone(),
                    };
                    self.data.activity.insert(
                        0,
                        Activity {
                            kind,
                            at: m.at,
                            actor,
                            summary: m.text.clone(),
                            target,
                            read: false,
                        },
                    );
                    self.activity_sel +=
                        usize::from(self.tab == Tab::Activity && !self.data.activity.is_empty());
                }
            }
        }
        let top_level = m.thread_root.is_none();
        self.data
            .messages
            .entry(m.channel_id.clone())
            .or_default()
            .push(m);
        if viewing && top_level && self.follow {
            self.msg_sel = self.top_level().len().saturating_sub(1);
        }
        if viewing && !top_level && self.thread.is_some() {
            self.thread_sel = self.thread_messages().len().saturating_sub(1);
        }
    }

    fn clamp_selection(&mut self) {
        self.msg_sel = self.msg_sel.min(self.top_level().len().saturating_sub(1));
        self.ticket_sel = self
            .ticket_sel
            .min(self.visible_tickets().len().saturating_sub(1));
        self.activity_sel = self
            .activity_sel
            .min(self.data.activity.len().saturating_sub(1));
        if self
            .thread
            .as_ref()
            .is_some_and(|r| !self.thread_messages().iter().any(|m| &m.id == r))
        {
            self.thread = None;
            if self.focus == Focus::Thread {
                self.focus = Focus::Messages;
            }
        }
    }

    pub fn on_tick(&mut self) {
        let now = Instant::now();
        for list in self.typing.values_mut() {
            list.retain(|(_, until)| *until > now);
        }
        if self
            .flash
            .as_ref()
            .is_some_and(|(_, at)| now.duration_since(*at) > FLASH_FOR)
        {
            self.flash = None;
        }
    }
}

/// Typing state is kept per channel and per thread, as Inbox sends it.
fn typing_bucket(channel_id: &str, thread: Option<&str>) -> String {
    match thread {
        Some(t) => format!("{channel_id}::{t}"),
        None => channel_id.to_owned(),
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

/// Subsequence match, case-insensitive. Higher is better: consecutive runs
/// and matches at word starts score more, longer labels score less.
pub fn fuzzy_score(query: &str, label: &str) -> Option<i64> {
    // ponytail: hand-rolled subsequence scorer; switch to nucleo-matcher if lists reach thousands of items.
    let label_lc: Vec<char> = label.to_lowercase().chars().collect();
    let mut score = 0i64;
    let mut pos = 0usize;
    let mut prev: Option<usize> = None;
    for q in query.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let found = (pos..label_lc.len()).find(|&i| label_lc[i] == q)?;
        score += 10;
        if prev.is_some_and(|p| p + 1 == found) {
            score += 15;
        }
        if found == 0 || !label_lc[found - 1].is_alphanumeric() {
            score += 20;
        }
        prev = Some(found);
        pos = found + 1;
    }
    Some(score - label_lc.len() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use outpost_core::demo;

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }
    fn code(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }
    fn app() -> App {
        App::new(demo::snapshot(1_000_000), true)
    }
    fn typed(app: &mut App, s: &str) -> Vec<Command> {
        s.chars().flat_map(|c| app.on_key(key(c))).collect()
    }

    #[test]
    fn insert_and_send() {
        let mut a = app();
        typed(&mut a, "i");
        assert_eq!(a.mode, Mode::Insert);
        typed(&mut a, "hello");
        let mut cmds = a.on_key(code(KeyCode::Enter));
        cmds.retain(|c| !matches!(c, Command::Typing { .. }));
        assert_eq!(
            cmds,
            vec![Command::Send {
                channel_id: "backend".into(),
                text: "hello".into(),
                thread_root: None,
                files: vec![],
            }]
        );
        assert!(a.composer.is_empty());
    }

    #[test]
    fn thread_reply_targets_root() {
        let mut a = app();
        // Select "deploy to prod done" (has replies) and reply in its thread.
        let i = a.top_level().iter().position(|m| m.id == "b4").unwrap();
        a.msg_sel = i;
        typed(&mut a, "r");
        assert_eq!(a.thread.as_deref(), Some("b4"));
        typed(&mut a, "ok");
        let cmds = a.on_key(code(KeyCode::Enter));
        assert!(matches!(&cmds[0], Command::Send { thread_root: Some(r), .. } if r == "b4"));
    }

    #[test]
    fn which_key_prefix_then_action() {
        let mut a = app();
        typed(&mut a, "g");
        assert_eq!(a.which_key().len(), 11);
        typed(&mut a, "d");
        assert!(a.pending.is_empty());
        assert_eq!(a.tab, Tab::Desk);
    }

    #[test]
    fn activity_jump_opens_thread_reply() {
        let mut a = app();
        typed(&mut a, "1");
        a.activity_sel = a
            .data
            .activity
            .iter()
            .position(|x| x.kind == ActivityKind::ThreadReply)
            .unwrap();
        a.on_key(code(KeyCode::Enter));
        assert_eq!(a.tab, Tab::Chat);
        assert_eq!(a.thread.as_deref(), Some("b4"));
        assert_eq!(a.selected_message().unwrap().id, "b4r2");
    }

    #[test]
    fn palette_fuzzy_opens_channel() {
        let mut a = app();
        a.on_key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert_eq!(a.mode, Mode::Palette);
        typed(&mut a, "sprt");
        assert_eq!(a.palette_items()[0].label, "#support-team");
        let cmds = a.on_key(code(KeyCode::Enter));
        assert_eq!(a.current_channel().unwrap().id, "support");
        // Marked read, and its history loaded fresh.
        assert_eq!(
            cmds,
            vec![
                Command::MarkRead {
                    channel_id: "support".into()
                },
                Command::LoadChannel {
                    channel_id: "support".into()
                }
            ]
        );
    }

    #[test]
    fn incoming_mention_elsewhere_counts_and_lands_in_activity() {
        let mut a = app();
        let before = a.data.activity.len();
        let mut m = a.data.messages["general"][0].clone();
        m.id = "new".into();
        m.text = "@you lunch?".into();
        a.on_event(Event::MessageCreated(m));
        let general = a.data.channels.iter().find(|c| c.id == "general").unwrap();
        assert_eq!((general.unread, general.mentions), (1, 1));
        assert_eq!(a.data.activity.len(), before + 1);
    }

    #[test]
    fn live_chat_replies_are_plain_text() {
        let mut a = app();
        typed(&mut a, "3");
        let i = a
            .visible_tickets()
            .iter()
            .position(|t| t.id == "t5")
            .unwrap();
        a.ticket_sel = i;
        // Reply-all and forward are for email.
        typed(&mut a, "R");
        assert!(!a.editor_request);
        typed(&mut a, "F");
        assert!(!a.editor_request);
        typed(&mut a, "r");
        assert!(
            a.editor_request && a.composer.is_empty(),
            "no To/Cc header: {:?}",
            a.composer
        );
        a.editor_request = false;
        a.set_composer_from_editor("Yes, 3 to 5 days.".into());
        assert_eq!(a.mode, Mode::Confirm);
        let cmds = typed(&mut a, "y");
        assert!(
            matches!(&cmds[..], [Command::DeskReply { ticket_id, text, note: false, recipients: None, .. }]
                if ticket_id == "t5" && text == "Yes, 3 to 5 days."),
            "{cmds:?}"
        );
    }

    #[test]
    fn jira_drafts_from_chat() {
        let mut a = app();
        typed(&mut a, "2");
        typed(&mut a, "G");
        let id = a.selected_message().unwrap().id.clone();
        let had = a.selected_message().unwrap().ticket_draft.is_some();
        typed(&mut a, ":jira");
        let cmds = a.on_key(KeyEvent::from(KeyCode::Enter));
        if had {
            assert!(cmds.is_empty());
        } else {
            assert!(
                matches!(&cmds[..], [Command::TicketDraft { message_id, action: DraftAction::Create }] if *message_id == id),
                "{cmds:?}"
            );
        }
        // A message with a draft: accept with a new title.
        let with_draft = a
            .data
            .messages
            .values()
            .flatten()
            .find(|m| m.ticket_draft.is_some())
            .cloned()
            .unwrap();
        a.jump_to_message(&with_draft.channel_id, &with_draft.id);
        typed(&mut a, ":jira accept Fix socket reconnects");
        let cmds = a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(
            matches!(&cmds[..], [Command::TicketDraft { action: DraftAction::Accept { title: Some(t) }, .. }] if t == "Fix socket reconnects"),
            "{cmds:?}"
        );
    }

    #[test]
    fn followed_threads_list_opens_a_thread() {
        let mut a = app();
        typed(&mut a, "2");
        assert!(matches!(&typed(&mut a, "gr")[..], [Command::LoadThreads]));
        let root = a
            .data
            .messages
            .values()
            .flatten()
            .find(|m| m.reply_count > 0)
            .unwrap()
            .clone();
        a.on_event(Event::ThreadsLoaded(vec![FollowedThread {
            channel_id: root.channel_id.clone(),
            channel_name: "backend".into(),
            root: root.clone(),
            replies: 2,
            unread: 1,
            mention: true,
            last_reply_at: root.at,
        }]));
        assert_eq!(a.mode, Mode::Results);
        assert!(
            a.results[0].text.starts_with("● 1 new, mentions you"),
            "{}",
            a.results[0].text
        );
        a.on_key(KeyEvent::from(KeyCode::Enter));
        assert_eq!(
            a.thread.as_deref(),
            Some(root.id.as_str()),
            "the thread opens"
        );
        typed(&mut a, ":unfollow");
        let cmds = a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(
            matches!(&cmds[..], [Command::FollowThread { thread_id, follow: false }] if *thread_id == root.id),
            "{cmds:?}"
        );
    }

    #[test]
    fn spam_and_block_from_desk() {
        let mut a = app();
        typed(&mut a, "3");
        let id = a.selected_ticket().unwrap().id.clone();
        typed(&mut a, ":spam block");
        let cmds = a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(
            matches!(&cmds[..], [Command::MarkSpam { ticket_id, block: true }] if *ticket_id == id),
            "{cmds:?}"
        );
        a.on_event(Event::TicketRemoved {
            ticket_id: id.clone(),
        });
        assert!(
            a.visible_tickets().iter().all(|t| t.id != id),
            "gone from the queue"
        );
        // Blocking needs the customer: the first try opens the panel.
        let next = a.selected_ticket().unwrap().id.clone();
        typed(&mut a, ":block");
        assert!(
            a.on_key(KeyEvent::from(KeyCode::Enter))
                .iter()
                .all(|c| !matches!(c, Command::SetCustomerBlocked { .. }))
        );
        assert!(a.customer_panel);
        let customer = outpost_core::demo::sample_customer(&a.data, &next);
        a.on_event(Event::CustomerLoaded {
            ticket_id: next.clone(),
            customer,
        });
        typed(&mut a, ":block");
        assert!(matches!(
            &a.on_key(KeyEvent::from(KeyCode::Enter))[..],
            [Command::SetCustomerBlocked { blocked: true, .. }]
        ));
        assert!(a.palette_items().iter().any(|i| i.label == "Mark as spam"));
    }

    #[test]
    fn custom_status_command_and_list() {
        let mut a = app();
        typed(&mut a, ":status 🏖 On holiday for week");
        let cmds = a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(
            matches!(&cmds[..], [Command::SetCustomStatus { emoji, text: Some(t), clear_after }]
            if emoji == "🏖" && t == "On holiday" && clear_after == "week"),
            "{cmds:?}"
        );
        typed(&mut a, ":status lunch");
        let cmds = a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(
            matches!(&cmds[..], [Command::SetCustomStatus { emoji, text: Some(t), clear_after }]
            if emoji == "💬" && t == "lunch" && clear_after == "never"),
            "{cmds:?}"
        );
        typed(&mut a, ":status clear");
        assert!(matches!(
            &a.on_key(KeyEvent::from(KeyCode::Enter))[..],
            [Command::ClearCustomStatus]
        ));
        // Someone else's status arrives live.
        a.on_event(Event::StatusChanged {
            user_id: "anna".into(),
            status: Some(CustomStatus {
                emoji: "🤒".into(),
                text: Some("Sick".into()),
            }),
        });
        assert_eq!(
            a.data.users["anna"].status.as_ref().unwrap().line(),
            "🤒 Sick"
        );
    }

    #[test]
    fn read_all_clears_every_unread() {
        let mut a = app();
        let unread: Vec<Id> = a
            .data
            .channels
            .iter()
            .filter(|c| c.unread > 0 || c.mentions > 0)
            .map(|c| c.id.clone())
            .collect();
        assert!(!unread.is_empty(), "the demo has unread channels");
        typed(&mut a, ":read all");
        let cmds = a.on_key(KeyEvent::from(KeyCode::Enter));
        let marked: Vec<&Id> = cmds
            .iter()
            .filter_map(|c| match c {
                Command::MarkRead { channel_id } => Some(channel_id),
                _ => None,
            })
            .collect();
        assert_eq!(marked.len(), unread.len(), "{cmds:?}");
        assert!(
            a.data
                .channels
                .iter()
                .all(|c| c.unread == 0 && c.mentions == 0)
        );
        assert!(a.data.activity.iter().all(|x| x.read));
        assert_eq!(a.unread_counts().0, 0);
    }

    #[test]
    fn saved_replies_fill_the_reply() {
        let mut a = app();
        a.replies.insert(
            "vat".into(),
            "Hi {customer}, we reissued the invoice.".into(),
        );
        typed(&mut a, "3");
        let t = a.selected_ticket().unwrap().clone();
        typed(&mut a, ":reply vat");
        a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(a.editor_request, "the reply opens in the editor");
        assert!(
            a.composer
                .contains(&format!("Hi {}, we reissued the invoice.", t.customer)),
            "{}",
            a.composer
        );
        // An unknown name lists the ones there are.
        a.editor_request = false;
        a.composer.clear();
        a.desk_compose = None;
        a.drafts.clear();
        typed(&mut a, ":reply nope");
        a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(!a.editor_request);
        assert!(a.flash.as_ref().unwrap().0.contains("there are: vat"));
        assert!(
            a.palette_items()
                .iter()
                .any(|i| i.label == "Saved reply: vat")
        );
    }

    #[test]
    fn customer_panel_loads_once_and_takes_notes() {
        let mut a = app();
        typed(&mut a, "3");
        let id = a.selected_ticket().unwrap().id.clone();
        let cmds = typed(&mut a, "I");
        assert!(a.customer_panel);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::LoadCustomer { ticket_id } if *ticket_id == id)),
            "{cmds:?}"
        );
        assert!(
            !typed(&mut a, "II")
                .iter()
                .any(|c| matches!(c, Command::LoadCustomer { .. })),
            "loaded once"
        );
        let customer = outpost_core::demo::sample_customer(&a.data, &id);
        a.on_event(Event::CustomerLoaded {
            ticket_id: id.clone(),
            customer,
        });
        typed(&mut a, ":cnote prefers email over chat");
        let cmds = a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(
            cmds.iter().any(|c| matches!(c, Command::AddCustomerNote { ticket_id, text, .. } if *ticket_id == id && text == "prefers email over chat")),
            "{cmds:?}"
        );
    }

    #[test]
    fn desk_views_filter_the_queue() {
        let mut a = app();
        typed(&mut a, "3");
        let all = a.visible_tickets().len();
        let me = a.data.me.clone();
        let mine = a
            .data
            .tickets
            .iter()
            .filter(|t| t.status != TicketStatus::Closed && t.assignee.as_ref() == Some(&me))
            .count();
        typed(&mut a, "v");
        assert_eq!(a.desk_view, DeskView::Mine);
        assert_eq!(a.visible_tickets().len(), mine);
        assert!(
            a.visible_tickets()
                .iter()
                .all(|t| t.assignee.as_ref() == Some(&me))
        );
        typed(&mut a, "v");
        assert!(a.visible_tickets().iter().all(|t| t.assignee.is_none()));
        typed(&mut a, "vv");
        assert_eq!(a.desk_view, DeskView::All);
        assert_eq!(a.visible_tickets().len(), all);
        // A tag view from the palette.
        let tag = a
            .data
            .tickets
            .iter()
            .flat_map(|t| t.tags.clone())
            .next()
            .unwrap();
        let item = a
            .palette_items()
            .into_iter()
            .find(|i| i.label == format!("Desk view: #{tag}"))
            .unwrap();
        a.apply(item.action);
        assert!(!a.visible_tickets().is_empty());
        assert!(a.visible_tickets().iter().all(|t| t.tags.contains(&tag)));
    }

    #[test]
    fn calls_show_notify_once_and_g_v_opens_the_web_app() {
        let mut a = app();
        typed(&mut a, "2");
        let c = a.data.channels[a.channel].clone();
        let other = a
            .data
            .users
            .keys()
            .find(|u| **u != a.data.me)
            .unwrap()
            .clone();
        a.notify.enabled = true;
        a.on_event(Event::CallChanged {
            channel_id: c.id.clone(),
            active: true,
            video: true,
            participants: vec![other.clone()],
            started_at: now_secs() * 1000,
        });
        assert_eq!(a.calls.get(&c.id).map(Vec::len), Some(1));
        assert_eq!(a.notices.len(), 1, "a new call notifies");
        assert!(a.notices[0].title.starts_with("📹 video call"));
        a.on_event(Event::CallChanged {
            channel_id: c.id.clone(),
            active: true,
            video: true,
            participants: vec![other.clone(), a.data.me.clone()],
            started_at: now_secs() * 1000,
        });
        assert_eq!(a.notices.len(), 1, "someone joining does not notify again");
        a.web_url = "https://inbox.example".into();
        typed(&mut a, "gv");
        assert!(
            matches!(&a.media_requests[..], [MediaRequest::OpenUrl(u)] if *u == format!("https://inbox.example/dashboard/teamchat/{}", c.id))
        );
        a.on_event(Event::CallChanged {
            channel_id: c.id.clone(),
            active: false,
            video: true,
            participants: vec![],
            started_at: 0,
        });
        assert!(a.calls.is_empty());
        // A call going on for an hour when outpost connects: 📹, no notification.
        a.on_event(Event::CallChanged {
            channel_id: c.id.clone(),
            active: true,
            video: true,
            participants: vec![other.clone()],
            started_at: (now_secs() - 3600) * 1000,
        });
        assert!(a.calls.contains_key(&c.id));
        assert_eq!(a.notices.len(), 1, "an old call does not notify");
    }

    #[test]
    fn g_x_opens_the_links_of_the_selected_message() {
        let mut a = app();
        typed(&mut a, "2");
        let id = a.data.channels[a.channel].id.clone();
        let list = a.data.messages.get_mut(&id).unwrap();
        let last = list.iter().rposition(|m| m.thread_root.is_none()).unwrap();
        list[last].text = "deploy notes: https://ci.example/run/7".into();
        list[last].rich_html = None;
        list[last].link = None;
        typed(&mut a, "G");
        typed(&mut a, "gx");
        assert!(
            matches!(&a.media_requests[..], [MediaRequest::OpenUrl(u)] if u == "https://ci.example/run/7"),
            "{:?}",
            a.media_requests
        );
        a.media_requests.clear();
        let list = a.data.messages.get_mut(&id).unwrap();
        list[last].text = "[Runbook](https://wiki.example/rb) and https://ci.example/run/7".into();
        typed(&mut a, "gx");
        assert_eq!(a.mode, Mode::Palette);
        let items = a.palette_items();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].label, "Runbook");
        a.on_key(KeyEvent::from(KeyCode::Enter));
        assert!(
            matches!(&a.media_requests[..], [MediaRequest::OpenUrl(u)] if u == "https://wiki.example/rb")
        );
        assert!(a.link_choices.is_none(), "the palette is back to normal");
    }

    #[test]
    fn analytics_tab_loads_and_changes_range() {
        let mut a = app();
        let cmds = typed(&mut a, "4");
        assert_eq!(a.tab, Tab::Analytics);
        assert!(
            matches!(&cmds[..], [Command::LoadAnalytics { days: 7 }]),
            "{cmds:?}"
        );
        assert!(matches!(
            &typed(&mut a, "r")[..],
            [Command::LoadAnalytics { days: 30 }]
        ));
        assert!(matches!(
            &typed(&mut a, "r")[..],
            [Command::LoadAnalytics { days: 90 }]
        ));
        assert!(matches!(
            &typed(&mut a, "r")[..],
            [Command::LoadAnalytics { days: 7 }]
        ));
        a.on_event(Event::AnalyticsLoaded(
            outpost_core::demo::sample_analytics(7),
        ));
        assert_eq!(a.analytics.as_ref().unwrap().teammates.len(), 3);
    }

    #[test]
    fn notifications_follow_inbox_channel_settings() {
        use outpost_core::model::NotifyLevel;
        let mut a = app();
        a.focused = false;
        let msg = |a: &App, ch: &str, text: &str, id: &str| {
            let mut m = a.data.messages["backend"][0].clone();
            m.id = id.into();
            m.channel_id = ch.into();
            m.author_id = "tom".into();
            m.text = text.into();
            m.thread_root = None;
            m
        };
        // Default (mentions): a plain message in a channel stays quiet.
        let n0 = a.notices.len();
        a.on_event(Event::MessageCreated(msg(&a, "general", "lunch?", "n1")));
        assert_eq!(a.notices.len(), n0);
        // "All" on #general: the same kind of message notifies.
        a.data
            .channels
            .iter_mut()
            .find(|c| c.id == "general")
            .unwrap()
            .notify = Some(NotifyLevel::All);
        a.on_event(Event::MessageCreated(msg(&a, "general", "coffee?", "n2")));
        assert_eq!(a.notices.len(), n0 + 1);
        assert_eq!(a.notices.last().unwrap().subtitle, "new message");
        // Muted: not even a mention notifies.
        a.data
            .channels
            .iter_mut()
            .find(|c| c.id == "general")
            .unwrap()
            .muted = true;
        a.on_event(Event::MessageCreated(msg(&a, "general", "@you look", "n3")));
        assert_eq!(a.notices.len(), n0 + 1);
        // :notify sets it for the open channel.
        typed(&mut a, "2");
        let i = a
            .data
            .channels
            .iter()
            .position(|c| c.id == "backend")
            .unwrap();
        a.channel = i;
        assert!(
            matches!(&a.run_command("notify mute")[..], [Command::SetChannelNotify { channel_id, level: None }] if channel_id == "backend")
        );
        assert!(matches!(
            &a.run_command("notify all")[..],
            [Command::SetChannelNotify {
                level: Some(NotifyLevel::All),
                ..
            }]
        ));
        assert!(a.run_command("notify").is_empty());
    }

    #[test]
    fn opening_a_channel_loads_its_history_even_with_something_cached() {
        let mut a = app();
        // A live message arrived for #releases before it was ever opened.
        let mut m = a.data.messages["backend"][0].clone();
        m.id = "live-1".into();
        m.channel_id = "releases".into();
        a.data.messages.insert("releases".into(), vec![m]);
        a.requested.clear();
        let i = a
            .data
            .channels
            .iter()
            .position(|c| c.id == "releases")
            .unwrap();
        let cmds = a.apply(Action::OpenChannel(i));
        let mut all = cmds;
        all.extend(a.load_requests());
        assert!(
            all.iter().any(
                |c| matches!(c, Command::LoadChannel { channel_id } if channel_id == "releases")
            ),
            "{all:?}"
        );
        // Asked once per session, not on every redraw.
        assert!(
            !a.load_requests()
                .iter()
                .any(|c| matches!(c, Command::LoadChannel { .. }))
        );
    }

    #[test]
    fn a_message_arriving_twice_is_shown_once() {
        let mut a = app();
        let mut m = a.data.messages["backend"][0].clone();
        m.id = "sent-1".into();
        m.author_id = "me".into();
        m.text = "deploy is out".into();
        let before = a.data.messages["backend"].len();
        a.on_event(Event::MessageCreated(m.clone()));
        // The same message again, e.g. echoed back over the socket after the send.
        m.text = "deploy is out (server copy)".into();
        a.on_event(Event::MessageCreated(m));
        let list = &a.data.messages["backend"];
        assert_eq!(list.len(), before + 1);
        assert_eq!(list.iter().filter(|x| x.id == "sent-1").count(), 1);
        assert_eq!(
            list.iter().find(|x| x.id == "sent-1").unwrap().text,
            "deploy is out (server copy)"
        );
    }

    #[test]
    fn marked_conversations_change_together() {
        let mut a = app();
        typed(&mut a, "3");
        let first = a.visible_tickets()[0].id.clone();
        let second = a.visible_tickets()[1].id.clone();
        typed(&mut a, "x");
        typed(&mut a, "x");
        assert_eq!(a.marked, vec![first.clone(), second.clone()]);
        let cmds = typed(&mut a, "c");
        assert!(
            matches!(&cmds[..], [Command::BulkTicketStatus { ticket_ids, status: TicketStatus::Closed, until: None }]
                if *ticket_ids == vec![first.clone(), second.clone()]),
            "{cmds:?}"
        );
        assert!(a.marked.is_empty());
        // Esc clears marks; without marks, c acts on the selected one only.
        typed(&mut a, "x");
        a.on_key(code(KeyCode::Esc));
        assert!(a.marked.is_empty());
        assert!(matches!(
            &typed(&mut a, "c")[..],
            [Command::SetTicketStatus { .. }]
        ));
        // Snooze with marks takes the time for all of them.
        typed(&mut a, "gg");
        typed(&mut a, "x");
        assert!(matches!(
            &a.run_command("snooze 2h")[..],
            [Command::BulkTicketStatus {
                status: TicketStatus::Snoozed,
                until: Some(_),
                ..
            }]
        ));
        a.on_event(Event::Notice(
            "2 of 3 closed; 1 failed (ACCESS_DENIED)".into(),
        ));
        assert!(a.flash.as_ref().is_some_and(|(m, _)| m.contains("failed")));
    }

    #[test]
    fn snooze_asks_until_when() {
        let mut a = app();
        typed(&mut a, "3");
        let t = a.selected_ticket().unwrap().id.clone();
        typed(&mut a, "s");
        assert_eq!((a.mode, a.cmdline.as_str()), (Mode::Command, "snooze "));
        a.mode = Mode::Normal;
        let cmds = a.run_command("snooze 2h");
        assert!(
            matches!(&cmds[..], [Command::SetTicketStatus { ticket_id, status: TicketStatus::Snoozed, until: Some(at) }]
                if *ticket_id == t && *at > now_secs() + 7000),
            "{cmds:?}"
        );
        // No time: the default 4 hours.
        assert!(matches!(
            &a.run_command("snooze")[..],
            [Command::SetTicketStatus { until: None, .. }]
        ));
        assert!(a.run_command("snooze someday").is_empty());
    }

    #[test]
    fn closing_ticket_keeps_selection_in_range() {
        let mut a = app();
        typed(&mut a, "3");
        typed(&mut a, "G");
        let last = a.selected_ticket().unwrap().clone();
        let cmds = typed(&mut a, "c");
        assert_eq!(
            cmds,
            vec![Command::SetTicketStatus {
                ticket_id: last.id.clone(),
                status: TicketStatus::Closed,
                until: None,
            }]
        );
        let mut closed = last;
        closed.status = TicketStatus::Closed;
        a.on_event(Event::TicketUpdated(closed));
        assert!(a.ticket_sel < a.visible_tickets().len());
    }

    #[test]
    fn drafts_follow_the_conversation() {
        let mut a = app();
        typed(&mut a, "i");
        typed(&mut a, "half");
        a.on_key(code(KeyCode::Esc));
        typed(&mut a, "]u"); // another channel: empty composer
        assert_eq!(a.composer, "");
        a.apply(Action::OpenChannel(0));
        a.on_key(code(KeyCode::Esc));
        assert_eq!(a.composer, "half");
        let dirty = a.take_dirty_drafts();
        assert!(
            dirty.contains(&("backend".to_owned(), "half".to_owned())),
            "{dirty:?}"
        );
        // Sending clears the draft.
        typed(&mut a, "i");
        a.on_key(code(KeyCode::Enter));
        assert!(
            a.take_dirty_drafts()
                .contains(&("backend".to_owned(), String::new()))
        );
    }

    #[test]
    fn search_request_and_jump() {
        let mut a = app();
        typed(&mut a, "/");
        assert_eq!(a.mode, Mode::Search);
        typed(&mut a, "runbook");
        a.on_key(code(KeyCode::Enter));
        assert_eq!(a.search_request.take().as_deref(), Some("runbook"));
        let hit = a.data.messages["backend"]
            .iter()
            .find(|m| m.id == "b4r2")
            .unwrap()
            .clone();
        a.set_results(vec![hit]);
        a.on_key(code(KeyCode::Enter));
        assert_eq!(a.thread.as_deref(), Some("b4"));
    }

    #[test]
    fn open_image_starts_viewer_and_save_requests_io() {
        let mut a = app();
        a.msg_sel = a.top_level().iter().position(|m| m.id == "b7").unwrap();
        typed(&mut a, "o");
        assert_eq!(a.mode, Mode::Attach);
        typed(&mut a, "1");
        assert_eq!(a.mode, Mode::Viewer);
        assert_eq!(
            a.viewer.as_ref().unwrap().items[0].name,
            "reconnects-before-after.png"
        );
        typed(&mut a, "D");
        assert!(matches!(&a.media_requests[..], [MediaRequest::Save(x)] if x.id == "a1"));
        a.on_key(code(KeyCode::Esc));
        a.media_requests.clear();
        typed(&mut a, "o2");
        assert!(matches!(&a.media_requests[..], [MediaRequest::Preview(x)] if x.id == "a2"));
    }

    #[test]
    fn dropped_file_is_attached_and_sent() {
        let dir = std::env::temp_dir().join(format!("outpost-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.txt");
        std::fs::write(&file, "hi").unwrap();
        let mut a = app();
        a.on_paste(&format!("'{}'", file.display()));
        assert_eq!(a.mode, Mode::Insert);
        assert_eq!(a.pending_files, vec![file.clone()]);
        let cmds = a.on_key(code(KeyCode::Enter));
        assert!(matches!(&cmds[0], Command::Send { files, .. } if files == &vec![file.clone()]));
        assert!(a.pending_files.is_empty());
        // Plain text pastes into the composer.
        a.on_paste("not a path\nsecond");
        assert_eq!(a.composer, "not a path\nsecond");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_history_is_requested_once_and_resync_keeps_place() {
        let mut a = app();
        a.data.messages.remove("general");
        let i = a
            .data
            .channels
            .iter()
            .position(|c| c.id == "general")
            .unwrap();
        a.apply(Action::OpenChannel(i));
        let cmds = a.on_key(code(KeyCode::Esc));
        assert_eq!(
            cmds,
            vec![Command::LoadChannel {
                channel_id: "general".into()
            }]
        );
        assert!(a.on_key(code(KeyCode::Esc)).is_empty(), "asked twice");
        let msgs = demo::snapshot(1_000_000).messages["general"].clone();
        a.on_event(Event::MessagesLoaded {
            channel_id: "general".into(),
            messages: msgs,
        });
        assert_eq!(a.top_level().len(), 2);
        a.on_event(Event::Resynced(demo::snapshot(1_000_000)));
        assert_eq!(a.current_channel().unwrap().id, "general");
    }

    #[test]
    fn edit_delete_pin_own_messages() {
        let mut a = app();
        // Own message in the anna DM: "thanks for the review!"
        let i = a
            .data
            .channels
            .iter()
            .position(|c| c.id == "dm-anna")
            .unwrap();
        a.apply(Action::OpenChannel(i));
        a.msg_sel = 0;
        typed(&mut a, "i");
        typed(&mut a, "draft");
        a.on_key(code(KeyCode::Esc));
        typed(&mut a, "e");
        assert_eq!(a.composer, "thanks for the review!");
        typed(&mut a, " 🙏");
        let cmds = a.on_key(code(KeyCode::Enter));
        assert!(
            matches!(&cmds[..], [Command::Edit { message_id, text, .. }] if message_id == "d1" && text == "thanks for the review! 🙏")
        );
        assert_eq!(a.composer, "draft", "draft restored after editing");
        // Someone else's message cannot be deleted.
        a.msg_sel = 1;
        assert!(typed(&mut a, "dd").is_empty());
        assert_eq!(a.mode, Mode::Normal);
        a.msg_sel = 0;
        typed(&mut a, "dd");
        assert_eq!(a.mode, Mode::Confirm);
        assert_eq!(
            typed(&mut a, "y"),
            vec![Command::Delete {
                channel_id: "dm-anna".into(),
                message_id: "d1".into()
            }]
        );
        assert!(matches!(
            &typed(&mut a, "p")[..],
            [Command::Pin { pinned: true, .. }]
        ));
    }

    #[test]
    fn typing_notices_are_throttled_and_stopped() {
        let mut a = app();
        typed(&mut a, "i");
        let first = typed(&mut a, "abc");
        assert_eq!(
            first
                .iter()
                .filter(|c| matches!(c, Command::Typing { typing: true, .. }))
                .count(),
            1
        );
        let cmds = a.on_key(code(KeyCode::Enter));
        assert!(
            cmds.iter()
                .any(|c| matches!(c, Command::Typing { typing: false, .. }))
        );
    }

    #[test]
    fn tab_completes_people_channels_and_emoji() {
        let mut a = app();
        typed(&mut a, "i");
        typed(&mut a, "hi @an");
        a.on_key(code(KeyCode::Tab));
        assert_eq!(a.composer, "hi @anna ");
        typed(&mut a, "see #sup");
        a.on_key(code(KeyCode::Tab));
        assert_eq!(a.composer, "hi @anna see #support-team ");
        typed(&mut a, ":tad");
        a.on_key(code(KeyCode::Tab));
        assert!(a.composer.ends_with(":tada: "), "{}", a.composer);
        typed(&mut a, ":s");
        a.on_key(code(KeyCode::Tab));
        assert!(
            a.flash
                .as_ref()
                .is_some_and(|(m, _)| m.contains(":smile:") && m.contains(":sparkles:"))
        );
    }

    #[test]
    fn desk_new_email_through_editor() {
        let mut a = app();
        typed(&mut a, "3");
        typed(&mut a, "N");
        assert!(
            a.editor_request && a.composer.starts_with("From: "),
            "{}",
            a.composer
        );
        a.editor_request = false;
        a.set_composer_from_editor(
            "From: support@x.io\nSubject: Hi\nTo: jan@acme.io\n---\nHello".into(),
        );
        assert_eq!(a.mode, Mode::Confirm);
        let cmds = typed(&mut a, "y");
        assert!(
            matches!(&cmds[..], [Command::DeskSend { from, subject, text, recipients }]
                if from == "support@x.io" && subject == "Hi" && text == "Hello" && recipients.to == ["jan@acme.io"]),
            "{cmds:?}"
        );
    }

    #[test]
    fn desk_forward_sends_the_last_email_to_the_written_recipients() {
        let mut a = app();
        typed(&mut a, "3");
        let ticket = a.selected_ticket().unwrap().id.clone();
        if let Some(t) = a.data.tickets.iter_mut().find(|t| t.id == ticket) {
            t.messages.last_mut().unwrap().id = "m-last".into();
        }
        typed(&mut a, "F");
        assert!(a.editor_request);
        a.editor_request = false;
        // No recipient: the editor reopens with the error.
        a.set_composer_from_editor(a.composer.clone());
        assert!(a.composer.starts_with("# error:"), "{}", a.composer);
        a.editor_request = false;
        a.set_composer_from_editor("To: boss@acme.io\n---\nFYI\n".into());
        assert_eq!(a.mode, Mode::Confirm);
        let cmds = typed(&mut a, "y");
        assert!(
            matches!(&cmds[..], [Command::DeskForward { ticket_id, message_id, comment, recipients }]
                if *ticket_id == ticket && message_id == "m-last" && comment == "FYI" && recipients.to == ["boss@acme.io"]),
            "{cmds:?}"
        );
    }

    #[test]
    fn dropped_files_in_terminal_formats() {
        let dir = std::env::temp_dir().join(format!("outpost drop {}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a b.png"), dir.join("c.txt"));
        std::fs::write(&a, "x").unwrap();
        std::fs::write(&b, "y").unwrap();
        let (ad, bd) = (a.display().to_string(), b.display().to_string());
        let want = Some(vec![a.clone(), b.clone()]);
        // Backslash-escaped spaces are a Unix terminal habit.
        #[cfg(unix)]
        assert_eq!(
            dropped_files(&format!(
                "{} {}",
                ad.replace(' ', "\\ "),
                bd.replace(' ', "\\ ")
            )),
            want
        );
        assert_eq!(dropped_files(&format!("'{ad}' '{bd}' ")), want);
        // file:// addresses: /Users/… on Unix, /C:/Users/… on Windows.
        let url = |p: &str| {
            let p = p.replace('\\', "/").replace(' ', "%20");
            if p.starts_with('/') {
                format!("file://{p}")
            } else {
                format!("file:///{p}")
            }
        };
        assert_eq!(dropped_files(&format!("{} {}", url(&ad), url(&bd))), want);
        assert_eq!(dropped_files(&format!("\"{ad}\"")), Some(vec![a.clone()]));
        assert_eq!(dropped_files(&format!("see {ad}")), None);
        assert_eq!(dropped_files("hello world"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sidebar_sections_order_conversations_and_saved_searches_run() {
        use outpost_core::config::SidebarSection;
        let sections = vec![SidebarSection {
            name: "Work".into(),
            channels: vec!["#releases".into(), "@anna".into(), "#nope".into()],
        }];
        let searches = [("invoices".to_owned(), "invoice".to_owned())].into();
        let a = app().with_layout(sections, searches);
        let order: Vec<&str> = a.data.channels.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(&order[..2], ["releases", "dm-anna"]);
        assert_eq!(a.group_titles()[0], "Work");
        assert_eq!(a.channel_group(&a.data.channels[2]), 1);
        // The open channel stays open after reordering.
        assert_eq!(
            a.current_channel().unwrap().id,
            app().current_channel().unwrap().id
        );
        let mut a = a;
        let item = a
            .palette_items()
            .into_iter()
            .find(|i| i.label == "Saved search: invoices")
            .unwrap();
        a.apply(item.action);
        assert_eq!(a.search_request.as_deref(), Some("invoice"));
    }

    #[test]
    fn manual_mark_read_waits_for_read_command() {
        let mut a = app().with_mark_read(outpost_core::config::MarkRead::Manual);
        a.on_key(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::CONTROL));
        typed(&mut a, "sprt");
        let cmds = a.on_key(code(KeyCode::Enter));
        assert_eq!(a.current_channel().unwrap().id, "support");
        assert!(
            !cmds.iter().any(|c| matches!(c, Command::MarkRead { .. })),
            "{cmds:?}"
        );
        assert_eq!(a.current_channel().unwrap().unread, 2);
        assert!(matches!(
            &a.run_command("read")[..],
            [Command::MarkRead { .. }]
        ));
        assert_eq!(a.current_channel().unwrap().unread, 0);
    }

    #[test]
    fn custom_emoji_complete_and_react() {
        let mut a = app();
        typed(&mut a, "2");
        typed(&mut a, "l");
        typed(&mut a, "i");
        typed(&mut a, ":partyp");
        a.on_key(code(KeyCode::Tab));
        assert_eq!(a.composer, ":partyparrot: ");
        a.on_key(code(KeyCode::Esc));
        assert!(
            matches!(&a.run_command("react :partyparrot:")[..], [Command::React { emoji, .. }] if emoji == ":partyparrot:")
        );
        // Standard shortcodes become the emoji itself.
        assert!(
            matches!(&a.run_command("react :tada:")[..], [Command::React { emoji, .. }] if emoji == "🎉")
        );
    }

    #[test]
    fn remind_sets_and_clears_on_the_selected_message() {
        let mut a = app();
        typed(&mut a, "2");
        typed(&mut a, "l");
        let m = a.selected_message().unwrap().clone();
        typed(&mut a, "m");
        assert_eq!((a.mode, a.cmdline.as_str()), (Mode::Command, "remind "));
        a.mode = Mode::Normal;
        let cmds = a.run_command("remind 2h");
        assert!(
            matches!(&cmds[..], [Command::Remind { message_id, at: Some(at), .. }] if *message_id == m.id && *at > now_secs()),
            "{cmds:?}"
        );
        assert!(a.run_command("remind 1m").is_empty());
        assert!(a.run_command("remind someday").is_empty());
        // Nothing to clear yet.
        assert!(a.run_command("remind done").is_empty());
        // A due reminder notifies.
        a.on_event(Event::ActivityAdded(Activity {
            kind: ActivityKind::Reminder,
            at: 5,
            actor: "Reminder".into(),
            summary: "Check the deploy".into(),
            target: Target::Message {
                channel_id: m.channel_id.clone(),
                message_id: m.id.clone(),
            },
            read: false,
        }));
        let n = a.notices.last().unwrap();
        assert_eq!(
            (n.title.as_str(), n.body.as_str()),
            ("⏰ Reminder", "Check the deploy")
        );
    }

    #[test]
    fn desk_reply_goes_through_editor_and_confirmation() {
        let mut a = app();
        typed(&mut a, "i");
        typed(&mut a, "chat draft");
        a.on_key(code(KeyCode::Esc));
        typed(&mut a, "3");
        let ticket = a.selected_ticket().unwrap().id.clone();
        typed(&mut a, "r");
        assert!(a.editor_request);
        a.editor_request = false;
        a.set_composer_from_editor("We reissued the invoice.\n".into());
        assert_eq!(a.mode, Mode::Confirm);
        let cmds = typed(&mut a, "y");
        assert!(
            matches!(&cmds[..], [Command::DeskReply { ticket_id, note: false, text, .. }] if *ticket_id == ticket && text == "We reissued the invoice.")
        );
        typed(&mut a, "2");
        assert_eq!(a.composer, "chat draft", "chat draft untouched");
        // A note kept as draft on "n".
        typed(&mut a, "3n");
        a.set_composer_from_editor("internal".into());
        typed(&mut a, "n");
        assert_eq!(
            a.drafts
                .get(&format!("desk/{ticket}/true"))
                .map(String::as_str),
            Some("internal")
        );
    }

    #[test]
    fn typing_is_tracked_per_thread() {
        let mut a = app();
        a.on_event(Event::Typing {
            channel_id: "backend".into(),
            thread_root: Some("b4".into()),
            user_id: "anna".into(),
        });
        assert!(a.typing_in("backend", None).is_empty());
        assert_eq!(a.typing_in("backend", Some("b4")), vec!["anna"]);
        let mut reply = a.data.messages["backend"][0].clone();
        reply.id = "r9".into();
        reply.author_id = "anna".into();
        reply.thread_root = Some("b4".into());
        a.on_event(Event::MessageCreated(reply));
        assert!(
            a.typing_in("backend", Some("b4")).is_empty(),
            "posting clears typing"
        );
    }

    #[test]
    fn desk_reply_header_errors_reopen_editor_and_changes_are_sent() {
        let mut a = app();
        typed(&mut a, "3");
        typed(&mut a, "R");
        assert!(a.composer.starts_with("To: "), "{}", a.composer);
        let edited = format!(
            "{}Thanks!",
            a.composer.replace("Cc: ", "Cc: boss@acme.io, oops")
        );
        a.set_composer_from_editor(edited);
        assert!(a.editor_request, "bad address reopens the editor");
        assert!(a.composer.starts_with("# error:"), "{}", a.composer);
        a.editor_request = false;
        let fixed = a.composer.replace(", oops", "");
        a.set_composer_from_editor(fixed);
        let cmds = typed(&mut a, "y");
        assert!(
            matches!(&cmds[..], [Command::DeskReply { recipients: Some(r), .. }] if r.cc == vec!["boss@acme.io".to_owned()])
        );
    }

    #[test]
    fn tag_picker_sends_the_difference() {
        let mut a = app();
        typed(&mut a, "3");
        let t = a.selected_ticket().unwrap().clone();
        assert_eq!(t.tags, vec!["billing".to_owned()]);
        typed(&mut a, "t");
        assert_eq!(a.mode, Mode::Tags);
        // Untick billing (first in the catalog), tick vip (third).
        typed(&mut a, " jj ");
        let cmds = a.on_key(code(KeyCode::Enter));
        assert_eq!(
            cmds,
            vec![Command::SetTicketTags {
                ticket_id: t.id,
                add: vec!["vip".into()],
                remove: vec!["billing".into()]
            }]
        );
    }

    #[test]
    fn server_search_hits_merge_into_local_results() {
        let mut a = App::new(demo::snapshot(1_000_000), false);
        typed(&mut a, "/");
        typed(&mut a, "rollback");
        let cmds = a.on_key(code(KeyCode::Enter));
        assert_eq!(
            cmds,
            vec![Command::Search {
                query: "rollback".into()
            }]
        );
        let local = a.data.messages["backend"]
            .iter()
            .find(|m| m.id == "b4")
            .unwrap()
            .clone();
        a.set_results(vec![local.clone()]);
        let mut remote = local.clone();
        remote.id = "older".into();
        remote.at -= 10_000;
        a.on_event(Event::SearchResults {
            query: "rollback".into(),
            messages: vec![local, remote],
        });
        assert_eq!(
            a.results.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            vec!["b4", "older"]
        );
        // A late answer for an earlier query is ignored.
        a.on_event(Event::SearchResults {
            query: "other".into(),
            messages: vec![],
        });
        assert_eq!(a.results.len(), 2);
    }

    fn incoming(a: &App, channel: &str, author: &str, text: &str) -> Message {
        let mut m = a.data.messages["general"][0].clone();
        m.id = format!("n-{text}");
        m.channel_id = channel.into();
        m.author_id = author.into();
        m.text = text.into();
        m.thread_root = None;
        m
    }

    #[test]
    fn notifications_for_mentions_dms_and_replies_only_when_not_seen() {
        let mut a = app();
        // A plain message in another channel: no notice.
        a.on_event(Event::MessageCreated(incoming(
            &a, "general", "tom", "lunch?",
        )));
        assert!(a.notices.is_empty());
        // A mention elsewhere: notice.
        a.on_event(Event::MessageCreated(incoming(
            &a,
            "general",
            "tom",
            "@you lunch?",
        )));
        let n = a.notices.last().unwrap();
        assert_eq!(
            (n.title.as_str(), n.subtitle.as_str()),
            ("tom · #general", "mentioned you")
        );
        // A DM while looking at it with the window focused: none; unfocused: yes.
        let i = a
            .data
            .channels
            .iter()
            .position(|c| c.id == "dm-anna")
            .unwrap();
        a.apply(Action::OpenChannel(i));
        a.notices.clear();
        a.on_event(Event::MessageCreated(incoming(
            &a, "dm-anna", "anna", "seen",
        )));
        assert!(a.notices.is_empty());
        a.focused = false;
        a.on_event(Event::MessageCreated(incoming(
            &a, "dm-anna", "anna", "away?",
        )));
        assert_eq!(a.notices.len(), 1);
        // A second notice for the same conversation within 5 s is coalesced.
        a.on_event(Event::MessageCreated(incoming(
            &a, "dm-anna", "anna", "hello?",
        )));
        assert_eq!(a.notices.len(), 1);
    }

    #[test]
    fn do_not_disturb_and_quiet_hours_silence_notices() {
        let mut a = app();
        let cmds = a.run_command("dnd 30m");
        assert_eq!(cmds, vec![Command::SetPresence(Presence::Dnd)]);
        a.on_event(Event::MessageCreated(incoming(
            &a, "general", "tom", "@you now",
        )));
        assert!(a.notices.is_empty());
        assert_eq!(
            a.run_command("dnd off"),
            vec![Command::SetPresence(Presence::Online)]
        );
        // 22:00-08:00 wraps midnight.
        assert!(quiet_at(23 * 60, (22 * 60, 8 * 60)) && quiet_at(7 * 60, (22 * 60, 8 * 60)));
        assert!(!quiet_at(12 * 60, (22 * 60, 8 * 60)));
        assert!(quiet_at(13 * 60, (12 * 60, 14 * 60)) && !quiet_at(14 * 60, (12 * 60, 14 * 60)));
    }

    #[test]
    fn assignment_by_someone_else_notifies() {
        let mut a = app();
        let mut t = a
            .data
            .tickets
            .iter()
            .find(|t| t.assignee.is_none())
            .unwrap()
            .clone();
        t.assignee = Some("me".into());
        a.on_event(Event::TicketUpdated(t));
        assert_eq!(a.notices.last().unwrap().subtitle, "assigned to you");
    }

    #[test]
    fn switching_profiles_from_command_line_and_palette() {
        let mut a = app();
        a.profiles = vec!["local".into(), "staging".into()];
        a.profile = "local".into();
        a.run_command("profile nope");
        assert!(a.switch_to.is_none());
        a.run_command("profile staging");
        assert_eq!(a.switch_to.as_deref(), Some("staging"));
        a.palette_query = "switch".into();
        assert!(
            a.palette_items()
                .iter()
                .any(|i| i.label == "Switch to profile: staging")
        );
        assert!(
            !a.palette_items()
                .iter()
                .any(|i| i.label == "Switch to profile: local")
        );
    }

    #[test]
    fn ai_command_posts_to_the_agent_channel() {
        let mut a = app();
        let cmds = a.run_command("ai what changed in the socket code?");
        assert_eq!(a.current_channel().unwrap().id, "milo");
        assert!(cmds.contains(&Command::Send {
            channel_id: "milo".into(),
            text: "what changed in the socket code?".into(),
            thread_root: None,
            files: vec![]
        }));
        a.palette_query = "ask".into();
        assert_eq!(a.palette_items()[0].label, "Ask the AI teammate");
    }

    #[test]
    fn fuzzy_prefers_word_starts() {
        assert!(
            fuzzy_score("gen", "#general").unwrap()
                > fuzzy_score("gen", "Set status: online").unwrap_or(i64::MIN)
        );
        assert_eq!(fuzzy_score("xyz", "#general"), None);
    }
}
