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
    /// The author @mentioned you (or @all). Known from live events only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mentions_me: bool,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Mention,
    Direct,
    ThreadReply,
    Assigned,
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
