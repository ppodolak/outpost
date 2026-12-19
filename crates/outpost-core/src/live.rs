//! Live backend (ADR-0003): loads the workspace over GraphQL, turns UI
//! commands into mutations and Socket.IO events into `model::Event`s. Speaks
//! the same `Command` / `Event` types as the demo backend.
//!
//! Responses are read as JSON: the generated types in `ops` check every
//! operation against the schema at build time; reading `Value` keeps the
//! mapping tolerant of fields the server leaves out.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc;

use crate::graphql::Api;
use crate::model::*;
use crate::{Error, Result, ops, socket};

const PAGE: i64 = 50;

// ---- JSON helpers -----------------------------------------------------------

fn s(v: &Value) -> String {
    v.as_str().map(str::to_owned).unwrap_or_default()
}

fn opt(v: &Value) -> Option<String> {
    v.as_str().filter(|x| !x.is_empty()).map(str::to_owned)
}

/// Seconds from what the API sends: epoch milliseconds (number or string),
/// epoch seconds, or an ISO-8601 timestamp.
pub fn ts(v: &Value) -> i64 {
    let n = v
        .as_i64()
        .or_else(|| v.as_str().and_then(|x| x.parse::<i64>().ok()));
    if let Some(n) = n {
        return if n > 100_000_000_000 { n / 1000 } else { n };
    }
    v.as_str()
        .and_then(|x| x.parse::<jiff::Timestamp>().ok())
        .map(|t| t.as_second())
        .unwrap_or(0)
}

/// The success branch of an `XxxErrorUnion` field, or its error.
fn ok<'a>(data: &'a Value, field: &str) -> Result<&'a Value> {
    let v = &data[field];
    if v["__typename"] == "Error" {
        let code = v["errorCode"].as_str().unwrap_or("ERROR");
        let msg = v["errorMessage"].as_str().unwrap_or("");
        return Err(graphql_error(code, msg));
    }
    if v.is_null() {
        return Err(Error::Server(format!("empty `{field}` in response")));
    }
    Ok(v)
}

/// Inbox's `errorCode` as a message a person can act on.
fn graphql_error(code: &str, msg: &str) -> Error {
    let detail = if msg.is_empty() {
        String::new()
    } else {
        format!(" ({msg})")
    };
    match code {
        c if c.ends_with("_NOT_FOUND") => {
            let what = c
                .trim_end_matches("_NOT_FOUND")
                .replace('_', " ")
                .to_lowercase();
            Error::NotFound(format!(
                "{what} not found: it may have been deleted, or you no longer have access{detail}"
            ))
        }
        "ACCESS_DENIED" | "FORBIDDEN" | "NOT_ALLOWED" => Error::Server(format!(
            "you do not have permission for this in Inbox{detail}"
        )),
        "UNAUTHENTICATED" => {
            Error::NotSignedIn("the session was refused; run `outpost login`".into())
        }
        "INTERNAL_SERVER_ERROR" => {
            Error::Server(format!("Inbox had an internal error; try again{detail}"))
        }
        c => Error::Server(format!("{c}{detail}")),
    }
}

fn mutation_ok(data: &Value, field: &str) -> Result<()> {
    let v = ok(data, field)?;
    if v["success"] == false {
        let detail = v["errors"]
            .as_array()
            .and_then(|e| e.first())
            .map(|e| s(&e["errorMessage"]))
            .unwrap_or_default();
        return Err(Error::Server(format!("{field} failed {detail}")));
    }
    Ok(())
}

// ---- Mapping ------------------------------------------------------------------

pub fn attachment(a: &Value) -> Attachment {
    Attachment {
        id: s(&a["_id"]),
        name: s(&a["name"]),
        size: a["size"].as_u64().unwrap_or(0),
        mime: opt(&a["mime"]).unwrap_or_else(|| mime_for(&s(&a["name"])).into()),
        url: opt(&a["downloadUrl"]),
    }
}

/// Owners arrive as objects (`{_id}`) from GraphQL and as plain ids from sockets.
pub fn reactions(list: &Value, me: &str) -> Vec<Reaction> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let emoji = opt(&r["emoji"]).or_else(|| opt(&r["code"]))?;
            let owners: Vec<String> = r["owners"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| opt(&o["_id"]).or_else(|| opt(o)).unwrap_or_default())
                .collect();
            Some(Reaction {
                emoji,
                count: owners.len().max(1) as u32,
                mine: owners.iter().any(|o| o == me),
            })
        })
        .collect()
}

/// Images placed in a message's HTML rather than attached (GIFs from the
/// picker: `<img src="https://…">`), as attachments that show inline.
/// Only `https` addresses; the id is a hash, so it is a safe file name.
pub fn html_images(html: &str) -> Vec<Attachment> {
    use sha2::Digest;
    let mut out: Vec<Attachment> = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<img") {
        rest = &rest[i + 4..];
        let tag = &rest[..rest.find('>').unwrap_or(rest.len())];
        let Some(src) = tag.split_once("src=").map(|(_, v)| v) else {
            continue;
        };
        let quote = src.chars().next().unwrap_or(' ');
        let src = match quote {
            '"' | '\'' => src[1..].split(quote).next().unwrap_or(""),
            _ => src.split(char::is_whitespace).next().unwrap_or(""),
        };
        let src = src.replace("&amp;", "&");
        if !src.starts_with("https://")
            || out.iter().any(|a| a.url.as_deref() == Some(src.as_str()))
        {
            continue;
        }
        let file = src
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_owned();
        let lower = file.to_ascii_lowercase();
        let mime = if lower.ends_with(".gif") || !lower.contains('.') {
            "image/gif"
        } else {
            mime_for(&lower)
        };
        let hash = sha2::Sha256::digest(src.as_bytes());
        let id: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
        out.push(Attachment {
            id: format!("embed-{id}"),
            name: if mime == "image/gif" {
                "GIF".into()
            } else {
                file
            },
            size: 0,
            mime: mime.into(),
            url: Some(src),
        });
    }
    out
}

/// GraphQL `Message` → model. `channel_id` is the conversation it belongs to.
pub fn message(m: &Value, channel_id: &str, me: &str) -> Message {
    let text = opt(&m["content"])
        .or_else(|| opt(&m["html"]).map(|h| strip_tags(&h)))
        .unwrap_or_default();
    Message {
        id: s(&m["_id"]),
        channel_id: channel_id.to_owned(),
        author_id: s(&m["userId"]),
        at: ts(&m["createdAt"]),
        text,
        reactions: reactions(&m["reactions"], me),
        attachments: m["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(attachment)
            .chain(opt(&m["html"]).map(|h| html_images(&h)).unwrap_or_default())
            .collect(),
        reply_count: m["threadMeta"]["replyCount"].as_u64().unwrap_or(0) as u32,
        thread_root: opt(&m["threadId"]).filter(|t| t != &s(&m["_id"])),
        edited: m["status"] == "Edited",
        pinned: m["isPinned"] == true,
        reminder: None,
        system: system_note(m),
        link: link_preview(&m["linkPreview"]),
        blocks: ui_blocks(&m["uiBlocks"]),
        ticket_draft: ticket_draft(&m["ticketDraft"]),
        rich_html: (m["type"] == "Webhook").then(|| opt(&m["html"])).flatten(),
        mentions_me: false,
    }
}

/// HTML bodies (email, AI replies) as text (ADR-0009): link targets listed
/// as footnotes so a disguised link shows where it goes, quoted history as `>`
/// lines so the email view can collapse it.
fn strip_tags(html: &str) -> String {
    // Wide enough that html2text never wraps; the terminal renderer wraps to the pane.
    html2text::config::plain()
        .string_from_read(html.as_bytes(), 10_000)
        .map(|t| {
            t.lines()
                .map(str::trim_end)
                .collect::<Vec<_>>()
                .join("\n")
                .trim()
                .to_owned()
        })
        .unwrap_or_default()
}

pub fn ticket_status(stored: &str) -> TicketStatus {
    match stored {
        "Snoozed" => TicketStatus::Snoozed,
        "Inactive" | "Done" | "Archived" => TicketStatus::Closed,
        _ => TicketStatus::Open,
    }
}

pub fn ticket(c: &Value) -> Ticket {
    let subject = opt(&c["title"])
        .or_else(|| opt(&c["name"]))
        .unwrap_or_else(|| "(no subject)".into());
    Ticket {
        id: s(&c["_id"]),
        inbox: opt(&c["channel"]["inboxEmailAddress"])
            .or_else(|| opt(&c["channel"]["name"]))
            .unwrap_or_default(),
        customer: opt(&c["name"]).unwrap_or_default(),
        subject,
        status: ticket_status(c["status"].as_str().unwrap_or("")),
        waiting_since: [&c["waitingSince"], &c["lastMessageAt"]]
            .into_iter()
            .map(ts)
            .find(|t| *t > 0)
            .unwrap_or(0),
        assignee: opt(&c["assignee"]["_id"]),
        tags: vec![],
        unread: c["myReadState"]["unread"] == true || c["unreadCount"].as_u64().unwrap_or(0) > 0,
        messages: vec![],
        channel: match c["channel"]["type"].as_str() {
            Some("LiveChat") => TicketChannel::LiveChat,
            Some("Sms") => TicketChannel::Sms,
            _ => TicketChannel::Email,
        },
    }
}

/// Local "Dec 12 09:00" for an ISO time or epoch milliseconds.
fn when_text(v: &Value) -> String {
    let t = ts(v);
    jiff::Timestamp::from_second(t)
        .map(|x| {
            x.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%b %-d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// What a `System` or `VideoCall` message says, worded like Inbox's web app.
pub fn system_note(m: &Value) -> Option<SystemNote> {
    let note = |text: &str, people: Vec<Id>, actor: bool| SystemNote {
        text: text.to_owned(),
        people,
        actor,
    };
    if m["type"] == "VideoCall" {
        let c = &m["callDetails"];
        let mins = c["durationSec"].as_u64().map(|s| s.div_ceil(60));
        let text = match (c["status"].as_str().unwrap_or(""), mins) {
            ("Missed" | "NoAnswer" | "Declined", _) => "📞 missed call".to_owned(),
            ("Failed", _) => "📞 call failed".to_owned(),
            (_, Some(m)) if m > 0 => format!("📞 call · {m} min"),
            _ => "📞 started a call".to_owned(),
        };
        return Some(note(&text, vec![], true));
    }
    if m["type"] != "System" {
        return None;
    }
    let d = &m["systemMessageData"];
    let ids = |v: &Value| {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let list = |v: &Value| ids(v).join(", ");
    let one = |v: &Value| opt(v).into_iter().collect::<Vec<_>>();
    Some(match d["type"].as_str().unwrap_or("") {
        "Open" => note("reopened the conversation", vec![], true),
        "Close" => note("closed the conversation", vec![], true),
        "Snooze" => note(
            &format!(
                "snoozed the conversation until {}",
                when_text(&d["snoozeTimestamp"])
            ),
            vec![],
            true,
        ),
        "Assign" => note(
            "assigned the conversation to {}",
            one(&d["assigneeId"]),
            true,
        ),
        "Unassign" => note("unassigned the conversation", vec![], true),
        "AssignTeam" => note("assigned the conversation to a team", vec![], true),
        "UnassignTeam" => note("unassigned the conversation from its team", vec![], true),
        "AddUser" => note("added {} to the channel", ids(&d["relatedIds"]), true),
        "RemoveUser" => note("removed {} from the channel", ids(&d["relatedIds"]), true),
        "UserJoin" => note("joined the channel", vec![], true),
        "UserLeave" => note("left the channel", vec![], true),
        "MeetingStarted" => note("📞 started a meeting", vec![], true),
        "MeetingEnded" => note("📞 meeting ended", vec![], false),
        "MessagePinned" => note("pinned a message", vec![], true),
        "MessageUnpinned" => note("unpinned a message", vec![], true),
        "AddTag" => note(&format!("added tag {}", list(&d["tagNames"])), vec![], true),
        "RemoveTag" => note(
            &format!("removed tag {}", list(&d["tagNames"])),
            vec![],
            true,
        ),
        "AddCc" => note(
            &format!("added {} to Cc", list(&d["emailAddresses"])),
            vec![],
            true,
        ),
        "RemoveCc" => note(
            &format!("removed {} from Cc", list(&d["emailAddresses"])),
            vec![],
            true,
        ),
        "MarkedAsSpam" => note("marked this conversation as spam", vec![], true),
        "MarkedAsNotSpam" => note("marked this conversation as not spam", vec![], true),
        "AutoRoutedToSpamAuthFailed" => note(
            "Moved to spam: the sender failed authentication",
            vec![],
            false,
        ),
        "AutoRoutedToSpamBlocked" => note("Moved to spam: the sender is blocked", vec![], false),
        "AutoRestoredUnblocked" => note(
            "Restored from spam: the sender was unblocked",
            vec![],
            false,
        ),
        "AiAgentClose" => note("closed the conversation (AI agent)", vec![], true),
        "AiAgentLimitReached" => note(
            "AI agent didn't reply: this month's limit is used up",
            vec![],
            false,
        ),
        "ChannelTopicChanged" => match opt(&d["topic"]) {
            Some(t) => note(&format!("changed the topic to “{t}”"), vec![], true),
            None => note("removed the topic", vec![], true),
        },
        "ReplySentToVisitorEmail" => note("sent the reply to the visitor's email", vec![], true),
        _ => note(
            &opt(&m["content"]).unwrap_or_else(|| "updated the conversation".into()),
            vec![],
            true,
        ),
    })
}

/// Inbox's three Analytics reports → model. Teammates and AI support may be
/// unavailable on their own; the overview must be there.
pub fn analytics(data: &Value, days: u32) -> Result<Analytics> {
    let o = ok(data, "analyticsOverall")?;
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    let ms = |v: &Value| v.as_f64();
    let buckets = |v: &Value, a: &str, b: &str| {
        v.as_array()
            .into_iter()
            .flatten()
            .map(|p| Bucket {
                label: s(&p["bucket"]),
                a: n(&p[a]),
                b: n(&p[b]),
            })
            .collect::<Vec<_>>()
    };
    let t = &o["tiles"];
    let teammates = ok(data, "analyticsTeammates").ok();
    let ai = ok(data, "analyticsAiSupport").ok().map(|a| &a["outcomes"]);
    Ok(Analytics {
        days,
        weekly: o["range"]["granularity"] == "week",
        clamped: o["range"]["wasClamped"] == true,
        new: n(&t["newCount"]),
        replied: n(&t["repliedCount"]),
        closed: n(&t["closedCount"]),
        replies: n(&t["repliesCount"]),
        median_first_response_ms: ms(&t["medianFrtMs"]),
        median_next_response_ms: ms(&t["medianNrtMs"]),
        median_resolution_ms: ms(&t["medianTtrMs"]),
        median_duration_ms: ms(&t["medianConversationDurationMs"]),
        trend: buckets(&o["trend"], "newCount", "closedCount"),
        closed_vs_reopened: buckets(&o["closedVsReopened"], "closedCount", "reopenedCount"),
        replied_vs_replies: buckets(&o["repliedVsReplies"], "repliedCount", "repliesCount"),
        levels: teammates
            .map(|t| buckets(&t["level"], "openCount", "snoozedCount"))
            .unwrap_or_default(),
        teammates: teammates
            .and_then(|t| t["rows"].as_array())
            .into_iter()
            .flatten()
            .map(|r| TeammateStats {
                name: opt(&r["name"]).unwrap_or_else(|| s(&r["userId"])),
                assigned: n(&r["conversationsAssigned"]),
                replied_to: n(&r["conversationsRepliedTo"]),
                replies: n(&r["repliesSent"]),
                closed: n(&r["closedCount"]),
                median_first_response_ms: ms(&r["medianFrtMs"]),
                median_resolution_ms: ms(&r["medianTtrMs"]),
            })
            .collect(),
        ai: ai.map(|a| AiStats {
            handled: n(&a["handledCount"]),
            resolved: n(&a["resolvedCount"]),
            in_progress: n(&a["stillInProgressCount"]),
            handed_over: n(&a["handedOverCount"]),
            taken_over: n(&a["takenOverCount"]),
        }),
    })
}

fn ui_blocks(v: &Value) -> Vec<UiBlock> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| {
            Some(UiBlock {
                kind: opt(&b["kind"])?,
                spec: opt(&b["specJson"])?,
            })
        })
        .collect()
}

fn ticket_draft(v: &Value) -> Option<TicketDraft> {
    let status = opt(&v["status"])?;
    let list = |x: &Value| {
        x.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    Some(TicketDraft {
        status,
        title: opt(&v["title"]),
        issue_type: opt(&v["issueType"]),
        priority: opt(&v["priority"]),
        labels: list(&v["labels"]),
        jira_key: opt(&v["jiraKey"]),
        jira_url: opt(&v["jiraUrl"]),
        failed_reason: opt(&v["failedReason"]),
    })
}

fn link_preview(v: &Value) -> Option<LinkPreview> {
    let url = opt(&v["url"])?;
    Some(LinkPreview {
        url,
        title: opt(&v["title"]),
        description: opt(&v["description"]),
        site: opt(&v["siteName"]),
    })
}

/// The answer to `FollowedThreads`: unread (mentions first), then newest.
pub fn followed_threads(data: &Value, me: &str) -> Result<Vec<FollowedThread>> {
    let list = ok(data, "myFollowedThreads")?;
    let mut out: Vec<FollowedThread> = list["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["parent"].is_object())
        .map(|t| {
            let channel_id = s(&t["conversationId"]);
            let unread = t["unreadCount"].as_u64().unwrap_or(0) as u32;
            let mut root = message(&t["parent"], &channel_id, me);
            root.reply_count = t["replyCount"].as_u64().unwrap_or(0) as u32;
            FollowedThread {
                channel_name: s(&t["conversationName"]),
                root,
                replies: t["replyCount"].as_u64().unwrap_or(0) as u32,
                unread,
                mention: t["hasUnreadNameMention"] == true,
                last_reply_at: ts(&t["lastReply"]["createdAt"]),
                channel_id,
            }
        })
        .collect();
    out.sort_by_key(|t| {
        (
            !t.mention,
            t.unread == 0,
            std::cmp::Reverse(t.last_reply_at),
        )
    });
    Ok(out)
}

/// A custom status from Inbox (`null` or no emoji: none).
pub fn custom_status(v: &Value) -> Option<CustomStatus> {
    Some(CustomStatus {
        emoji: opt(&v["emoji"])?,
        text: opt(&v["text"]),
    })
}

/// The answer to `Contact`: the customer and the team's notes about them.
pub fn customer(data: &Value) -> Option<Customer> {
    let c = ok(data, "contactByConversation").ok()?;
    let notes = ok(data, "contactNotes")
        .ok()
        .and_then(|n| n["items"].as_array().cloned())
        .unwrap_or_default();
    let mut notes: Vec<CustomerNote> = notes
        .iter()
        .map(|n| CustomerNote {
            author: s(&n["authorUser"]),
            at: ts(&n["createdAt"]),
            text: s(&n["value"]),
        })
        .collect();
    notes.sort_by_key(|n| std::cmp::Reverse(n.at));
    Some(Customer {
        id: s(&c["_id"]),
        name: opt(&c["displayName"])
            .or_else(|| opt(&c["name"]))
            .or_else(|| opt(&c["email"]))
            .unwrap_or_else(|| "customer".into()),
        email: opt(&c["email"]),
        phone: opt(&c["phone"]),
        blocked: c["isBlocked"] == true,
        attributes: c["attributes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| Some((opt(&a["label"])?, opt(&a["value"])?)))
            .collect(),
        notes,
    })
}

pub fn ticket_message(m: &Value) -> TicketMessage {
    let note = m["type"] == "Note";
    let list = |v: &Value| {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    TicketMessage {
        system: system_note(m),
        id: s(&m["_id"]),
        outgoing: matches!(
            m["type"].as_str(),
            Some("EmailOut" | "LiveChatOut" | "SmsOut")
        ),
        to: list(&m["emailDetails"]["to"]),
        cc: list(&m["emailDetails"]["cc"]),
        tags: list(&m["tags"]),
        from: opt(&m["userName"])
            .or_else(|| opt(&m["emailDetails"]["from"]))
            .or_else(|| opt(&m["userEmail"]))
            .unwrap_or_default(),
        at: ts(&m["createdAt"]),
        body: opt(&m["content"])
            .or_else(|| opt(&m["html"]).map(|h| strip_tags(&h)))
            .unwrap_or_default(),
        note,
    }
}

fn chat_channel(
    c: &Value,
    kind: ChannelKind,
    users: &BTreeMap<Id, User>,
    me: &str,
    unread: &HashMap<String, u32>,
) -> Channel {
    let id = s(&c["_id"]);
    // DMs: the other people. One → their name and status; several → a group
    // named after its members; none → your notes to yourself.
    let mut others: Vec<&str> = c["users"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|u| *u != me)
        .collect();
    others.dedup();
    let peer = (kind == ChannelKind::Direct && others.len() == 1).then(|| others[0].to_owned());
    let person = |u: &str| {
        users
            .get(u)
            .map(|x| x.name.clone())
            .unwrap_or_else(|| u.to_owned())
    };
    let name = match kind {
        ChannelKind::Direct => match others.as_slice() {
            [] => "Notes to self".to_owned(),
            [one] => person(one),
            [a, b] => format!("{}, {}", person(a), person(b)),
            [a, b, rest @ ..] => format!("{}, {} +{}", person(a), person(b), rest.len()),
        },
        ChannelKind::Channel => opt(&c["name"]).unwrap_or_else(|| id.clone()),
    };
    let unread = unread
        .get(&id)
        .copied()
        .unwrap_or_else(|| c["unreadCount"].as_u64().unwrap_or(0) as u32);
    Channel {
        id,
        name,
        kind,
        unread,
        mentions: if kind == ChannelKind::Direct {
            unread
        } else {
            0
        },
        agent: c["agentHome"] == true,
        peer,
        muted: false,
        notify: None,
    }
}

// ---- Socket events ------------------------------------------------------------

/// What a socket event asks the live backend to do.
// Short-lived, one at a time: the size of the Event variant does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Decoded {
    Event(Event),
    /// A thread reply arrived; its content is not in the event.
    RefetchThread {
        channel_id: Id,
        root_id: Id,
        /// The new reply @mentions you.
        mentions_me: bool,
    },
    /// A help desk conversation changed status, assignee or messages.
    RefreshTicket(Id),
    RefreshChannels,
    /// An admin changed the organisation's emoji.
    RefreshEmoji,
    /// A message arrived whose content is only in the history (system messages).
    RefetchLatest {
        channel_id: Id,
    },
    Pinned {
        channel_id: Id,
        message_id: Id,
        pinned: bool,
    },
    /// Your reminder was set, moved, became due (`fired`) or went away (`None`).
    Reminder {
        channel_id: Id,
        message_id: Id,
        reminder: Option<Reminder>,
        /// The notification text Inbox sends when it fires.
        fired: Option<String>,
    },
}

/// `MessageReminder` (GraphQL or socket) → model.
fn reminder(r: &Value) -> Reminder {
    Reminder {
        id: s(&r["_id"]),
        at: ts(&r["remindAt"]),
        due: r["state"]
            .as_str()
            .is_some_and(|x| x.eq_ignore_ascii_case("due")),
    }
}

fn presence(status: &str) -> Presence {
    match status {
        "online" => Presence::Online,
        "away" => Presence::Away,
        "dnd" => Presence::Dnd,
        _ => Presence::Offline,
    }
}

/// Socket.IO event → backend actions. Unknown events are ignored; events
/// that do not decode as expected are logged and dropped.
pub fn decode(
    name: &str,
    args: &[Value],
    me: &str,
    is_ticket: impl Fn(&str) -> bool,
) -> Vec<Decoded> {
    let arg = |i: usize| args.get(i).unwrap_or(&Value::Null);
    match name {
        "ConversationUpdated" => {
            let conv = s(arg(0));
            let msg = arg(1);
            let action = arg(2).as_str().unwrap_or("");
            // Mentions travel as user ids (or "all"); the text only says @username.
            let mentions_me = msg["mentions"]
                .as_array()
                .is_some_and(|l| l.iter().any(|v| v == me || v == "all"));
            if is_ticket(&conv) {
                return vec![Decoded::RefreshTicket(conv)];
            }
            match action {
                "CreateMessage" | "MessageEdited" => {
                    if let Some(root) =
                        opt(&msg["threadId"]).filter(|_| msg["sendToChannel"] != true)
                    {
                        return vec![Decoded::RefetchThread {
                            channel_id: conv,
                            root_id: root,
                            mentions_me: mentions_me && action == "CreateMessage",
                        }];
                    }
                    // The event leaves out what a system message says; the history has it.
                    if msg["type"] == "System" && action == "CreateMessage" {
                        return vec![Decoded::RefetchLatest { channel_id: conv }];
                    }
                    let m = Message {
                        id: s(&msg["id"]),
                        channel_id: conv,
                        author_id: s(&msg["from"]),
                        at: ts(&msg["createdAt"]),
                        text: opt(&msg["content"])
                            .or_else(|| opt(&msg["html"]).map(|h| strip_tags(&h)))
                            .unwrap_or_default(),
                        reactions: reactions(&msg["reactions"], me),
                        attachments: msg["attachments"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .map(attachment)
                            .chain(
                                opt(&msg["html"])
                                    .map(|h| html_images(&h))
                                    .unwrap_or_default(),
                            )
                            .collect(),
                        reply_count: msg["threadReplyCount"].as_u64().unwrap_or(0) as u32,
                        thread_root: None,
                        edited: action == "MessageEdited",
                        pinned: false,
                        reminder: None,
                        system: system_note(msg),
                        link: link_preview(&msg["linkPreview"]),
                        blocks: ui_blocks(&msg["uiBlocks"]),
                        ticket_draft: ticket_draft(&msg["ticketDraft"]),
                        rich_html: (msg["type"] == "Webhook")
                            .then(|| opt(&msg["html"]))
                            .flatten(),
                        mentions_me: mentions_me && action == "CreateMessage",
                    };
                    if m.id.is_empty() {
                        return vec![];
                    }
                    let ev = if action == "CreateMessage" {
                        Event::MessageCreated(m)
                    } else {
                        Event::MessageUpdated(m)
                    };
                    vec![Decoded::Event(ev)]
                }
                "MessageDeleted" => vec![Decoded::Event(Event::MessageDeleted {
                    channel_id: conv,
                    message_id: s(&msg["id"]),
                })],
                "ConversationCreated" | "ConversationDeleted" | "ConversationAdminsChanged" => {
                    vec![Decoded::RefreshChannels]
                }
                _ => vec![],
            }
        }
        "TypingStatusUpdated" => {
            let p = arg(0);
            let channel_id = s(&p["conversationId"]);
            let thread_root = opt(&p["threadId"]);
            p["typingUsers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|u| opt(&u["id"]))
                .filter(|u| u != me)
                .map(|user_id| {
                    Decoded::Event(Event::Typing {
                        channel_id: channel_id.clone(),
                        thread_root: thread_root.clone(),
                        user_id,
                    })
                })
                .collect()
        }
        "TeamChatStatusChanged" => {
            let p = arg(0);
            vec![Decoded::Event(Event::StatusChanged {
                user_id: s(&p["userId"]),
                status: custom_status(&p["customStatus"]),
            })]
        }
        "PresenceChanged" => {
            let p = arg(0);
            vec![Decoded::Event(Event::PresenceChanged {
                user_id: s(&p["userId"]),
                presence: presence(p["status"].as_str().unwrap_or("")),
            })]
        }
        "PresenceSnapshot" => arg(0)
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| {
                Decoded::Event(Event::PresenceChanged {
                    user_id: s(&p["userId"]),
                    presence: presence(p["status"].as_str().unwrap_or("")),
                })
            })
            .collect(),
        "ChannelCreated" | "ChannelDeleted" => vec![Decoded::RefreshChannels],
        "CustomEmojisUpdated" => vec![Decoded::RefreshEmoji],
        "MeetingStateChanged" => {
            let p = arg(0);
            vec![Decoded::Event(Event::CallChanged {
                channel_id: s(&p["conversationId"]),
                active: p["status"] == "active",
                video: p["mode"] != "Audio",
                participants: p["participants"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|x| x["leftAt"].is_null())
                    .map(|x| s(&x["userId"]))
                    .collect(),
                started_at: p["startedAt"].as_f64().unwrap_or(0.0) as i64,
            })]
        }
        "MessagePinUpdated" => {
            let p = arg(0);
            vec![Decoded::Pinned {
                channel_id: s(&p["conversationId"]),
                message_id: s(&p["messageId"]),
                pinned: p["isPinned"] == true,
            }]
        }
        "MessageReminderUpdated" => {
            let p = arg(0);
            let r = &p["reminder"];
            if p["action"] == "remove" {
                return vec![Decoded::Reminder {
                    channel_id: s(&p["conversationId"]),
                    message_id: s(&p["messageId"]),
                    reminder: None,
                    fired: None,
                }];
            }
            vec![Decoded::Reminder {
                channel_id: s(&r["conversationId"]),
                message_id: s(&r["messageId"]),
                reminder: Some(reminder(r)),
                fired: (p["fired"] == true)
                    .then(|| opt(&p["notification"]["body"]).unwrap_or_else(|| "Reminder".into())),
            }]
        }
        _ => vec![],
    }
}

// ---- Backend ------------------------------------------------------------------

pub struct Live {
    api: Api,
    me: Id,
    /// Your username: mentions in message text read `@username`.
    me_username: String,
    chat_root: String,
    state: Snapshot,
    /// Stored help desk status per ticket; status changes need the previous one.
    stored_status: HashMap<Id, String>,
    /// Client events to the socket (typing); set while `run` owns a socket.
    socket_out: Option<mpsc::UnboundedSender<(String, Value)>>,
    /// Per conversation: muted, and its own notification level.
    conv_notify: HashMap<Id, (bool, Option<NotifyLevel>)>,
    notify: NotifySettings,
}

fn notify_level(v: &Value) -> Option<NotifyLevel> {
    match v.as_str()? {
        "All" => Some(NotifyLevel::All),
        "Mentions" => Some(NotifyLevel::Mentions),
        _ => None,
    }
}

/// `UserConversationsStatuses` → (muted, own level).
fn conv_notify_entry(st: &Value) -> (Id, (bool, Option<NotifyLevel>)) {
    let muted = st["statuses"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|x| x == "Muted");
    (
        s(&st["_id"]),
        (muted, notify_level(&st["notificationLevel"])),
    )
}

impl Live {
    /// Signs in with the profile's session and loads the workspace.
    pub async fn connect(api: Api) -> Result<(Self, Snapshot)> {
        let data = api.run::<ops::Me>(ops::me::Variables {}).await?;
        let profile = ok(&data, "profile")?;
        let me = s(&profile["_id"]);
        let me_username = s(&profile["username"]);
        let chat_root = s(&profile["defaultChatChannelId"]);
        let t = &profile["settings"]["teamChatNotifications"];
        let notify = NotifySettings {
            level: notify_level(&t["level"]).unwrap_or_default(),
            paused: t["paused"] == true,
        };
        let conv_notify = profile["conversationsStatuses"]
            .as_array()
            .into_iter()
            .flatten()
            .map(conv_notify_entry)
            .collect();
        let mut live = Self {
            api,
            me,
            me_username,
            chat_root,
            state: Snapshot::default(),
            stored_status: HashMap::new(),
            socket_out: None,
            conv_notify,
            notify,
        };
        let snap = live.load().await?;
        Ok((live, snap))
    }

    /// Activity for what arrived while outpost was closed: unread direct
    /// messages and unread mentions of you, newest first. Inbox has no query
    /// for this, so it reads the newest page of each such conversation.
    pub async fn unread_activity(&self) -> Vec<Activity> {
        let me_name = self
            .state
            .users
            .get(&self.me)
            .map(|u| u.name.clone())
            .unwrap_or_default();
        let tags: Vec<String> = [
            me_name,
            self.me_username.clone(),
            "all".into(),
            "here".into(),
            "channel".into(),
        ]
        .into_iter()
        .filter(|t| !t.is_empty())
        .map(|t| format!("@{t}"))
        .collect();
        let wanted: Vec<&Channel> = self
            .state
            .channels
            .iter()
            .filter(|c| c.mentions > 0 || (c.kind == ChannelKind::Direct && c.unread > 0))
            .take(20)
            .collect();
        let mut out = Vec::new();
        for c in wanted {
            let Ok(page) = self.history(&c.id, None).await else {
                continue;
            };
            let mut msgs: Vec<Message> = page.iter().map(|m| message(m, &c.id, &self.me)).collect();
            msgs.sort_by_key(|m| m.at);
            // The newest `unread` messages are the unread ones.
            let unread = msgs.len().saturating_sub(c.unread as usize);
            for m in msgs
                .into_iter()
                .skip(unread)
                .filter(|m| m.author_id != self.me && m.system.is_none())
            {
                let direct = c.kind == ChannelKind::Direct;
                if !direct && !tags.iter().any(|t| m.text.contains(t.as_str())) {
                    continue;
                }
                out.push(Activity {
                    kind: if direct {
                        ActivityKind::Direct
                    } else {
                        ActivityKind::Mention
                    },
                    at: m.at,
                    actor: self
                        .state
                        .users
                        .get(&m.author_id)
                        .map(|u| u.name.clone())
                        .unwrap_or(m.author_id.clone()),
                    summary: m.text.clone(),
                    target: Target::Message {
                        channel_id: c.id.clone(),
                        message_id: m.id.clone(),
                    },
                    read: false,
                });
            }
        }
        out.sort_by_key(|a| std::cmp::Reverse(a.at));
        out
    }

    /// The organisation's own emoji names; empty when they cannot be read.
    async fn custom_emoji(&self) -> Vec<String> {
        match self
            .api
            .run::<ops::CustomEmojis>(ops::custom_emojis::Variables {})
            .await
        {
            Ok(d) => d["organization"]["customEmojis"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|e| s(&e["name"]))
                .filter(|n| !n.is_empty())
                .collect(),
            Err(e) => {
                tracing::warn!("custom emoji: {e}");
                vec![]
            }
        }
    }

    async fn load(&mut self) -> Result<Snapshot> {
        let me = self.me.clone();
        let users_data = self
            .api
            .run::<ops::Users>(ops::users::Variables {
                limit: Some(500),
                offset: Some(0),
            })
            .await?;
        let mut users: BTreeMap<Id, User> = ok(&users_data, "users")?["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|u| {
                let id = s(&u["_id"]);
                let name = opt(&u["displayName"])
                    .or_else(|| opt(&u["username"]))
                    .unwrap_or_else(|| id.clone());
                (
                    id.clone(),
                    User {
                        id,
                        name,
                        presence: Presence::Offline,
                        avatar: opt(&u["userAvatar"]["image"]["downloadUrl"]),
                        status: None,
                    },
                )
            })
            .collect();
        if let Some(u) = users.get_mut(&me) {
            u.presence = Presence::Online;
        }
        // Chosen availability (away, dnd, invisible); online/offline arrives from the socket.
        let statuses = self
            .api
            .run::<ops::TeamChatStatuses>(ops::team_chat_statuses::Variables {})
            .await?;
        for st in statuses["teamChatStatuses"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(u) = users.get_mut(st["userId"].as_str().unwrap_or("")) {
                u.status = custom_status(&st["customStatus"]);
            }
            let presence = match st["availability"]["value"].as_str() {
                Some("away") => Presence::Away,
                Some("dnd") => Presence::Dnd,
                Some("invisible") => Presence::Offline,
                _ => continue,
            };
            if let Some(u) = users.get_mut(st["userId"].as_str().unwrap_or("")) {
                u.presence = presence;
            }
        }

        let unread_data = self
            .api
            .run::<ops::ChatUnread>(ops::chat_unread::Variables {})
            .await?;
        let unread: HashMap<String, u32> = ok(&unread_data, "chatUnread")
            .map(|u| {
                u["perConversation"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|p| {
                        (
                            s(&p["conversationId"]),
                            p["unread"].as_u64().unwrap_or(0) as u32,
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();

        let channels = self.channels(&users, &unread).await?;

        let desk = self
            .api
            .run::<ops::HelpdeskConversations>(ops::helpdesk_conversations::Variables {
                status: None,
                limit: PAGE,
                next_cursor: None,
                channel: None,
            })
            .await?;
        let mut tickets = Vec::new();
        for c in ok(&desk, "conversationListEmail")?["items"]
            .as_array()
            .into_iter()
            .flatten()
        {
            self.stored_status.insert(s(&c["_id"]), s(&c["status"]));
            tickets.push(ticket(c));
        }

        // The tag catalog is optional: a failure leaves tags unnamed, not the app unusable.
        let tags: Vec<Tag> = match self
            .api
            .run::<ops::AllTags>(ops::all_tags::Variables {
                status: "active".into(),
                page: Some(1),
                per_page: Some(500),
            })
            .await
        {
            Ok(data) => ok(&data, "getAllTags")
                .map(|t| {
                    t["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|x| Tag {
                            id: s(&x["_id"]),
                            name: s(&x["name"]),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            Err(e) => {
                tracing::warn!("tags: {e}");
                vec![]
            }
        };
        // Optional too: without it `:name:` simply stays text.
        let custom_emoji = self.custom_emoji().await;
        // Activity: `run` fills it from unread DMs and mentions (unread_activity), then from socket events.
        self.state = Snapshot {
            me,
            users,
            channels,
            messages: BTreeMap::new(),
            tickets,
            activity: vec![],
            tags,
            custom_emoji,
            notify: self.notify,
        };
        Ok(self.state.clone())
    }

    async fn channels(
        &self,
        users: &BTreeMap<Id, User>,
        unread: &HashMap<String, u32>,
    ) -> Result<Vec<Channel>> {
        let data = self
            .api
            .run::<ops::ChatConversations>(ops::chat_conversations::Variables {
                channel_id: self.chat_root.clone(),
            })
            .await?;
        let list = ok(&data, "conversations")?;
        let mut out = Vec::new();
        for (key, kind) in [
            ("conversationsChannels", ChannelKind::Channel),
            ("conversationsDirect", ChannelKind::Direct),
        ] {
            out.extend(
                list[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| chat_channel(c, kind, users, &self.me, unread)),
            );
        }
        for c in &mut out {
            if let Some((muted, level)) = self.conv_notify.get(&c.id) {
                c.muted = *muted;
                c.notify = *level;
            }
        }
        Ok(out)
    }

    async fn history(
        &self,
        conversation_id: &str,
        thread_id: Option<String>,
    ) -> Result<Vec<Value>> {
        let data = self
            .api
            .run::<ops::Messages>(ops::messages::Variables {
                conversation_id: conversation_id.to_owned(),
                thread_id,
                limit: PAGE,
                previous_cursor: None,
                next_cursor: None,
                referenced_msg: None,
            })
            .await?;
        Ok(ok(&data, "messages")?["items"]
            .as_array()
            .cloned()
            .unwrap_or_default())
    }

    /// Several conversations after a bulk change: one look at the queue,
    /// messages kept as already loaded.
    async fn refresh_tickets(&mut self, ids: &[Id]) -> Result<Vec<Event>> {
        let desk = self
            .api
            .run::<ops::HelpdeskConversations>(ops::helpdesk_conversations::Variables {
                status: None,
                limit: PAGE,
                next_cursor: None,
                channel: None,
            })
            .await?;
        let mut out = Vec::new();
        for c in ok(&desk, "conversationListEmail")?["items"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let id = s(&c["_id"]);
            if !ids.contains(&id) {
                continue;
            }
            self.stored_status.insert(id.clone(), s(&c["status"]));
            let mut t = ticket(c);
            if let Some(old) = self.state.tickets.iter().find(|x| x.id == id) {
                t.messages = old.messages.clone();
            }
            ticket_tag_names(&mut t, &self.state.tags);
            upsert_ticket(&mut self.state, t.clone());
            out.push(Event::TicketUpdated(t));
        }
        Ok(out)
    }

    /// "3 closed" or "2 of 3 closed; 1 failed (ACCESS_DENIED)".
    fn bulk_notice(result: &Value, total: usize, what: &str) -> String {
        let done = result["succeeded"].as_u64().unwrap_or(0);
        let failed: Vec<String> = result["failed"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| s(&f["code"]))
            .collect();
        if failed.is_empty() {
            format!("{done} {what}")
        } else {
            let mut codes = failed.clone();
            codes.sort();
            codes.dedup();
            format!(
                "{done} of {total} {what}; {} failed ({})",
                failed.len(),
                codes.join(", ")
            )
        }
    }

    async fn refresh_ticket(&mut self, id: &str) -> Result<Vec<Event>> {
        // ponytail: refetches the first page of the queue to find one ticket; add a single-conversation query when the queue outgrows a page.
        let desk = self
            .api
            .run::<ops::HelpdeskConversations>(ops::helpdesk_conversations::Variables {
                status: None,
                limit: PAGE,
                next_cursor: None,
                channel: None,
            })
            .await?;
        let found = ok(&desk, "conversationListEmail")?["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|c| c["_id"] == id)
            .cloned();
        let Some(c) = found else { return Ok(vec![]) };
        self.stored_status.insert(id.to_owned(), s(&c["status"]));
        let mut t = ticket(&c);
        t.messages = self
            .history(id, None)
            .await?
            .iter()
            .map(ticket_message)
            .collect();
        ticket_tag_names(&mut t, &self.state.tags);
        upsert_ticket(&mut self.state, t.clone());
        Ok(vec![Event::TicketUpdated(t)])
    }

    /// Runs one command against the server and returns what changed.
    pub async fn handle(&mut self, cmd: Command) -> Result<Vec<Event>> {
        match cmd {
            Command::LoadChannel { channel_id } => {
                let mut messages: Vec<Message> = self
                    .history(&channel_id, None)
                    .await?
                    .iter()
                    .map(|m| message(m, &channel_id, &self.me))
                    .collect();
                messages.sort_by_key(|m| m.at);
                // Your reminders in this conversation; a failure here only hides the marks.
                if let Ok(d) = self
                    .api
                    .run::<ops::MessageReminders>(ops::message_reminders::Variables {
                        conversation_id: channel_id.clone(),
                    })
                    .await
                {
                    for r in d["messageReminders"].as_array().into_iter().flatten() {
                        let id = s(&r["messageId"]);
                        if let Some(m) = messages.iter_mut().find(|m| m.id == id) {
                            m.reminder = Some(reminder(r));
                        }
                    }
                }
                self.state
                    .messages
                    .insert(channel_id.clone(), messages.clone());
                Ok(vec![Event::MessagesLoaded {
                    channel_id,
                    messages,
                }])
            }
            Command::LoadTicket { ticket_id } => {
                let msgs: Vec<TicketMessage> = self
                    .history(&ticket_id, None)
                    .await?
                    .iter()
                    .map(ticket_message)
                    .collect();
                let Some(t) = self.state.tickets.iter_mut().find(|t| t.id == ticket_id) else {
                    return Ok(vec![]);
                };
                t.messages = msgs;
                let catalog = self.state.tags.clone();
                ticket_tag_names(t, &catalog);
                Ok(vec![Event::TicketUpdated(t.clone())])
            }
            send @ Command::Send { .. } => self.send(send, client_id()).await,
            Command::DeskReply {
                ticket_id,
                text,
                note,
                files,
                recipients,
            } => {
                use ops::create_message::{MessageStatus, MessageType, Variables};
                let channel = self
                    .state
                    .tickets
                    .iter()
                    .find(|t| t.id == ticket_id)
                    .map(|t| t.channel)
                    .unwrap_or_default();
                // A live chat reply goes through its own mutation, as Inbox's apps do.
                if channel == TicketChannel::LiveChat && !note {
                    use ops::create_live_chat_message as lc;
                    let data = self
                        .api
                        .run_with_files::<ops::CreateLiveChatMessage>(
                            lc::Variables {
                                conversation_id: ticket_id.clone(),
                                type_: lc::MessageType::LiveChatOut,
                                status: lc::MessageStatus::Sent,
                                content: Some(text),
                                attachments: None,
                            },
                            &files,
                        )
                        .await?;
                    mutation_ok(&data, "createLiveChatMessage")?;
                    return self.refresh_ticket(&ticket_id).await;
                }
                // Without recipients the server addresses the reply from the conversation (as the web app does).
                let vars = Variables {
                    conversation_id: ticket_id.clone(),
                    type_: match (note, channel) {
                        (true, _) => MessageType::Note,
                        (false, TicketChannel::Sms) => MessageType::SmsOut,
                        (false, _) => MessageType::EmailOut,
                    },
                    status: MessageStatus::Sent,
                    content: Some(text),
                    html: None,
                    mentions: None,
                    thread_id: None,
                    send_to_channel: None,
                    attachments: None,
                    // To/Cc/Bcc belong to email only.
                    email_details: recipients.filter(|_| channel == TicketChannel::Email).map(
                        |r| ops::create_message::MessageEmailDetailsInput {
                            mail_msg_id: None,
                            in_reply_to: None,
                            reply_to: None,
                            from: None,
                            to: Some(r.to.into_iter().map(Some).collect()),
                            cc: Some(r.cc.into_iter().map(Some).collect()),
                            bcc: Some(r.bcc.into_iter().map(Some).collect()),
                            subject: None,
                        },
                    ),
                    sender_socket_id: None,
                    client_message_id: Some(client_id()),
                };
                let data = self
                    .api
                    .run_with_files::<ops::CreateMessage>(vars, &files)
                    .await?;
                mutation_ok(&data, "createMessage")?;
                self.refresh_ticket(&ticket_id).await
            }
            Command::BulkTicketStatus {
                ticket_ids,
                status,
                until,
            } => {
                use ops::bulk_edit_conversation_status::{ConversationStatus as S, Variables};
                let (next, what) = match status {
                    TicketStatus::Open => (S::Active, "reopened"),
                    TicketStatus::Closed => (S::Inactive, "closed"),
                    TicketStatus::Snoozed => (S::Snoozed, "snoozed"),
                };
                let snooze = (status == TicketStatus::Snoozed)
                    .then(|| until.unwrap_or_else(|| jiff::Timestamp::now().as_second() + 4 * 3600))
                    .map(|at| jiff::Timestamp::from_second(at).map(|t| t.to_string()))
                    .transpose()
                    .map_err(|e| Error::Config(e.to_string()))?;
                let data = self
                    .api
                    .run::<ops::BulkEditConversationStatus>(Variables {
                        conversation_ids: ticket_ids.clone(),
                        status: next,
                        snooze_timestamp: snooze,
                    })
                    .await?;
                let notice = Self::bulk_notice(
                    ok(&data, "bulkEditConversationStatus")?,
                    ticket_ids.len(),
                    what,
                );
                let mut events = self.refresh_tickets(&ticket_ids).await?;
                events.push(Event::Notice(notice));
                Ok(events)
            }
            Command::BulkAssign {
                ticket_ids,
                user_id,
            } => {
                let data = self
                    .api
                    .run::<ops::BulkAssignConversations>(
                        ops::bulk_assign_conversations::Variables {
                            conversation_ids: ticket_ids.clone(),
                            user_id: Some(user_id),
                        },
                    )
                    .await?;
                let notice = Self::bulk_notice(
                    ok(&data, "bulkAssignUserToConversation")?,
                    ticket_ids.len(),
                    "assigned",
                );
                let mut events = self.refresh_tickets(&ticket_ids).await?;
                events.push(Event::Notice(notice));
                Ok(events)
            }
            Command::SetCustomStatus {
                emoji,
                text,
                clear_after,
            } => {
                use ops::set_custom_status::{
                    CustomStatusClearAfter as C, CustomStatusInput, Variables,
                };
                let clear_after = match clear_after.as_str() {
                    "30m" => C::minutes30,
                    "1h" => C::hour1,
                    "2h" => C::hours2,
                    "today" => C::today,
                    "week" => C::thisWeek,
                    _ => C::never,
                };
                let data = self
                    .api
                    .run::<ops::SetCustomStatus>(Variables {
                        status: CustomStatusInput {
                            emoji: emoji.clone(),
                            text: text.clone(),
                            clear_after,
                            expires_at: None,
                            do_not_disturb_until: None,
                        },
                    })
                    .await?;
                ok(&data, "setCustomStatus")?;
                Ok(vec![Event::StatusChanged {
                    user_id: self.me.clone(),
                    status: Some(CustomStatus { emoji, text }),
                }])
            }
            Command::MarkSpam { ticket_id, block } => {
                let data = self
                    .api
                    .run::<ops::MarkSpam>(ops::mark_spam::Variables {
                        conversation_id: ticket_id.clone(),
                        block_contact: Some(block),
                    })
                    .await?;
                ok(&data, "markConversationAsSpam")?;
                self.state.tickets.retain(|t| t.id != ticket_id);
                Ok(vec![Event::TicketRemoved { ticket_id }])
            }
            Command::SetCustomerBlocked {
                ticket_id,
                contact_id,
                blocked,
            } => {
                if blocked {
                    let data = self
                        .api
                        .run::<ops::BlockContact>(ops::block_contact::Variables { contact_id })
                        .await?;
                    ok(&data, "blockContact")?;
                } else {
                    let data = self
                        .api
                        .run::<ops::UnblockContact>(ops::unblock_contact::Variables { contact_id })
                        .await?;
                    ok(&data, "unblockContact")?;
                }
                Box::pin(self.handle(Command::LoadCustomer { ticket_id })).await
            }
            Command::TicketDraft { message_id, action } => {
                let (data, field) = match action {
                    DraftAction::Create => (
                        self.api
                            .run::<ops::DraftTicket>(ops::draft_ticket::Variables { message_id })
                            .await?,
                        "draftTicketFromMessage",
                    ),
                    DraftAction::Accept { title } => (
                        self.api
                            .run::<ops::AcceptTicketDraft>(ops::accept_ticket_draft::Variables {
                                message_id,
                                title,
                            })
                            .await?,
                        "acceptTicketDraft",
                    ),
                    DraftAction::Reject => (
                        self.api
                            .run::<ops::RejectTicketDraft>(ops::reject_ticket_draft::Variables {
                                message_id,
                            })
                            .await?,
                        "rejectTicketDraft",
                    ),
                    DraftAction::Refresh => (
                        self.api
                            .run::<ops::RefreshTicketDraft>(ops::refresh_ticket_draft::Variables {
                                message_id,
                            })
                            .await?,
                        "refreshTicketDraft",
                    ),
                    DraftAction::Retitle { title } => (
                        self.api
                            .run::<ops::UpdateTicketDraft>(ops::update_ticket_draft::Variables {
                                message_id,
                                title: Some(title),
                            })
                            .await?,
                        "updateTicketDraft",
                    ),
                };
                let m = ok(&data, field)?;
                let channel_id = s(&m["conversationId"]["_id"]);
                Ok(vec![Event::MessageUpdated(message(
                    m,
                    &channel_id,
                    &self.me,
                ))])
            }
            Command::LoadThreads => {
                let data = self
                    .api
                    .run::<ops::FollowedThreads>(ops::followed_threads::Variables {})
                    .await?;
                Ok(vec![Event::ThreadsLoaded(followed_threads(
                    &data, &self.me,
                )?)])
            }
            Command::FollowThread { thread_id, follow } => {
                if follow {
                    let data = self
                        .api
                        .run::<ops::FollowThread>(ops::follow_thread::Variables { thread_id })
                        .await?;
                    ok(&data, "followThread")?;
                } else {
                    let data = self
                        .api
                        .run::<ops::UnfollowThread>(ops::unfollow_thread::Variables { thread_id })
                        .await?;
                    ok(&data, "unfollowThread")?;
                }
                Ok(vec![Event::Notice(
                    if follow {
                        "following the thread"
                    } else {
                        "stopped following the thread"
                    }
                    .into(),
                )])
            }
            Command::ClearCustomStatus => {
                let data = self
                    .api
                    .run::<ops::ClearCustomStatus>(ops::clear_custom_status::Variables {})
                    .await?;
                ok(&data, "clearCustomStatus")?;
                Ok(vec![Event::StatusChanged {
                    user_id: self.me.clone(),
                    status: None,
                }])
            }
            Command::LoadCustomer { ticket_id } => {
                let data = self
                    .api
                    .run::<ops::Contact>(ops::contact::Variables {
                        conversation_id: ticket_id.clone(),
                    })
                    .await?;
                Ok(vec![Event::CustomerLoaded {
                    ticket_id,
                    customer: customer(&data),
                }])
            }
            Command::AddCustomerNote {
                ticket_id,
                contact_id,
                text,
            } => {
                let data = self
                    .api
                    .run::<ops::AddContactNote>(ops::add_contact_note::Variables {
                        contact_id,
                        value: text,
                    })
                    .await?;
                ok(&data, "addContactNote")?;
                Box::pin(self.handle(Command::LoadCustomer { ticket_id })).await
            }
            Command::LoadAnalytics { days } => {
                let now = jiff::Timestamp::now();
                let from = now
                    .checked_sub(jiff::SignedDuration::from_hours(24 * i64::from(days)))
                    .map_err(|e| Error::Config(e.to_string()))?;
                let timezone = jiff::tz::TimeZone::system()
                    .iana_name()
                    .unwrap_or("UTC")
                    .to_owned();
                let data = self
                    .api
                    .run::<ops::Analytics>(ops::analytics::Variables {
                        from: from.to_string(),
                        to: now.to_string(),
                        timezone,
                    })
                    .await?;
                let a = analytics(&data, days).map_err(|e| match e {
                    Error::Server(m) if m.contains("permission") => Error::Server(
                        "Analytics needs the \"View analytics\" permission in Inbox; ask an admin"
                            .into(),
                    ),
                    e => e,
                })?;
                Ok(vec![Event::AnalyticsLoaded(a)])
            }
            Command::SetChannelNotify { channel_id, level } => {
                use ops::set_conversation_notification::{
                    ConversationNotificationValue as V, Variables,
                };
                let value = match level {
                    None => V::Muted,
                    Some(NotifyLevel::All) => V::All,
                    Some(NotifyLevel::Mentions) => V::Mentions,
                };
                let data = self
                    .api
                    .run::<ops::SetConversationNotification>(Variables {
                        conversation_id: channel_id.clone(),
                        value,
                    })
                    .await?;
                mutation_ok(&data, "setConversationNotification")?;
                let (id, entry) =
                    conv_notify_entry(&data["setConversationNotification"]["conversationStatus"]);
                let key = if id.is_empty() { channel_id } else { id };
                self.conv_notify.insert(key.clone(), entry);
                if let Some(c) = self.state.channels.iter_mut().find(|c| c.id == key) {
                    c.muted = entry.0;
                    c.notify = entry.1;
                }
                Ok(vec![Event::ChannelsUpdated(self.state.channels.clone())])
            }
            Command::DeskSend {
                from,
                subject,
                text,
                recipients: r,
            } => {
                let to = crate::public_api::To {
                    to: r.to,
                    cc: r.cc,
                    bcc: r.bcc,
                };
                let conversation =
                    crate::public_api::send(self.api.resolved(), &from, &to, &subject, &text)
                        .await?;
                // The new conversation reaches the Desk list through the socket; fetch it now too.
                self.refresh_ticket(&conversation).await.or(Ok(vec![]))
            }
            Command::DeskForward {
                ticket_id,
                message_id,
                comment,
                recipients: r,
            } => {
                let to = crate::public_api::To {
                    to: r.to,
                    cc: r.cc,
                    bcc: r.bcc,
                };
                let comment = (!comment.is_empty()).then_some(comment);
                crate::public_api::forward(self.api.resolved(), &message_id, &to, comment).await?;
                self.refresh_ticket(&ticket_id).await
            }
            Command::React {
                channel_id,
                message_id,
                emoji,
            } => {
                let mine = self
                    .find(&channel_id, &message_id)
                    .is_some_and(|m| m.reactions.iter().any(|r| r.emoji == emoji && r.mine));
                // The organisation's own emoji go as their `:name:` shortcode in both fields.
                let custom_code =
                    (emoji.len() > 2 && emoji.starts_with(':') && emoji.ends_with(':'))
                        .then(|| emoji.clone());
                let data = if mine {
                    self.api
                        .run::<ops::DeleteReaction>(ops::delete_reaction::Variables {
                            message_id: message_id.clone(),
                            emoji: Some(emoji.clone()),
                            code: custom_code.clone(),
                        })
                        .await?
                } else {
                    self.api
                        .run::<ops::AddReaction>(ops::add_reaction::Variables {
                            message_id: message_id.clone(),
                            emoji: Some(emoji.clone()),
                            code: custom_code.clone(),
                        })
                        .await?
                };
                mutation_ok(
                    &data,
                    if mine {
                        "deleteReaction"
                    } else {
                        "addReaction"
                    },
                )?;
                let Some(m) = self.find_mut(&channel_id, &message_id) else {
                    return Ok(vec![]);
                };
                toggle_reaction(m, &emoji, !mine);
                Ok(vec![Event::MessageUpdated(m.clone())])
            }
            Command::MarkRead { channel_id } => {
                let mut last = self
                    .state
                    .messages
                    .get(&channel_id)
                    .and_then(|l| l.iter().rev().find(|m| m.thread_root.is_none()))
                    .map(|m| m.id.clone());
                // Not opened yet (`:read all`): Inbox needs the newest message's id.
                if last.is_none() {
                    last = self
                        .history(&channel_id, None)
                        .await?
                        .iter()
                        // Top level: no thread, or the root of one (its own id).
                        .filter(|m| opt(&m["threadId"]).is_none_or(|t| t == s(&m["_id"])))
                        .max_by_key(|m| ts(&m["createdAt"]))
                        .map(|m| s(&m["_id"]));
                }
                if let Some(last) = last {
                    let data = self
                        .api
                        .run::<ops::MarkConversationRead>(ops::mark_conversation_read::Variables {
                            conversation_id: channel_id,
                            last_seen_msg: last,
                        })
                        .await?;
                    mutation_ok(&data, "editConversationSubscription")?;
                }
                Ok(vec![])
            }
            Command::SetTicketStatus {
                ticket_id,
                status,
                until,
            } => {
                use ops::edit_conversation_status::{ConversationStatus as S, Variables};
                let stored = |x: &str| match x {
                    "Unread" => S::Unread,
                    "Read" => S::Read,
                    "Inactive" => S::Inactive,
                    "Snoozed" => S::Snoozed,
                    "Done" => S::Done,
                    "Archived" => S::Archived,
                    _ => S::Active,
                };
                let prev = stored(
                    self.stored_status
                        .get(&ticket_id)
                        .map(String::as_str)
                        .unwrap_or("Active"),
                );
                let (next, snooze) = match status {
                    TicketStatus::Open => (S::Active, None),
                    TicketStatus::Closed => (S::Inactive, None),
                    TicketStatus::Snoozed => {
                        let at =
                            until.unwrap_or_else(|| jiff::Timestamp::now().as_second() + 4 * 3600);
                        let at = jiff::Timestamp::from_second(at)
                            .map_err(|e| Error::Config(e.to_string()))?;
                        (S::Snoozed, Some(at.to_string()))
                    }
                };
                let data = self
                    .api
                    .run::<ops::EditConversationStatus>(Variables {
                        conversation_id: ticket_id.clone(),
                        status: next,
                        prev_status: prev,
                        snooze_timestamp: snooze,
                        sender_socket_id: None,
                    })
                    .await?;
                mutation_ok(&data, "editConversationStatus")?;
                self.refresh_ticket(&ticket_id).await
            }
            Command::AssignTicket { ticket_id, user_id } => {
                let data = self
                    .api
                    .run::<ops::AssignConversation>(ops::assign_conversation::Variables {
                        conversation_id: ticket_id.clone(),
                        user_id: Some(user_id),
                    })
                    .await?;
                mutation_ok(&data, "assignUserToConversation")?;
                self.refresh_ticket(&ticket_id).await
            }
            Command::Edit {
                channel_id,
                message_id,
                text,
            } => {
                let data = self
                    .api
                    .run::<ops::EditMessage>(ops::edit_message::Variables {
                        message_id: message_id.clone(),
                        content: Some(text.clone()),
                        html: None,
                    })
                    .await?;
                mutation_ok(&data, "editMessage")?;
                let Some(m) = self.find_mut(&channel_id, &message_id) else {
                    return Ok(vec![]);
                };
                m.text = text;
                m.edited = true;
                Ok(vec![Event::MessageUpdated(m.clone())])
            }
            Command::Delete {
                channel_id,
                message_id,
            } => {
                let data = self
                    .api
                    .run::<ops::DeleteMessage>(ops::delete_message::Variables {
                        message_id: message_id.clone(),
                    })
                    .await?;
                mutation_ok(&data, "deleteMessage")?;
                if let Some(l) = self.state.messages.get_mut(&channel_id) {
                    l.retain(|m| m.id != message_id);
                }
                Ok(vec![Event::MessageDeleted {
                    channel_id,
                    message_id,
                }])
            }
            Command::Pin {
                channel_id,
                message_id,
                pinned,
            } => {
                let field = if pinned {
                    let d = self
                        .api
                        .run::<ops::PinMessage>(ops::pin_message::Variables {
                            message_id: message_id.clone(),
                        })
                        .await?;
                    mutation_ok(&d, "pinMessage")?;
                    "pinMessage"
                } else {
                    let d = self
                        .api
                        .run::<ops::UnpinMessage>(ops::unpin_message::Variables {
                            message_id: message_id.clone(),
                        })
                        .await?;
                    mutation_ok(&d, "unpinMessage")?;
                    "unpinMessage"
                };
                tracing::debug!("{field} {message_id}");
                let Some(m) = self.find_mut(&channel_id, &message_id) else {
                    return Ok(vec![]);
                };
                m.pinned = pinned;
                Ok(vec![Event::MessageUpdated(m.clone())])
            }
            Command::Remind {
                channel_id,
                message_id,
                at,
            } => {
                let current = self
                    .find(&channel_id, &message_id)
                    .and_then(|m| m.reminder.clone());
                let new = match (at, current) {
                    (Some(at), _) => {
                        let remind_at = jiff::Timestamp::from_second(at)
                            .map_err(|e| Error::Config(e.to_string()))?
                            .to_string();
                        let d = self
                            .api
                            .run::<ops::SetMessageReminder>(ops::set_message_reminder::Variables {
                                message_id: message_id.clone(),
                                remind_at,
                            })
                            .await?;
                        mutation_ok(&d, "setMessageReminder")?;
                        Some(reminder(&d["setMessageReminder"]))
                    }
                    (None, Some(r)) => {
                        // A due reminder is done; a scheduled one is cancelled.
                        let field = if r.due {
                            let d = self
                                .api
                                .run::<ops::CompleteMessageReminder>(
                                    ops::complete_message_reminder::Variables { reminder_id: r.id },
                                )
                                .await?;
                            mutation_ok(&d, "completeMessageReminder")?;
                            "completeMessageReminder"
                        } else {
                            let d = self
                                .api
                                .run::<ops::RemoveMessageReminder>(
                                    ops::remove_message_reminder::Variables { reminder_id: r.id },
                                )
                                .await?;
                            mutation_ok(&d, "removeMessageReminder")?;
                            "removeMessageReminder"
                        };
                        tracing::debug!("{field} {message_id}");
                        None
                    }
                    (None, None) => None,
                };
                let Some(m) = self.find_mut(&channel_id, &message_id) else {
                    return Ok(vec![]);
                };
                m.reminder = new;
                Ok(vec![Event::MessageUpdated(m.clone())])
            }
            Command::Typing {
                channel_id,
                thread_root,
                typing,
            } => {
                // Best effort: no socket (commands, offline) means nobody sees it anyway.
                if let Some(tx) = &self.socket_out {
                    let payload = serde_json::json!({ "conversationId": channel_id, "threadId": thread_root, "messageType": "chat", "isTyping": typing });
                    let _ = tx.send(("typing_update".into(), payload));
                }
                Ok(vec![])
            }
            Command::SetTicketTags {
                ticket_id,
                add,
                remove,
            } => {
                let ids = |names: &[String]| -> Result<Vec<Option<String>>> {
                    names
                        .iter()
                        .map(|n| {
                            self.state
                                .tags
                                .iter()
                                .find(|t| t.name.eq_ignore_ascii_case(n) || &t.id == n)
                                .map(|t| Some(t.id.clone()))
                                .ok_or_else(|| Error::NotFound(format!("no tag `{n}`")))
                        })
                        .collect()
                };
                let (add, remove) = (ids(&add)?, ids(&remove)?);
                // Tags live on messages: tag the newest one of the conversation.
                let newest = self
                    .history(&ticket_id, None)
                    .await?
                    .iter()
                    .max_by_key(|m| ts(&m["createdAt"]))
                    .map(|m| s(&m["_id"]));
                let message_id = newest.ok_or_else(|| {
                    Error::NotFound("the conversation has no messages to tag".into())
                })?;
                let data = self
                    .api
                    .run::<ops::UpdateMessageTags>(ops::update_message_tags::Variables {
                        message_id,
                        add_tag_ids: Some(add),
                        remove_tag_ids: Some(remove),
                    })
                    .await?;
                mutation_ok(&data, "updateMessageTags")?;
                self.refresh_ticket(&ticket_id).await
            }
            Command::Search { query } => {
                // Both halves of Inbox; one failing (no help desk access) still shows the other.
                let mut messages = self.search(&query, false).await.unwrap_or_default();
                messages.extend(self.search(&query, true).await.unwrap_or_default());
                Ok(vec![Event::SearchResults { query, messages }])
            }
            Command::SetPresence(p) => {
                use ops::set_availability::{TeamChatAvailability as A, Variables};
                let availability = match p {
                    Presence::Away => Some(A::away),
                    Presence::Dnd => Some(A::dnd),
                    Presence::Offline => Some(A::invisible),
                    Presence::Online => None,
                };
                let data = self
                    .api
                    .run::<ops::SetAvailability>(Variables {
                        availability,
                        until: None,
                    })
                    .await?;
                ok(&data, "setTeamChatAvailability")?;
                Ok(vec![Event::PresenceChanged {
                    user_id: self.me.clone(),
                    presence: p,
                }])
            }
        }
    }

    /// `client_id` stays the same across retries, so the server can drop a
    /// duplicate when a send that timed out had in fact arrived.
    async fn send(&mut self, cmd: Command, client_id: String) -> Result<Vec<Event>> {
        use ops::create_message::{MessageStatus, MessageType, Variables};
        let Command::Send {
            channel_id,
            text,
            thread_root,
            files,
        } = cmd
        else {
            return Ok(vec![]);
        };
        let vars = Variables {
            conversation_id: channel_id.clone(),
            type_: MessageType::Chat,
            status: MessageStatus::Sent,
            content: Some(text),
            html: None,
            mentions: None,
            thread_id: thread_root.clone(),
            send_to_channel: None,
            attachments: None,
            email_details: None,
            sender_socket_id: None,
            client_message_id: Some(client_id),
        };
        let data = self
            .api
            .run_with_files::<ops::CreateMessage>(vars, &files)
            .await?;
        mutation_ok(&data, "createMessage")?;
        // Our own sockets are excluded from the broadcast: apply the result here.
        let mut m = message(&data["createMessage"]["message"], &channel_id, &self.me);
        m.author_id = self.me.clone();
        m.thread_root = thread_root.clone();
        let mut out = vec![Event::MessageCreated(m.clone())];
        let list = self.state.messages.entry(channel_id).or_default();
        if let Some(root) = thread_root.and_then(|r| list.iter_mut().find(|x| x.id == r)) {
            root.reply_count += 1;
            out.push(Event::MessageUpdated(root.clone()));
        }
        list.push(m);
        Ok(out)
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.state
    }

    /// A page of a channel's history, or of one thread with `thread`.
    pub async fn messages(&self, channel_id: &str, thread: Option<&str>) -> Result<Vec<Message>> {
        let mut out: Vec<Message> = self
            .history(channel_id, thread.map(str::to_owned))
            .await?
            .iter()
            .map(|m| message(m, channel_id, &self.me))
            .collect();
        out.sort_by_key(|m| m.at);
        Ok(out)
    }

    /// Server-side search in Team Chat or (with `desk`) the help desk.
    pub async fn search(&self, query: &str, desk: bool) -> Result<Vec<Message>> {
        let data = self
            .api
            .run::<ops::SearchMessages>(ops::search_messages::Variables {
                search_query: Some(query.to_owned()),
                msg_type: if desk { "helpdesk" } else { "teamchat" }.to_owned(),
                page: Some(1),
                per_page: Some(50),
            })
            .await?;
        Ok(ok(&data, "searchMessages")?["items"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|m| message(m, &s(&m["conversation"]["_id"]), &self.me))
            .collect())
    }

    fn find(&self, channel_id: &str, message_id: &str) -> Option<&Message> {
        self.state
            .messages
            .get(channel_id)?
            .iter()
            .find(|m| m.id == message_id)
    }

    fn find_mut(&mut self, channel_id: &str, message_id: &str) -> Option<&mut Message> {
        self.state
            .messages
            .get_mut(channel_id)?
            .iter_mut()
            .find(|m| m.id == message_id)
    }

    async fn on_socket(&mut self, d: Decoded) -> Result<Vec<Event>> {
        match d {
            Decoded::Event(mut e) => {
                match &e {
                    Event::MessageCreated(m) | Event::MessageUpdated(m) => {
                        let list = self.state.messages.entry(m.channel_id.clone()).or_default();
                        match list.iter_mut().find(|x| x.id == m.id) {
                            Some(slot) => {
                                // Already here (your own message, applied from the send's
                                // answer, coming back over the socket): an update, not a new one.
                                *slot = m.clone();
                                if let Event::MessageCreated(m) = e {
                                    e = Event::MessageUpdated(m);
                                }
                            }
                            None => list.push(m.clone()),
                        }
                    }
                    Event::MessageDeleted {
                        channel_id,
                        message_id,
                    } => {
                        if let Some(l) = self.state.messages.get_mut(channel_id) {
                            l.retain(|m| &m.id != message_id);
                        }
                    }
                    _ => {}
                }
                Ok(vec![e])
            }
            Decoded::RefetchThread {
                channel_id,
                root_id,
                mentions_me,
            } => {
                let replies: Vec<Message> = self
                    .history(&channel_id, Some(root_id.clone()))
                    .await?
                    .iter()
                    .map(|m| message(m, &channel_id, &self.me))
                    .collect();
                let list = self.state.messages.entry(channel_id).or_default();
                let mut out = Vec::new();
                for mut r in replies.into_iter().filter(|r| r.id != root_id) {
                    r.thread_root = Some(root_id.clone());
                    if !list.iter().any(|x| x.id == r.id) {
                        list.push(r.clone());
                        out.push(Event::MessageCreated(r));
                    }
                }
                // The event was for the newest reply; the mention belongs to it.
                if let Some(Event::MessageCreated(r)) = out.last_mut() {
                    r.mentions_me = mentions_me;
                }
                if let Some(root) = list.iter_mut().find(|x| x.id == root_id) {
                    root.reply_count += out.len() as u32;
                    out.push(Event::MessageUpdated(root.clone()));
                }
                Ok(out)
            }
            Decoded::RefreshTicket(id) => self.refresh_ticket(&id).await,
            Decoded::Pinned {
                channel_id,
                message_id,
                pinned,
            } => {
                let Some(m) = self.find_mut(&channel_id, &message_id) else {
                    return Ok(vec![]);
                };
                m.pinned = pinned;
                Ok(vec![Event::MessageUpdated(m.clone())])
            }
            Decoded::Reminder {
                channel_id,
                message_id,
                reminder,
                fired,
            } => {
                let mut out = vec![];
                if let Some(m) = self.find_mut(&channel_id, &message_id) {
                    m.reminder = reminder;
                    out.push(Event::MessageUpdated(m.clone()));
                }
                if let Some(summary) = fired {
                    out.push(Event::ActivityAdded(Activity {
                        kind: ActivityKind::Reminder,
                        at: jiff::Timestamp::now().as_second(),
                        actor: "Reminder".into(),
                        summary,
                        target: Target::Message {
                            channel_id,
                            message_id,
                        },
                        read: false,
                    }));
                }
                Ok(out)
            }
            Decoded::RefetchLatest { channel_id } => {
                let mut page: Vec<Message> = self
                    .history(&channel_id, None)
                    .await?
                    .iter()
                    .map(|m| message(m, &channel_id, &self.me))
                    .collect();
                page.sort_by_key(|m| m.at);
                let list = self.state.messages.entry(channel_id).or_default();
                let mut out = Vec::new();
                for m in page.into_iter().filter(|m| m.thread_root.is_none()) {
                    if !list.iter().any(|x| x.id == m.id) {
                        list.push(m.clone());
                        out.push(Event::MessageCreated(m));
                    }
                }
                Ok(out)
            }
            Decoded::RefreshEmoji => {
                let names = self.custom_emoji().await;
                self.state.custom_emoji = names.clone();
                Ok(vec![Event::CustomEmojiUpdated(names)])
            }
            Decoded::RefreshChannels => {
                let channels = self.channels(&self.state.users, &HashMap::new()).await?;
                self.state.channels = channels.clone();
                Ok(vec![Event::ChannelsUpdated(channels)])
            }
        }
    }

    /// Runs until the UI drops its command sender. Socket drops reconnect
    /// with backoff and resync, since events missed while away are gone.
    pub async fn run(
        mut self,
        mut commands: mpsc::Receiver<Command>,
        events: mpsc::Sender<Event>,
        errors: mpsc::Sender<String>,
        mut store: Option<crate::cache::Cache>,
    ) {
        // What arrived while closed, oldest first so the newest ends on top.
        for a in self.unread_activity().await.into_iter().rev() {
            if events.send(Event::ActivityAdded(a)).await.is_err() {
                return;
            }
        }
        let (sock_tx, mut sock_rx) = mpsc::unbounded_channel::<(String, Vec<Value>)>();
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<(String, Value)>();
        self.socket_out = Some(out_tx);
        let (conn_tx, mut conn_rx) = mpsc::unbounded_channel::<bool>();
        let api = self.api.clone();
        tokio::spawn(async move {
            let mut backoff = 1;
            let mut force = false;
            loop {
                let token = match api.credential(force).await {
                    Ok(t) => t,
                    Err(e) => {
                        tracing::warn!("socket token: {e}");
                        tokio::time::sleep(Duration::from_secs(backoff)).await;
                        backoff = (backoff * 2).min(30);
                        continue;
                    }
                };
                let _ = conn_tx.send(true);
                let tx = sock_tx.clone();
                let result = socket::run(
                    &api.resolved().profile.api_url,
                    &token,
                    &mut out_rx,
                    |name, args| {
                        let _ = tx.send((name.to_owned(), args.to_vec()));
                    },
                )
                .await;
                let _ = conn_tx.send(false);
                force = matches!(result, Err(Error::NotSignedIn(_)));
                if sock_tx.is_closed() {
                    return;
                }
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(30);
            }
        });

        let mut connected_before = false;
        // Sends that failed on the network, retried after the next reconnect.
        // Kept in the cache too, so quitting while offline loses nothing.
        let mut outbox: Vec<(String, Command)> = store
            .as_ref()
            .and_then(|c| c.outbox().ok())
            .unwrap_or_default();
        loop {
            let produced = tokio::select! {
                cmd = commands.recv() => {
                    let Some(cmd) = cmd else { return };
                    match cmd {
                        send @ Command::Send { .. } => {
                            let id = client_id();
                            match self.send(send.clone(), id.clone()).await {
                                Err(Error::Network(e)) => {
                                    if let Some(c) = store.as_mut() {
                                        let _ = c.outbox_add(&id, &send);
                                    }
                                    outbox.push((id, send));
                                    Err(Error::Network(format!("{e}; message queued, it will be sent when the connection is back")))
                                }
                                other => other,
                            }
                        }
                        other => self.handle(other).await,
                    }
                }
                Some((name, args)) = sock_rx.recv() => {
                    let tickets: Vec<Id> = self.state.tickets.iter().map(|t| t.id.clone()).collect();
                    let mut out = Vec::new();
                    for d in decode(&name, &args, &self.me, |id| tickets.iter().any(|t| t == id)) {
                        match self.on_socket(d).await {
                            Ok(evs) => out.extend(evs),
                            Err(e) => tracing::warn!("socket {name}: {e}"),
                        }
                    }
                    Ok(out)
                }
                Some(up) = conn_rx.recv() => {
                    if !up {
                        Ok(vec![])
                    } else {
                        // Reconnected: whatever happened meanwhile is only in a fresh load.
                        let mut out = if connected_before { self.load().await.map(|s| vec![Event::Resynced(s)]) } else { Ok(vec![]) };
                        connected_before = true;
                        // Queued sends, from this run or a previous one, go out now, once each.
                        let mut still = Vec::new();
                        for (id, send) in std::mem::take(&mut outbox) {
                            let result = self.send(send.clone(), id.clone()).await;
                            match result {
                                Err(Error::Network(_)) => {
                                    still.push((id, send));
                                    continue;
                                }
                                Ok(evs) => {
                                    if let Ok(o) = out.as_mut() {
                                        o.extend(evs);
                                    }
                                }
                                Err(e) => tracing::warn!("queued message dropped: {e}"),
                            }
                            if let Some(c) = store.as_mut() {
                                let _ = c.outbox_remove(&id);
                            }
                        }
                        outbox = still;
                        out
                    }
                }
            };
            match produced {
                Ok(evs) => {
                    for e in evs {
                        if events.send(e).await.is_err() {
                            return;
                        }
                    }
                }
                Err(e) => {
                    let _ = errors.send(e.to_string()).await;
                }
            }
        }
    }
}

fn client_id() -> String {
    let mut b = [0u8; 12];
    getrandom::fill(&mut b).expect("OS random number generator");
    format!(
        "outpost-{}",
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    )
}

fn toggle_reaction(m: &mut Message, emoji: &str, add: bool) {
    match m.reactions.iter().position(|r| r.emoji == emoji) {
        Some(i) if add => {
            m.reactions[i].count += 1;
            m.reactions[i].mine = true;
        }
        Some(i) => {
            m.reactions[i].count = m.reactions[i].count.saturating_sub(1);
            m.reactions[i].mine = false;
            if m.reactions[i].count == 0 {
                m.reactions.remove(i);
            }
        }
        None if add => m.reactions.push(Reaction {
            emoji: emoji.into(),
            count: 1,
            mine: true,
        }),
        None => {}
    }
}

/// A ticket's tags: names of every tag on its messages.
fn ticket_tag_names(t: &mut Ticket, catalog: &[Tag]) {
    let mut names: Vec<String> = Vec::new();
    for id in t.messages.iter().flat_map(|m| &m.tags) {
        let name = catalog
            .iter()
            .find(|c| &c.id == id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| id.clone());
        if !names.contains(&name) {
            names.push(name);
        }
    }
    t.tags = names;
}

fn upsert_ticket(state: &mut Snapshot, t: Ticket) {
    match state.tickets.iter_mut().find(|x| x.id == t.id) {
        Some(slot) => *slot = t,
        None => state.tickets.push(t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn timestamps_in_every_shape() {
        assert_eq!(ts(&json!(1_765_272_000_000i64)), 1_765_272_000);
        assert_eq!(ts(&json!("1765272000000")), 1_765_272_000);
        assert_eq!(ts(&json!(1_765_272_000)), 1_765_272_000);
        assert_eq!(ts(&json!("2025-12-09T09:20:00Z")), 1_765_272_000);
        assert_eq!(ts(&json!(null)), 0);
    }

    #[test]
    fn graphql_message_maps_to_model() {
        let m = message(
            &json!({
                "_id": "m2", "userId": "u1", "content": "hi", "createdAt": "1765272000000", "status": "Edited",
                "threadId": "m1", "threadMeta": {"replyCount": 0},
                "reactions": [{"emoji": "👍", "owners": [{"_id": "me"}, {"_id": "u2"}]}],
                "attachments": [{"_id": "a", "name": "x.png", "mime": "image/png", "size": 10, "downloadUrl": "/files/a"}]
            }),
            "c1",
            "me",
        );
        assert_eq!(
            (m.id.as_str(), m.channel_id.as_str(), m.at),
            ("m2", "c1", 1_765_272_000)
        );
        assert_eq!(m.thread_root.as_deref(), Some("m1"));
        assert!(m.edited);
        assert_eq!((m.reactions[0].count, m.reactions[0].mine), (2, true));
        assert_eq!(m.attachments[0].url.as_deref(), Some("/files/a"));
        // A root message carries its own id as threadId: not a reply.
        assert_eq!(
            message(&json!({"_id": "r", "threadId": "r"}), "c", "me").thread_root,
            None
        );
        assert_eq!(
            message(&json!({"_id": "h", "html": "<p>a &amp; b</p>"}), "c", "me").text,
            "a & b"
        );
        let email = message(
            &json!({"_id": "e", "html": "<div>Hi,<br>see <a href=\"https://x.example\">this</a></div><blockquote>old mail</blockquote>"}),
            "c",
            "me",
        )
        .text;
        assert!(
            email.contains("see [this]") && email.contains("https://x.example"),
            "{email}"
        );
        assert!(
            email.lines().any(|l| l.starts_with("> old mail")),
            "{email}"
        );
    }

    #[test]
    fn ticket_status_simplification() {
        assert_eq!(ticket_status("Unread"), TicketStatus::Open);
        assert_eq!(ticket_status("Snoozed"), TicketStatus::Snoozed);
        assert_eq!(ticket_status("Done"), TicketStatus::Closed);
        let t = ticket(
            &json!({"_id": "t", "name": "jan@acme.io", "title": "VAT", "status": "Inactive", "waitingSince": "2025-12-09T09:20:00Z", "myReadState": {"unread": true}, "channel": {"inboxEmailAddress": "support@x"}}),
        );
        assert_eq!(
            (t.customer.as_str(), t.subject.as_str(), t.status, t.unread),
            ("jan@acme.io", "VAT", TicketStatus::Closed, true)
        );
    }

    #[test]
    fn socket_events_decode() {
        let none = |_: &str| false;
        let created = decode(
            "ConversationUpdated",
            &[
                json!("c1"),
                json!({"id": "m9", "from": "u1", "createdAt": 1765272000000i64, "content": "yo"}),
                json!("CreateMessage"),
            ],
            "me",
            none,
        );
        assert!(
            matches!(&created[..], [Decoded::Event(Event::MessageCreated(m))] if m.id == "m9" && m.author_id == "u1" && m.text == "yo")
        );

        let fired = decode(
            "MessageReminderUpdated",
            &[json!({"action": "upsert", "fired": true,
                "reminder": {"_id": "r1", "conversationId": "c1", "messageId": "m1", "remindAt": "2026-12-10T10:00:00.000Z", "state": "due"},
                "notification": {"title": "Reminder", "body": "Check the deploy"}})],
            "me",
            none,
        );
        assert!(
            matches!(&fired[..], [Decoded::Reminder { message_id, reminder: Some(r), fired: Some(b), .. }]
                if message_id == "m1" && r.due && r.id == "r1" && b == "Check the deploy"),
            "{fired:?}"
        );
        let gone = decode(
            "MessageReminderUpdated",
            &[
                json!({"action": "remove", "reminderId": "r1", "conversationId": "c1", "messageId": "m1"}),
            ],
            "me",
            none,
        );
        assert!(matches!(
            &gone[..],
            [Decoded::Reminder {
                reminder: None,
                fired: None,
                ..
            }]
        ));

        assert!(matches!(
            &decode(
                "CustomEmojisUpdated",
                &[json!({"organizationId": "o"})],
                "me",
                none
            )[..],
            [Decoded::RefreshEmoji]
        ));

        // System messages and calls read like the web app; the socket refetches system messages.
        let sys = |kind: &str, extra: serde_json::Value| {
            let mut d = json!({"type": kind});
            d.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            system_note(&json!({"type": "System", "systemMessageData": d})).unwrap()
        };
        assert_eq!(sys("Close", json!({})).text, "closed the conversation");
        let assign = sys("Assign", json!({"assigneeId": "u7"}));
        assert_eq!(
            (assign.text.as_str(), assign.people.as_slice()),
            ("assigned the conversation to {}", &["u7".to_owned()][..])
        );
        assert_eq!(
            sys("AddTag", json!({"tagNames": ["vip", "billing"]})).text,
            "added tag vip, billing"
        );
        assert!(!sys("AutoRoutedToSpamBlocked", json!({})).actor);
        let call = system_note(
            &json!({"type": "VideoCall", "callDetails": {"status": "Ended", "durationSec": 125}}),
        )
        .unwrap();
        assert_eq!(call.text, "📞 call · 3 min");
        assert!(system_note(&json!({"type": "Chat"})).is_none());
        let live = decode(
            "ConversationUpdated",
            &[
                json!("c1"),
                json!({"id": "s1", "type": "System"}),
                json!("CreateMessage"),
            ],
            "me",
            none,
        );
        assert!(matches!(&live[..], [Decoded::RefetchLatest { channel_id }] if channel_id == "c1"));
        let linked = decode(
            "ConversationUpdated",
            &[
                json!("c1"),
                json!({"id": "l1", "from": "u2", "content": "see https://x.io", "linkPreview": {"url": "https://x.io", "title": "X"}}),
                json!("CreateMessage"),
            ],
            "me",
            none,
        );
        assert!(
            matches!(&linked[..], [Decoded::Event(Event::MessageCreated(m))] if m.link.as_ref().is_some_and(|l| l.title.as_deref() == Some("X")))
        );

        // GIFs from the picker live in the HTML as <img>; they become inline attachments.
        let gifs = html_images(
            r#"hi <img src="https://static.klipy.com/ii/abc/party.gif" alt="gif" /><img src='http://x/y.gif'><img src="https://static.klipy.com/ii/abc/party.gif">"#,
        );
        assert_eq!(gifs.len(), 1, "https only, no duplicates");
        assert_eq!(
            (gifs[0].mime.as_str(), gifs[0].name.as_str()),
            ("image/gif", "GIF")
        );
        assert!(gifs[0].id.starts_with("embed-") && gifs[0].id.len() == 6 + 16);
        let m = message(
            &json!({"_id": "g1", "userId": "u", "content": "look", "html": "look<img src=\"https://static.klipy.com/a.gif\">"}),
            "c1",
            "me",
        );
        assert_eq!(m.attachments.len(), 1);

        // Errors read as what to do, with the right exit code.
        assert!(
            matches!(graphql_error("CONVERSATION_NOT_FOUND", ""), Error::NotFound(m) if m.starts_with("conversation not found"))
        );
        assert!(
            graphql_error("ACCESS_DENIED", "ViewHelpDesk")
                .to_string()
                .contains("permission")
        );
        assert!(matches!(
            graphql_error("UNAUTHENTICATED", ""),
            Error::NotSignedIn(_)
        ));

        // Mentions come as ids: you, or @all.
        for (ids, want) in [
            (json!(["me"]), true),
            (json!(["all"]), true),
            (json!(["u2"]), false),
        ] {
            let got = decode(
                "ConversationUpdated",
                &[
                    json!("c1"),
                    json!({"id": "x", "from": "u2", "content": "@pawel hi", "mentions": ids}),
                    json!("CreateMessage"),
                ],
                "me",
                none,
            );
            assert!(
                matches!(&got[..], [Decoded::Event(Event::MessageCreated(m))] if m.mentions_me == want),
                "{got:?}"
            );
            let thread = decode(
                "ConversationUpdated",
                &[
                    json!("c1"),
                    json!({"id": "x", "threadId": "m1", "mentions": ["me"]}),
                    json!("CreateMessage"),
                ],
                "me",
                none,
            );
            assert!(matches!(
                &thread[..],
                [Decoded::RefetchThread {
                    mentions_me: true,
                    ..
                }]
            ));
        }

        let reply = decode(
            "ConversationUpdated",
            &[
                json!("c1"),
                json!({"id": "r1", "threadId": "m1"}),
                json!("CreateMessage"),
            ],
            "me",
            none,
        );
        assert!(
            matches!(&reply[..], [Decoded::RefetchThread { channel_id, root_id, .. }] if channel_id == "c1" && root_id == "m1")
        );

        let desk = decode(
            "ConversationUpdated",
            &[json!("t1"), json!({}), json!("ConversationStatusChanged")],
            "me",
            |id| id == "t1",
        );
        assert!(matches!(&desk[..], [Decoded::RefreshTicket(id)] if id == "t1"));

        let deleted = decode(
            "ConversationUpdated",
            &[json!("c1"), json!({"id": "m9"}), json!("MessageDeleted")],
            "me",
            none,
        );
        assert!(
            matches!(&deleted[..], [Decoded::Event(Event::MessageDeleted { message_id, .. })] if message_id == "m9")
        );

        let typing = decode(
            "TypingStatusUpdated",
            &[json!({"conversationId": "c1", "typingUsers": [{"id": "me"}, {"id": "u2"}]})],
            "me",
            none,
        );
        assert!(
            matches!(&typing[..], [Decoded::Event(Event::Typing { user_id, .. })] if user_id == "u2")
        );

        let snap = decode(
            "PresenceSnapshot",
            &[json!([{"userId": "u1", "status": "online"}, {"userId": "u2", "status": "away"}])],
            "me",
            none,
        );
        assert_eq!(snap.len(), 2);
        assert!(decode("SomethingNew", &[], "me", none).is_empty());
        // Calls: who is in it now (people who left are not), video or audio.
        let call = decode(
            "MeetingStateChanged",
            &[
                json!({"conversationId": "c1", "meetingMessageId": "mm1", "mode": "Video", "status": "active",
                     "participants": [{"userId": "u1"}, {"userId": "u2", "leftAt": 1765400000000_i64}], "startedAt": 1}),
            ],
            "me",
            none,
        );
        assert!(
            matches!(&call[..], [Decoded::Event(Event::CallChanged { channel_id, active: true, video: true, participants, started_at: 1 })]
            if channel_id == "c1" && participants == &vec!["u1".to_owned()])
        );
        let pin = decode(
            "MessagePinUpdated",
            &[json!({"conversationId": "c1", "messageId": "m1", "isPinned": true})],
            "me",
            none,
        );
        assert!(
            matches!(&pin[..], [Decoded::Pinned { message_id, pinned: true, .. }] if message_id == "m1")
        );
    }

    #[test]
    fn errors_in_union_results_surface() {
        let data = json!({"messages": {"__typename": "Error", "errorCode": "CONVERSATION_NOT_FOUND", "errorMessage": "gone"}});
        assert!(
            ok(&data, "messages")
                .unwrap_err()
                .to_string()
                .contains("not found")
        );
        let failed = json!({"createMessage": {"__typename": "CreateMessage", "success": false, "errors": [{"errorMessage": "too big"}]}});
        assert!(
            mutation_ok(&failed, "createMessage")
                .unwrap_err()
                .to_string()
                .contains("too big")
        );
    }
}
