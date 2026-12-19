//! Domain types shared by the UI, the demo backend and (later) the API
//! mappers. Timestamps are Unix seconds.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub type Id = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Presence {
    Online,
    Away,
    Dnd,
    Offline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct User {
    pub id: Id,
    pub name: String,
    pub presence: Presence,
    /// Where Inbox serves the profile picture.
    #[serde(default)]
    pub avatar: Option<String>,
    /// What they say they're up to: "🏖 On holiday".
    #[serde(default)]
    pub status: Option<CustomStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomStatus {
    pub emoji: String,
    pub text: Option<String>,
}

impl CustomStatus {
    /// "🏖 On holiday", or just the emoji.
    pub fn line(&self) -> String {
        match self.text.as_deref().filter(|t| !t.is_empty()) {
            Some(t) => format!("{} {t}", self.emoji),
            None => self.emoji.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    Channel,
    Direct,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Channel {
    pub id: Id,
    pub name: String,
    pub kind: ChannelKind,
    pub unread: u32,
    pub mentions: u32,
    /// An AI teammate's home channel: write here to ask it.
    #[serde(default)]
    pub agent: bool,
    /// Direct messages: the other person's user id (their status, picture).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer: Option<Id>,
    /// You muted it in Inbox: no notifications.
    #[serde(default)]
    pub muted: bool,
    /// Its own notification level in Inbox; `None` follows your default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notify: Option<NotifyLevel>,
}

/// When a conversation notifies (Inbox's Team Chat levels).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyLevel {
    /// Every message.
    All,
    /// @mentions of you, and direct messages. Inbox's default.
    #[default]
    Mentions,
}

/// Your Team Chat notification settings in Inbox.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifySettings {
    pub level: NotifyLevel,
    /// "Pause notifications": nothing notifies.
    pub paused: bool,
}

impl NotifySettings {
    /// Inbox's precedence: paused or muted → nothing; else the conversation's
    /// own level, else the default. `None` means no notification.
    pub fn level_for(&self, c: &Channel) -> Option<NotifyLevel> {
        if self.paused || c.muted {
            return None;
        }
        Some(c.notify.unwrap_or(self.level))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
    pub id: Id,
    pub name: String,
    pub size: u64,
    pub mime: String,
    /// Where the live API serves the file; `None` for demo and local files.
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub count: u32,
    pub mine: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: Id,
    pub channel_id: Id,
    pub author_id: Id,
    pub at: i64,
    pub text: String,
    pub reactions: Vec<Reaction>,
    pub attachments: Vec<Attachment>,
    pub reply_count: u32,
    /// Set on replies; the root message id.
    pub thread_root: Option<Id>,
    pub edited: bool,
    #[serde(default)]
    pub pinned: bool,
    /// Your reminder on this message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminder: Option<Reminder>,
    /// Something that happened rather than something said: "closed the
    /// conversation", "joined the channel", a video call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<SystemNote>,
    /// The page a link in the message points to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkPreview>,
    /// An AI teammate's visuals: tables, figures, charts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<UiBlock>,
    /// A Jira ticket drafted from this message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket_draft: Option<TicketDraft>,
    /// The HTML of a message posted by an integration (an incoming webhook's
    /// template), drawn with its colours instead of the plain text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rich_html: Option<String>,
    /// The author @mentioned you (or @all). Known from live events only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mentions_me: bool,
}

/// An event line, read as "<author> <text>", or `text` alone when `actor`
/// is false. `{}` in `text` stands for the people in `people`, by user id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemNote {
    pub text: String,
    #[serde(default)]
    pub people: Vec<Id>,
    #[serde(default = "yes")]
    pub actor: bool,
}

fn yes() -> bool {
    true
}

/// One visual from an AI teammate: `kind` (`table`, `kpis`, `chart`, …) and
/// its spec as Inbox stores it (JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiBlock {
    pub kind: String,
    pub spec: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketDraft {
    /// Drafting, Pending, Accepting, Accepted, Rejected or Failed.
    pub status: String,
    pub title: Option<String>,
    pub issue_type: Option<String>,
    pub priority: Option<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    pub jira_key: Option<String>,
    pub jira_url: Option<String>,
    pub failed_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPreview {
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub site: Option<String>,
}

/// "Remind me about this message" (yours only; Inbox keeps it per user).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub id: Id,
    pub at: i64,
    /// The time has come and it is not done yet.
    pub due: bool,
}

/// When a reminder should fire: `30m`, `2h`, `1d`, `tomorrow` (9:00),
/// `HH:MM` (today, or tomorrow if that has passed). Unix seconds.
pub fn parse_when(input: &str, now: i64) -> Option<i64> {
    let input = input.trim().to_lowercase();
    if let Some(n) = input
        .get(..input.len().saturating_sub(1))
        .and_then(|n| n.parse::<i64>().ok())
    {
        let unit = match input.chars().last()? {
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            _ => return None,
        };
        return (n > 0).then_some(now + n * unit);
    }
    let tz = jiff::tz::TimeZone::system();
    let local = jiff::Timestamp::from_second(now)
        .ok()?
        .to_zoned_datetime(tz.clone());
    let (day, h, m) = if input == "tomorrow" {
        (local.date().tomorrow().ok()?, 9, 0)
    } else {
        let (h, m) = input.split_once(':')?;
        let (h, m): (i8, i8) = (h.parse().ok()?, m.parse().ok()?);
        if !(0..24).contains(&h) || !(0..60).contains(&m) {
            return None;
        }
        let today = local.date();
        let at = today.at(h, m, 0, 0).to_zoned_datetime(tz.clone()).ok()?;
        if at.timestamp().as_second() > now {
            return Some(at.timestamp().as_second());
        }
        (today.tomorrow().ok()?, h, m)
    };
    Some(
        day.at(h, m, 0, 0)
            .to_zoned_datetime(tz)
            .ok()?
            .timestamp()
            .as_second(),
    )
}

/// What to do with a message's Jira ticket draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftAction {
    /// Ask Inbox's AI to draft a ticket from the message.
    Create,
    Accept {
        title: Option<String>,
    },
    Reject,
    Refresh,
    Retitle {
        title: String,
    },
}

/// A thread you follow: its first message and how much is new.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowedThread {
    pub channel_id: Id,
    pub channel_name: String,
    /// The message that started it (`root.id` is the thread's id).
    pub root: Message,
    pub replies: u32,
    pub unread: u32,
    /// An unread reply @names you.
    pub mention: bool,
    pub last_reply_at: i64,
}

/// The person behind a help desk conversation, as Inbox keeps them.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Customer {
    pub id: Id,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    /// On Inbox's blocklist: their messages go to Spam.
    pub blocked: bool,
    /// Custom fields: label and value.
    pub attributes: Vec<(String, String)>,
    /// The team's notes about them, newest first.
    pub notes: Vec<CustomerNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct CustomerNote {
    pub author: Id,
    pub at: i64,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketStatus {
    Open,
    Snoozed,
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TicketMessage {
    pub from: String,
    pub at: i64,
    pub body: String,
    /// Internal note, never sent to the customer.
    pub note: bool,
    #[serde(default)]
    pub id: Id,
    /// Sent by the team (email out), not received.
    #[serde(default)]
    pub outgoing: bool,
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub cc: Vec<String>,
    /// Tag ids on this message (Inbox tags messages, not conversations).
    #[serde(default)]
    pub tags: Vec<Id>,
    /// A status change, assignment or tag change rather than an email.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<SystemNote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub id: Id,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ticket {
    pub id: Id,
    pub inbox: String,
    pub customer: String,
    pub subject: String,
    pub status: TicketStatus,
    pub waiting_since: i64,
    pub assignee: Option<Id>,
    pub tags: Vec<String>,
    pub unread: bool,
    pub messages: Vec<TicketMessage>,
    /// How the customer reached you; replies go back the same way.
    #[serde(default)]
    pub channel: TicketChannel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TicketChannel {
    #[default]
    Email,
    LiveChat,
    Sms,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Mention,
    Direct,
    ThreadReply,
    Assigned,
    /// A reminder you set on a message is due.
    Reminder,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Message { channel_id: Id, message_id: Id },
    Ticket(Id),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Activity {
    pub kind: ActivityKind,
    pub at: i64,
    pub actor: String,
    pub summary: String,
    pub target: Target,
    pub read: bool,
}

/// Everything the UI shows, as loaded at start.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub me: Id,
    pub users: BTreeMap<Id, User>,
    pub channels: Vec<Channel>,
    /// Top-level messages and replies per channel, oldest first.
    pub messages: BTreeMap<Id, Vec<Message>>,
    pub tickets: Vec<Ticket>,
    pub activity: Vec<Activity>,
    /// The organisation's tag catalog.
    pub tags: Vec<Tag>,
    /// Names of the organisation's own emoji; messages carry them as `:name:`.
    pub custom_emoji: Vec<String>,
    /// Your Team Chat notification settings.
    pub notify: NotifySettings,
}

/// Inbox's Analytics reports for a time range (help desk work and AI support).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Analytics {
    pub days: u32,
    /// Buckets are weeks (long ranges) rather than days.
    pub weekly: bool,
    /// Inbox shortened the range (plan history limit).
    pub clamped: bool,
    pub new: u64,
    pub replied: u64,
    pub closed: u64,
    pub replies: u64,
    pub median_first_response_ms: Option<f64>,
    pub median_next_response_ms: Option<f64>,
    pub median_resolution_ms: Option<f64>,
    pub median_duration_ms: Option<f64>,
    /// New vs closed conversations per bucket.
    pub trend: Vec<Bucket>,
    /// Closed vs reopened.
    pub closed_vs_reopened: Vec<Bucket>,
    /// Conversations replied to vs replies sent.
    pub replied_vs_replies: Vec<Bucket>,
    /// Open vs snoozed conversations over time.
    pub levels: Vec<Bucket>,
    pub teammates: Vec<TeammateStats>,
    pub ai: Option<AiStats>,
}

/// One point of a two-series chart: `a` and `b` as the chart names them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bucket {
    pub label: String,
    pub a: u64,
    pub b: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeammateStats {
    pub name: String,
    pub assigned: u64,
    pub replied_to: u64,
    pub replies: u64,
    pub closed: u64,
    pub median_first_response_ms: Option<f64>,
    pub median_resolution_ms: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AiStats {
    pub handled: u64,
    pub resolved: u64,
    pub in_progress: u64,
    pub handed_over: u64,
    pub taken_over: u64,
}

/// Changes pushed by a backend (socket events in production).
#[derive(Debug, Clone)]
pub enum Event {
    MessageCreated(Message),
    MessageUpdated(Message),
    MessageDeleted {
        channel_id: Id,
        message_id: Id,
    },
    /// A page of history replaced the channel's messages.
    MessagesLoaded {
        channel_id: Id,
        messages: Vec<Message>,
    },
    ChannelsUpdated(Vec<Channel>),
    /// Fresh state after (re)connecting; replaces what the UI shows.
    Resynced(Snapshot),
    /// Server-side search hits for `query`.
    SearchResults {
        query: String,
        messages: Vec<Message>,
    },
    Typing {
        channel_id: Id,
        /// Set when the person is writing in a thread.
        thread_root: Option<Id>,
        user_id: Id,
    },
    PresenceChanged {
        user_id: Id,
        presence: Presence,
    },
    TicketUpdated(Ticket),
    ActivityAdded(Activity),
    /// The organisation's own emoji names changed.
    CustomEmojiUpdated(Vec<String>),
    /// The threads you follow, unread first.
    ThreadsLoaded(Vec<FollowedThread>),
    /// A help desk conversation left the queue (marked as spam).
    TicketRemoved {
        ticket_id: Id,
    },
    /// Someone set or cleared their custom status.
    StatusChanged {
        user_id: Id,
        status: Option<CustomStatus>,
    },
    /// The customer behind a ticket (`None`: Inbox has no contact for it).
    CustomerLoaded {
        ticket_id: Id,
        customer: Option<Customer>,
    },
    /// A call started, changed or ended in a conversation.
    CallChanged {
        channel_id: Id,
        active: bool,
        video: bool,
        /// Who is in it.
        participants: Vec<Id>,
        /// When it started, Unix milliseconds (0 when unknown).
        started_at: i64,
    },
    /// A line for the status bar, e.g. how a bulk action went.
    Notice(String),
    /// The Analytics reports for the range asked for.
    AnalyticsLoaded(Analytics),
}

/// Requests from the UI to a backend. Serializable so unsent ones can wait
/// in the cache's outbox.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    Send {
        channel_id: Id,
        text: String,
        thread_root: Option<Id>,
        /// Local files to upload with the message.
        files: Vec<std::path::PathBuf>,
    },
    React {
        channel_id: Id,
        message_id: Id,
        emoji: String,
    },
    MarkRead {
        channel_id: Id,
    },
    SetTicketStatus {
        ticket_id: Id,
        status: TicketStatus,
        /// Snoozed until (unix seconds); `None` snoozes for 4 hours.
        #[serde(default)]
        until: Option<i64>,
    },
    /// Help desk: one status for several conversations at once.
    BulkTicketStatus {
        ticket_ids: Vec<Id>,
        status: TicketStatus,
        /// Snoozed until (unix seconds); `None` snoozes for 4 hours.
        until: Option<i64>,
    },
    /// Help desk: assign several conversations at once.
    BulkAssign {
        ticket_ids: Vec<Id>,
        user_id: Id,
    },
    AssignTicket {
        ticket_id: Id,
        user_id: Id,
    },
    SetPresence(Presence),
    Edit {
        channel_id: Id,
        message_id: Id,
        text: String,
    },
    Delete {
        channel_id: Id,
        message_id: Id,
    },
    /// Set (`at`) or clear (`None`) your reminder on a message.
    Remind {
        channel_id: Id,
        message_id: Id,
        at: Option<i64>,
    },
    Pin {
        channel_id: Id,
        message_id: Id,
        pinned: bool,
    },
    /// The user is (or stopped) writing in a channel or thread.
    Typing {
        channel_id: Id,
        thread_root: Option<Id>,
        typing: bool,
    },
    /// Help desk: email reply to the customer, or an internal note.
    DeskReply {
        ticket_id: Id,
        text: String,
        note: bool,
        files: Vec<std::path::PathBuf>,
        /// `None`: the server addresses the reply from the conversation.
        recipients: Option<crate::compose::Recipients>,
    },
    /// Help desk: forward one email of the conversation (public /v1 API, ADR-0019).
    DeskForward {
        ticket_id: Id,
        message_id: Id,
        comment: String,
        recipients: crate::compose::Recipients,
    },
    /// Help desk: a new email from one of the inboxes (public /v1 API, ADR-0019).
    DeskSend {
        from: String,
        subject: String,
        text: String,
        recipients: crate::compose::Recipients,
    },
    /// Inbox's Analytics reports for the last `days` days.
    /// The customer behind a help desk conversation; answered with `CustomerLoaded`.
    LoadCustomer {
        ticket_id: Id,
    },
    /// A note about a customer, kept in Inbox for the team.
    AddCustomerNote {
        ticket_id: Id,
        contact_id: Id,
        text: String,
    },
    /// Your custom status: an emoji, optional text, and when it clears
    /// (`never`, `30m`, `1h`, `2h`, `today`, `week`).
    SetCustomStatus {
        emoji: String,
        text: Option<String>,
        clear_after: String,
    },
    ClearCustomStatus,
    /// The threads you follow; answered with `ThreadsLoaded`.
    LoadThreads,
    /// A Jira ticket draft on a message: draft one from it, accept (optionally
    /// with a new title), reject, refresh, or retitle. Answered with the
    /// message, updated.
    TicketDraft {
        message_id: Id,
        action: DraftAction,
    },
    /// Follow or stop following a thread (by its first message).
    FollowThread {
        thread_id: Id,
        follow: bool,
    },
    /// Help desk: the conversation to Spam, the sender blocked too when asked.
    MarkSpam {
        ticket_id: Id,
        block: bool,
    },
    /// Block or unblock the customer of a conversation (their mail goes to Spam).
    SetCustomerBlocked {
        ticket_id: Id,
        contact_id: Id,
        blocked: bool,
    },
    LoadAnalytics {
        days: u32,
    },
    /// Notify for every message, only @mentions, or never (muted). Saved in Inbox.
    SetChannelNotify {
        channel_id: Id,
        /// `None`: muted.
        level: Option<NotifyLevel>,
    },
    /// Help desk tags, by name; applied to the ticket's latest message.
    SetTicketTags {
        ticket_id: Id,
        add: Vec<String>,
        remove: Vec<String>,
    },
    /// Search the server (Team Chat and help desk); answered with `SearchResults`.
    Search {
        query: String,
    },
    /// Fetch a channel's recent history (the UI opened it, nothing cached).
    LoadChannel {
        channel_id: Id,
    },
    /// Fetch a ticket's messages.
    LoadTicket {
        ticket_id: Id,
    },
}

/// Media type from a file name, for the few types the client treats
/// specially (images, text previews); everything else is a download.
pub fn mime_for(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "json" => "application/json",
        "txt" | "log" | "rs" | "ts" | "js" | "py" | "go" | "toml" | "yaml" | "yml" | "sh"
        | "sql" | "html" | "css" => "text/plain",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod notify_tests {
    use super::*;

    #[test]
    fn inbox_precedence() {
        let c = |muted, notify| Channel {
            id: "c".into(),
            name: "c".into(),
            kind: ChannelKind::Channel,
            unread: 0,
            mentions: 0,
            agent: false,
            peer: None,
            muted,
            notify,
        };
        let def = NotifySettings::default();
        assert_eq!(def.level_for(&c(false, None)), Some(NotifyLevel::Mentions));
        assert_eq!(
            def.level_for(&c(false, Some(NotifyLevel::All))),
            Some(NotifyLevel::All)
        );
        assert_eq!(def.level_for(&c(true, Some(NotifyLevel::All))), None);
        let paused = NotifySettings {
            paused: true,
            ..def
        };
        assert_eq!(paused.level_for(&c(false, Some(NotifyLevel::All))), None);
    }
}

#[cfg(test)]
mod tests {
    use super::parse_when;

    #[test]
    fn reminder_times() {
        let now = 1_000_000;
        assert_eq!(parse_when("30m", now), Some(now + 1800));
        assert_eq!(parse_when("2H", now), Some(now + 7200));
        assert_eq!(parse_when("1d", now), Some(now + 86_400));
        assert_eq!(parse_when("0m", now), None);
        assert_eq!(parse_when("soon", now), None);
        // Clock times and tomorrow land in the future, within two days.
        for w in ["tomorrow", "09:00", "23:59", "00:00"] {
            let at = parse_when(w, now).unwrap();
            assert!(at > now && at <= now + 2 * 86_400, "{w}");
        }
        assert_eq!(parse_when("25:00", now), None);
    }
}
