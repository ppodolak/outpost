//! Non-interactive commands (ADR-0011): the same core the TUI uses, human
//! output by default and `--json` for scripts. Diagnostics go to stderr,
//! results to stdout.

use std::io::{IsTerminal, Read};
use std::path::PathBuf;

use clap::Subcommand;
use outpost_core::graphql::Api;
use outpost_core::live::Live;
use outpost_core::model::*;
use outpost_core::{Error, Result, demo};
use serde_json::{Value, json};

#[derive(Subcommand)]
pub enum ChatCmd {
    /// List channels and direct messages.
    Channels {
        /// Only conversations with unread messages.
        #[arg(long)]
        unread: bool,
    },
    /// Print recent messages of a channel or thread.
    Read {
        /// `#channel`, `@person` or an id.
        target: String,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Thread root message id.
        #[arg(long)]
        thread: Option<String>,
    },
    /// Send a message. Without TEXT (or with `-`) the body is read from stdin.
    Send {
        target: String,
        text: Option<String>,
        /// Reply in this thread (root message id).
        #[arg(long)]
        thread: Option<String>,
        /// File to attach; repeatable.
        #[arg(long = "attach")]
        files: Vec<PathBuf>,
    },
    /// Add (or with --remove, take back) a reaction.
    React {
        target: String,
        message_id: String,
        emoji: String,
        #[arg(long)]
        remove: bool,
    },
    /// Replace the text of your message. Without TEXT the body is read from stdin.
    Edit {
        target: String,
        message_id: String,
        text: Option<String>,
    },
    /// Delete your message.
    Delete {
        target: String,
        message_id: String,
        /// Do not ask; required when stdin is not a terminal.
        #[arg(long)]
        yes: bool,
    },
    /// When a conversation notifies you: all, mentions, or mute. Saved in Inbox.
    Notify { target: String, level: String },
    /// Remind me about a message: WHEN is 30m, 2h, 1d, tomorrow, 14:30, or `done`.
    Remind {
        target: String,
        message_id: String,
        when: String,
    },
    /// The threads you follow, unread first.
    Threads,
    /// A Jira ticket from a message: `draft`, then `accept [--title]`, `reject`,
    /// `refresh` or `title <text>`.
    Jira {
        message_id: String,
        /// draft, accept, reject, refresh or title.
        action: String,
        /// The ticket's title (accept, title).
        #[arg(long)]
        title: Option<String>,
    },
    /// Follow a thread (by its first message's id).
    Follow { message_id: String },
    /// Stop following a thread.
    Unfollow { message_id: String },
    /// Pin (or with --remove, unpin) a message.
    Pin {
        target: String,
        message_id: String,
        #[arg(long)]
        remove: bool,
    },
}

#[derive(Subcommand)]
pub enum DeskCmd {
    /// List help desk conversations, longest waiting first.
    List {
        /// open, snoozed, closed or all.
        #[arg(long, default_value = "open")]
        status: String,
    },
    /// Print a conversation.
    Read { id: String },
    /// Who the customer of a conversation is: details, fields, the team's notes.
    Customer { id: String },
    /// Add a note about the customer of a conversation (kept in Inbox for the team).
    CustomerNote { id: String, text: String },
    /// Move a conversation to Spam; `--block` blocks its sender too.
    Spam {
        id: String,
        #[arg(long)]
        block: bool,
    },
    /// Block the customer of a conversation: their messages go to Spam.
    Block { id: String },
    /// Unblock the customer of a conversation.
    Unblock { id: String },
    /// Reply to the customer by email. Without TEXT the body is read from stdin.
    Reply {
        id: String,
        text: Option<String>,
        #[arg(long = "attach")]
        files: Vec<PathBuf>,
        /// Copy everyone on the last email (reply-all).
        #[arg(long)]
        all: bool,
        /// Replace the To address(es); repeatable.
        #[arg(long)]
        to: Vec<String>,
        /// Add a Cc address; repeatable.
        #[arg(long)]
        cc: Vec<String>,
        /// Add a Bcc address; repeatable.
        #[arg(long)]
        bcc: Vec<String>,
    },
    /// Add an internal note (never sent to the customer).
    Note { id: String, text: Option<String> },
    /// Add (`+name`) or remove (`-name`) tags, e.g. `desk tag <id> +billing -vip`.
    Tag {
        id: String,
        #[arg(allow_hyphen_values = true, required = true)]
        changes: Vec<String>,
    },
    /// Forward a help desk email (needs an Inbox API key, see `api_key_command`).
    /// The message id is shown by `desk read --json`.
    Forward {
        message_id: String,
        /// Recipient; repeatable.
        #[arg(long, required = true)]
        to: Vec<String>,
        #[arg(long)]
        cc: Vec<String>,
        #[arg(long)]
        bcc: Vec<String>,
        /// A note above the forwarded email.
        #[arg(long)]
        comment: Option<String>,
    },
    /// Send a new email from one of your inboxes (needs an Inbox API key).
    /// Without TEXT the body is read from stdin.
    Send {
        /// The inbox's address (or id), e.g. support@yourcompany.com.
        #[arg(long)]
        from: String,
        #[arg(long, required = true)]
        to: Vec<String>,
        #[arg(long)]
        cc: Vec<String>,
        #[arg(long)]
        bcc: Vec<String>,
        #[arg(long)]
        subject: String,
        text: Option<String>,
    },
    /// Change status or assignee of one conversation, or of several at once.
    Set {
        /// One or more conversation ids.
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,
        /// open, snoozed or closed.
        #[arg(long)]
        status: Option<String>,
        /// Snooze until: 30m, 2h, 1d, tomorrow (9:00) or 14:30. Implies --status snoozed.
        #[arg(long)]
        snooze: Option<String>,
        /// `me` or a user id.
        #[arg(long)]
        assign: Option<String>,
    },
}

/// Where the data comes from: the built-in demo or the signed-in profile.
pub enum Source {
    Demo(Snapshot),
    Live(Box<Live>),
}

impl Source {
    pub async fn open(demo: bool, profile: Option<&str>) -> Result<Self> {
        if demo {
            return Ok(Source::Demo(demo::snapshot(now())));
        }
        let resolved = outpost_core::config::load()?.resolve(profile)?;
        let (live, _) = Live::connect(Api::new(outpost_core::http_client(), resolved)).await?;
        Ok(Source::Live(Box::new(live)))
    }

    fn snap(&self) -> &Snapshot {
        match self {
            Source::Demo(s) => s,
            Source::Live(l) => l.snapshot(),
        }
    }

    async fn messages(&self, channel_id: &str, thread: Option<&str>) -> Result<Vec<Message>> {
        match self {
            Source::Demo(s) => Ok(s
                .messages
                .get(channel_id)
                .into_iter()
                .flatten()
                .filter(|m| match thread {
                    Some(t) => m.id == t || m.thread_root.as_deref() == Some(t),
                    None => m.thread_root.is_none(),
                })
                .cloned()
                .collect()),
            Source::Live(l) => {
                let mut msgs = l.messages(channel_id, thread).await?;
                if thread.is_none() {
                    msgs.retain(|m| m.thread_root.is_none());
                }
                Ok(msgs)
            }
        }
    }

    /// The message, with its channel's history loaded first when live.
    async fn message(&mut self, channel_id: &str, message_id: &str) -> Result<Message> {
        if let Source::Live(l) = self {
            l.handle(Command::LoadChannel {
                channel_id: channel_id.to_owned(),
            })
            .await?;
        }
        // ponytail: looks in the newest page of the channel only; thread replies and older messages need --thread / paging.
        self.snap()
            .messages
            .get(channel_id)
            .and_then(|l| l.iter().find(|m| m.id == message_id))
            .cloned()
            .ok_or_else(|| {
                Error::NotFound(format!(
                    "no message `{message_id}` in the recent history of that conversation"
                ))
            })
    }

    async fn exec(&mut self, cmd: Command) -> Result<Vec<Event>> {
        match self {
            Source::Demo(s) => {
                let mut n = 0;
                Ok(demo::apply(s, cmd, &mut || {
                    n += 1;
                    format!("demo-{n}")
                }))
            }
            Source::Live(l) => l.handle(cmd).await,
        }
    }
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

fn iso(ts: i64) -> String {
    jiff::Timestamp::from_second(ts)
        .map(|t| t.to_string())
        .unwrap_or_default()
}

fn local_time(ts: i64) -> String {
    jiff::Timestamp::from_second(ts)
        .map(|t| {
            t.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// JSON contract (ADR-0011): timestamps as ISO-8601 UTC strings.
pub fn to_json<T: serde::Serialize>(v: &T) -> Value {
    fn walk(v: &mut Value) {
        match v {
            Value::Object(map) => {
                for (k, x) in map.iter_mut() {
                    if matches!(k.as_str(), "at" | "waiting_since" | "expires_at")
                        && let Some(n) = x.as_i64()
                    {
                        *x = Value::String(iso(n));
                    } else {
                        walk(x);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(walk),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(v).unwrap_or(Value::Null);
    walk(&mut v);
    v
}

fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

/// Control characters stripped from anything printed to a terminal.
fn clean(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}

fn label(c: &Channel) -> String {
    match c.kind {
        ChannelKind::Channel => format!("#{}", c.name),
        ChannelKind::Direct => format!("@{}", c.name),
    }
}

/// `#name`, `@name`, an id, or a unique bare name.
pub fn resolve_channel<'a>(snap: &'a Snapshot, target: &str) -> Result<&'a Channel> {
    let (kind, name) = match target.chars().next() {
        Some('#') => (Some(ChannelKind::Channel), &target[1..]),
        Some('@') => (Some(ChannelKind::Direct), &target[1..]),
        _ => (None, target),
    };
    if let Some(c) = snap.channels.iter().find(|c| c.id == target) {
        return Ok(c);
    }
    let found: Vec<&Channel> = snap
        .channels
        .iter()
        .filter(|c| kind.is_none_or(|k| c.kind == k) && c.name.eq_ignore_ascii_case(name))
        .collect();
    match found.as_slice() {
        [one] => Ok(one),
        [] => Err(Error::NotFound(format!(
            "no conversation `{target}`; try `outpost chat channels`"
        ))),
        many => Err(Error::NotFound(format!(
            "`{target}` is ambiguous: {}",
            many.iter()
                .map(|c| format!("{} ({})", label(c), c.id))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

fn body(text: Option<String>) -> Result<String> {
    let text = match text.as_deref() {
        Some("-") | None if !std::io::stdin().is_terminal() => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s)?;
            s
        }
        Some(t) => t.to_owned(),
        None => {
            return Err(Error::Config(
                "give the message as an argument, or pipe it on stdin".into(),
            ));
        }
    };
    Ok(text.trim_end_matches('\n').to_owned())
}

fn user_name<'a>(snap: &'a Snapshot, id: &'a str) -> &'a str {
    snap.users.get(id).map(|u| u.name.as_str()).unwrap_or(id)
}

fn print_messages(snap: &Snapshot, msgs: &[Message]) {
    for m in msgs {
        let replies = if m.reply_count > 0 {
            format!("  ↳ {} replies", m.reply_count)
        } else {
            String::new()
        };
        println!(
            "{}  {}  [{}]{replies}",
            local_time(m.at),
            user_name(snap, &m.author_id),
            m.id
        );
        for line in clean(&m.text).lines() {
            println!("    {line}");
        }
        for a in &m.attachments {
            println!("    📎 {} ({} bytes)", clean(&a.name), a.size);
        }
    }
}

pub async fn chat(cmd: ChatCmd, demo: bool, profile: Option<&str>, json: bool) -> Result<()> {
    let mut src = Source::open(demo, profile).await?;
    match cmd {
        ChatCmd::Threads => {
            let threads = src
                .exec(Command::LoadThreads)
                .await?
                .into_iter()
                .find_map(|e| match e {
                    Event::ThreadsLoaded(t) => Some(t),
                    _ => None,
                });
            let threads = threads.unwrap_or_default();
            if json {
                print_json(&to_json(&threads));
            } else {
                for t in &threads {
                    let new = match (t.unread, t.mention) {
                        (0, _) => "        ".to_owned(),
                        (n, true) => format!("{n:>2} new @ "),
                        (n, false) => format!("{n:>2} new   "),
                    };
                    let text: String = clean(&t.root.text).chars().take(60).collect();
                    println!(
                        "{new}#{:<16} {:>3} replies  {text}  [{}]",
                        t.channel_name, t.replies, t.root.id
                    );
                }
            }
        }
        ChatCmd::Jira {
            message_id,
            action,
            title,
        } => {
            let action = match (action.as_str(), title) {
                ("draft", _) => DraftAction::Create,
                ("accept", title) => DraftAction::Accept { title },
                ("reject", _) => DraftAction::Reject,
                ("refresh", _) => DraftAction::Refresh,
                ("title", Some(title)) => DraftAction::Retitle { title },
                ("title", None) => return Err(Error::Config("title needs --title".into())),
                (other, _) => {
                    return Err(Error::Config(format!(
                        "unknown action `{other}` (draft, accept, reject, refresh, title)"
                    )));
                }
            };
            let m = src
                .exec(Command::TicketDraft { message_id, action })
                .await?
                .into_iter()
                .find_map(|e| match e {
                    Event::MessageUpdated(m) => Some(m),
                    _ => None,
                });
            let d = m.and_then(|m| m.ticket_draft);
            if json {
                print_json(&to_json(&d));
            } else if let Some(d) = d {
                println!(
                    "{} · {}{}",
                    d.status,
                    d.title.unwrap_or_default(),
                    d.jira_key.map(|k| format!(" · {k}")).unwrap_or_default()
                );
            }
        }
        ChatCmd::Follow { message_id } => {
            src.exec(Command::FollowThread {
                thread_id: message_id,
                follow: true,
            })
            .await?;
            println!("following");
        }
        ChatCmd::Unfollow { message_id } => {
            src.exec(Command::FollowThread {
                thread_id: message_id,
                follow: false,
            })
            .await?;
            println!("stopped following");
        }
        ChatCmd::Channels { unread } => {
            let list: Vec<&Channel> = src
                .snap()
                .channels
                .iter()
                .filter(|c| !unread || c.unread > 0)
                .collect();
            if json {
                print_json(&to_json(&list));
            } else {
                for c in list {
                    let count = if c.unread > 0 {
                        format!("{} unread", c.unread)
                    } else {
                        String::new()
                    };
                    println!("{:<28} {:<12} {}", label(c), count, c.id);
                }
            }
        }
        ChatCmd::Read {
            target,
            limit,
            thread,
        } => {
            let channel = resolve_channel(src.snap(), &target)?.clone();
            let mut msgs = src.messages(&channel.id, thread.as_deref()).await?;
            let skip = msgs.len().saturating_sub(limit);
            msgs.drain(..skip);
            if json {
                print_json(&to_json(&msgs));
            } else {
                print_messages(src.snap(), &msgs);
            }
        }
        ChatCmd::Send {
            target,
            text,
            thread,
            files,
        } => {
            let channel = resolve_channel(src.snap(), &target)?.clone();
            let text = body(text)?;
            if text.is_empty() && files.is_empty() {
                return Err(Error::Config("nothing to send".into()));
            }
            let events = src
                .exec(Command::Send {
                    channel_id: channel.id.clone(),
                    text,
                    thread_root: thread,
                    files,
                })
                .await?;
            let sent = events.into_iter().find_map(|e| match e {
                Event::MessageCreated(m) => Some(m),
                _ => None,
            });
            match (json, sent) {
                (true, Some(m)) => print_json(&to_json(&m)),
                (false, Some(m)) => eprintln!("sent to {} [{}]", label(&channel), m.id),
                (_, None) => {
                    return Err(Error::Server(
                        "the server did not confirm the message".into(),
                    ));
                }
            }
        }
        ChatCmd::React {
            target,
            message_id,
            emoji,
            remove,
        } => {
            let channel = resolve_channel(src.snap(), &target)?.clone();
            let m = src.message(&channel.id, &message_id).await?;
            let emoji = crate::tui::shortcode(&emoji);
            let mine = m.reactions.iter().any(|r| r.emoji == emoji && r.mine);
            let updated = if mine == !remove {
                m
            } else {
                last_message(
                    src.exec(Command::React {
                        channel_id: channel.id,
                        message_id,
                        emoji,
                    })
                    .await?,
                )
                .unwrap_or(m)
            };
            report(json, &updated, "reactions updated");
        }
        ChatCmd::Edit {
            target,
            message_id,
            text,
        } => {
            let channel = resolve_channel(src.snap(), &target)?.clone();
            let m = src.message(&channel.id, &message_id).await?;
            if m.author_id != src.snap().me {
                return Err(Error::Config("you can only edit your own messages".into()));
            }
            let text = body(text)?;
            if text.trim().is_empty() {
                return Err(Error::Config(
                    "the new text is empty; use `chat delete` to remove a message".into(),
                ));
            }
            let updated = last_message(
                src.exec(Command::Edit {
                    channel_id: channel.id,
                    message_id,
                    text,
                })
                .await?,
            )
            .unwrap_or(m);
            report(json, &updated, "edited");
        }
        ChatCmd::Delete {
            target,
            message_id,
            yes,
        } => {
            let channel = resolve_channel(src.snap(), &target)?.clone();
            let m = src.message(&channel.id, &message_id).await?;
            if m.author_id != src.snap().me {
                return Err(Error::Config(
                    "you can only delete your own messages".into(),
                ));
            }
            if !yes
                && !confirm(&format!(
                    "Delete \"{}\"?",
                    clean(&m.text).lines().next().unwrap_or("")
                ))?
            {
                return Err(Error::Config("not deleted".into()));
            }
            src.exec(Command::Delete {
                channel_id: channel.id,
                message_id: message_id.clone(),
            })
            .await?;
            if json {
                print_json(&json!({ "id": message_id, "deleted": true }));
            } else {
                eprintln!("deleted {message_id}");
            }
        }
        ChatCmd::Notify { target, level } => {
            use outpost_core::model::NotifyLevel;
            let channel = resolve_channel(src.snap(), &target)?.clone();
            let level = match level.as_str() {
                "all" => Some(NotifyLevel::All),
                "mentions" => Some(NotifyLevel::Mentions),
                "mute" | "muted" | "off" => None,
                other => {
                    return Err(Error::Config(format!(
                        "`{other}`: use all, mentions or mute"
                    )));
                }
            };
            src.exec(Command::SetChannelNotify {
                channel_id: channel.id.clone(),
                level,
            })
            .await?;
            let what = match level {
                None => "muted".to_owned(),
                Some(NotifyLevel::All) => "notifies for every message".to_owned(),
                Some(NotifyLevel::Mentions) => {
                    "notifies for @mentions and direct messages".to_owned()
                }
            };
            if json {
                print_json(&json!({ "id": channel.id, "muted": level.is_none(), "level": level }));
            } else {
                eprintln!("{} {what}", channel.name);
            }
        }
        ChatCmd::Remind {
            target,
            message_id,
            when,
        } => {
            let channel = resolve_channel(src.snap(), &target)?.clone();
            let m = src.message(&channel.id, &message_id).await?;
            let at = match when.as_str() {
                "done" | "off" | "clear" => None,
                w => Some(outpost_core::model::parse_when(w, now()).ok_or_else(|| {
                    Error::Config(format!("`{w}`: use 30m, 2h, 1d, tomorrow, 14:30 or done"))
                })?),
            };
            let updated = last_message(
                src.exec(Command::Remind {
                    channel_id: channel.id,
                    message_id,
                    at,
                })
                .await?,
            )
            .unwrap_or(m);
            let what = match &updated.reminder {
                Some(r) => format!("reminder at {}", iso(r.at)),
                None => "reminder cleared".into(),
            };
            report(json, &updated, &what);
        }
        ChatCmd::Pin {
            target,
            message_id,
            remove,
        } => {
            let channel = resolve_channel(src.snap(), &target)?.clone();
            let m = src.message(&channel.id, &message_id).await?;
            let updated = if m.pinned == !remove {
                m
            } else {
                last_message(
                    src.exec(Command::Pin {
                        channel_id: channel.id,
                        message_id,
                        pinned: !remove,
                    })
                    .await?,
                )
                .unwrap_or(m)
            };
            report(
                json,
                &updated,
                if updated.pinned { "pinned" } else { "unpinned" },
            );
        }
    }
    Ok(())
}

fn last_message(events: Vec<Event>) -> Option<Message> {
    events.into_iter().rev().find_map(|e| match e {
        Event::MessageUpdated(m) | Event::MessageCreated(m) => Some(m),
        _ => None,
    })
}

fn report(json: bool, m: &Message, what: &str) {
    if json {
        print_json(&to_json(m));
    } else {
        eprintln!("{what} [{}]", m.id);
    }
}

/// y/N on the terminal; refuses to guess when there is no terminal.
fn confirm(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        return Err(Error::Config(
            "refusing to delete without a terminal to confirm; pass --yes".into(),
        ));
    }
    eprint!("{question} [y/N] ");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line.trim().eq_ignore_ascii_case("y"))
}

/// `outpost status` shows your availability; `outpost status set <state>` changes it.
pub async fn status(
    set: Option<String>,
    demo: bool,
    profile: Option<&str>,
    json: bool,
) -> Result<()> {
    let mut src = Source::open(demo, profile).await?;
    let me = src.snap().me.clone();
    let mut presence = src
        .snap()
        .users
        .get(&me)
        .map(|u| u.presence)
        .unwrap_or(Presence::Offline);
    if let Some(state) = set {
        let wanted = match state.as_str() {
            "online" => Presence::Online,
            "away" => Presence::Away,
            "dnd" => Presence::Dnd,
            "invisible" | "offline" => Presence::Offline,
            other => {
                return Err(Error::Config(format!(
                    "unknown status `{other}` (online, away, dnd, invisible)"
                )));
            }
        };
        for e in src.exec(Command::SetPresence(wanted)).await? {
            if let Event::PresenceChanged { presence: p, .. } = e {
                presence = p;
            }
        }
    }
    let name = match presence {
        Presence::Online => "online",
        Presence::Away => "away",
        Presence::Dnd => "dnd",
        Presence::Offline => "invisible",
    };
    if json {
        print_json(&json!({ "user_id": me, "status": name }));
    } else {
        println!("{name}  ({})", user_name(src.snap(), &me));
    }
    Ok(())
}

/// `outpost status custom …` / `clear-custom`.
pub async fn custom_status(
    set: Option<(String, Option<String>, String)>,
    demo: bool,
    profile: Option<&str>,
    json: bool,
) -> Result<()> {
    if let Some((_, _, when)) = &set
        && !["never", "30m", "1h", "2h", "today", "week"].contains(&when.as_str())
    {
        return Err(Error::Config(format!(
            "--for `{when}`: use 30m, 1h, 2h, today, week or never"
        )));
    }
    let mut src = Source::open(demo, profile).await?;
    let cmd = match set {
        Some((emoji, text, clear_after)) => Command::SetCustomStatus {
            emoji,
            text,
            clear_after,
        },
        None => Command::ClearCustomStatus,
    };
    let status = src.exec(cmd).await?.into_iter().find_map(|e| match e {
        Event::StatusChanged { status, .. } => Some(status),
        _ => None,
    });
    let status = status.flatten();
    if json {
        print_json(&json!({ "custom_status": status }));
    } else {
        println!(
            "{}",
            status
                .map(|s| s.line())
                .unwrap_or_else(|| "no custom status".into())
        );
    }
    Ok(())
}

/// `outpost watch`: live events as NDJSON on stdout until interrupted
/// (ADR-0013). Hooks from config run for the same events.
pub async fn watch(types: Vec<String>, demo: bool, profile: Option<&str>) -> Result<()> {
    use tokio::sync::mpsc;
    let config = outpost_core::config::load()?;
    let hooks = crate::events::Hooks::new(crate::events::load_hooks(&config.hooks)?);
    if let Some(bad) = types
        .iter()
        .find(|t| !crate::events::KINDS.contains(&t.as_str()))
    {
        return Err(Error::Config(format!(
            "unknown event type `{bad}`; known: {}",
            crate::events::KINDS.join(", ")
        )));
    }
    let (cmd_tx, cmd_rx) = mpsc::channel::<Command>(8);
    let (ev_tx, mut ev_rx) = mpsc::channel::<Event>(256);
    let (err_tx, mut err_rx) = mpsc::channel::<String>(8);
    let mut snap = match Source::open(demo, profile).await? {
        Source::Demo(s) => {
            tokio::spawn(outpost_core::demo::run(s.clone(), cmd_rx, ev_tx));
            s
        }
        Source::Live(l) => {
            let s = l.snapshot().clone();
            // `watch` sends nothing, so it needs no outbox.
            tokio::spawn(l.run(cmd_rx, ev_tx, err_tx, None));
            s
        }
    };
    eprintln!(
        "watching {} event types; ctrl-c stops",
        if types.is_empty() {
            "all".to_owned()
        } else {
            types.join(", ")
        }
    );
    let _keep_backend_alive = cmd_tx;
    loop {
        tokio::select! {
            Some(e) = ev_rx.recv() => {
                let kinds = crate::events::kinds(&e, &snap);
                if let Some(v) = crate::events::envelope(&e, &kinds) {
                    if types.is_empty() || kinds.iter().any(|k| types.iter().any(|t| t == k)) {
                        use std::io::Write;
                        let mut out = std::io::stdout().lock();
                        // A closed pipe (`| head`) ends the watch quietly.
                        if writeln!(out, "{v}").and_then(|_| out.flush()).is_err() {
                            return Ok(());
                        }
                    }
                    hooks.fire(&kinds, &v);
                }
                apply_to_snapshot(&mut snap, e);
            }
            Some(msg) = err_rx.recv() => eprintln!("{msg}"),
            _ = tokio::signal::ctrl_c() => return Ok(()),
        }
    }
}

/// Keeps the "before" state the classifier needs up to date.
fn apply_to_snapshot(snap: &mut Snapshot, e: Event) {
    match e {
        Event::MessageCreated(m) => snap
            .messages
            .entry(m.channel_id.clone())
            .or_default()
            .push(m),
        Event::TicketUpdated(t) => match snap.tickets.iter_mut().find(|x| x.id == t.id) {
            Some(slot) => *slot = t,
            None => snap.tickets.push(t),
        },
        Event::ChannelsUpdated(c) => snap.channels = c,
        Event::Resynced(s) => *snap = s,
        _ => {}
    }
}

/// `outpost unread`: what is waiting. `--cache` reads the cache the TUI keeps
/// (no sign-in, no network; for status bars); `--format` prints one line.
pub async fn unread(
    demo: bool,
    profile: Option<&str>,
    json: bool,
    cached: bool,
    format: Option<String>,
) -> Result<()> {
    let (src, age) = if cached && !demo {
        let resolved = outpost_core::config::load()?.resolve(profile)?;
        let cache = outpost_core::cache::Cache::open(&outpost_core::cache::Cache::path_for(
            &resolved.name,
        ))?;
        let snap = cache
            .load_snapshot()?
            .ok_or_else(|| Error::NotFound("nothing cached yet; run outpost once".into()))?;
        let age = cache.synced_at()?.map(|t| now() - t);
        (Source::Demo(snap), age)
    } else {
        (Source::open(demo, profile).await?, Some(0))
    };
    let snap = src.snap();
    let chats: Vec<&Channel> = snap.channels.iter().filter(|c| c.unread > 0).collect();
    let tickets: Vec<&Ticket> = snap
        .tickets
        .iter()
        .filter(|t| t.unread && t.status != TicketStatus::Closed)
        .collect();
    if let Some(fmt) = format {
        let mentions: u32 = chats.iter().map(|c| c.mentions).sum();
        let chat: u32 = chats.iter().map(|c| c.unread).sum();
        let dms = chats
            .iter()
            .filter(|c| c.kind == ChannelKind::Direct)
            .count();
        let line = fmt
            .replace("{chat}", &chat.to_string())
            .replace("{mentions}", &mentions.to_string())
            .replace("{dms}", &dms.to_string())
            .replace("{desk}", &tickets.len().to_string())
            .replace("{total}", &(chat as usize + tickets.len()).to_string())
            .replace(
                "{age}",
                &age.map(|a| a.to_string()).unwrap_or_else(|| "?".into()),
            );
        println!("{line}");
        return Ok(());
    }
    if json {
        print_json(&json!({
            "age_seconds": age,
            "chat": to_json(&chats),
            "desk": to_json(&tickets.iter().map(|t| json!({"id": t.id, "subject": t.subject, "customer": t.customer})).collect::<Vec<_>>()),
            "total": chats.iter().map(|c| c.unread as usize).sum::<usize>() + tickets.len(),
        }));
        return Ok(());
    }
    if chats.is_empty() && tickets.is_empty() {
        println!("Nothing unread.");
    }
    for c in chats {
        let mention = if c.mentions > 0 {
            format!(" ({} mentions)", c.mentions)
        } else {
            String::new()
        };
        println!("{:<28} {}{mention}", label(c), c.unread);
    }
    for t in tickets {
        println!(
            "desk: {}  {}  [{}]",
            clean(&t.customer),
            clean(&t.subject),
            t.id
        );
    }
    Ok(())
}

fn status_name(s: TicketStatus) -> &'static str {
    match s {
        TicketStatus::Open => "open",
        TicketStatus::Snoozed => "snoozed",
        TicketStatus::Closed => "closed",
    }
}

fn parse_status(s: &str) -> Result<TicketStatus> {
    match s {
        "open" => Ok(TicketStatus::Open),
        "snoozed" => Ok(TicketStatus::Snoozed),
        "closed" => Ok(TicketStatus::Closed),
        other => Err(Error::Config(format!(
            "unknown status `{other}` (open, snoozed, closed)"
        ))),
    }
}

fn waited(since: i64) -> String {
    let s = (now() - since).max(0);
    match s {
        0..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h {}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d", s / 86_400),
    }
}

/// The customer of a conversation, for commands that act on them.
async fn customer_of(src: &mut Source, ticket_id: &str) -> Result<Option<Customer>> {
    Ok(src
        .exec(Command::LoadCustomer {
            ticket_id: ticket_id.to_owned(),
        })
        .await?
        .into_iter()
        .find_map(|e| match e {
            Event::CustomerLoaded { customer, .. } => customer,
            _ => None,
        }))
}

/// `desk block` / `desk unblock`: the customer of a conversation.
async fn set_blocked(src: &mut Source, id: &str, blocked: bool, json: bool) -> Result<()> {
    let contact = customer_of(src, id)
        .await?
        .ok_or_else(|| Error::NotFound(format!("Inbox has no contact for `{id}`")))?;
    src.exec(Command::SetCustomerBlocked {
        ticket_id: id.to_owned(),
        contact_id: contact.id.clone(),
        blocked,
    })
    .await?;
    if json {
        print_json(&json!({ "contact_id": contact.id, "blocked": blocked }));
    } else {
        println!(
            "{} {}",
            contact.name,
            if blocked { "blocked" } else { "unblocked" }
        );
    }
    Ok(())
}

/// `desk customer` and `desk customer-note`: the customer, after adding a note when given one.
async fn customer_cmd(src: &mut Source, id: &str, note: Option<String>, json: bool) -> Result<()> {
    let cmd = match note {
        Some(text) => {
            let contact = customer_of(src, id)
                .await?
                .ok_or_else(|| Error::NotFound(format!("Inbox has no contact for `{id}`")))?;
            Command::AddCustomerNote {
                ticket_id: id.to_owned(),
                contact_id: contact.id,
                text,
            }
        }
        None => Command::LoadCustomer {
            ticket_id: id.to_owned(),
        },
    };
    let c = src.exec(cmd).await?.into_iter().find_map(|e| match e {
        Event::CustomerLoaded { customer, .. } => customer,
        _ => None,
    });
    let Some(c) = c else {
        return Err(Error::NotFound(format!("Inbox has no contact for `{id}`")));
    };
    if json {
        print_json(&to_json(&c));
        return Ok(());
    }
    println!(
        "{}{}",
        clean(&c.name),
        if c.blocked { "  (blocked)" } else { "" }
    );
    for v in [&c.email, &c.phone].into_iter().flatten() {
        println!("{v}");
    }
    for (label, value) in &c.attributes {
        println!("{label}: {value}");
    }
    if !c.notes.is_empty() {
        println!();
    }
    for n in &c.notes {
        println!(
            "{} · {}\n  {}",
            user_name(src.snap(), &n.author),
            local_time(n.at),
            clean(&n.text)
        );
    }
    Ok(())
}

pub async fn desk(cmd: DeskCmd, demo: bool, profile: Option<&str>, json: bool) -> Result<()> {
    // Forward and new email go through the public /v1 API (ADR-0019), not the session.
    if let DeskCmd::Forward { .. } | DeskCmd::Send { .. } = cmd {
        if demo {
            return Err(Error::Config("forward and send are not in the demo".into()));
        }
        let resolved = outpost_core::config::load()?.resolve(profile)?;
        use outpost_core::public_api::{self, To};
        let conversation = match cmd {
            DeskCmd::Forward {
                message_id,
                to,
                cc,
                bcc,
                comment,
            } => public_api::forward(&resolved, &message_id, &To { to, cc, bcc }, comment).await?,
            DeskCmd::Send {
                from,
                to,
                cc,
                bcc,
                subject,
                text,
            } => {
                let text = body(text)?;
                public_api::send(&resolved, &from, &To { to, cc, bcc }, &subject, &text).await?
            }
            _ => unreachable!(),
        };
        if json {
            println!("{}", serde_json::json!({ "conversation_id": conversation }));
        } else {
            println!("sent; conversation {conversation}");
        }
        return Ok(());
    }
    let mut src = Source::open(demo, profile).await?;
    let find = |snap: &Snapshot, id: &str| -> Result<Ticket> {
        snap.tickets
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| Error::NotFound(format!("no help desk conversation `{id}`")))
    };
    match cmd {
        DeskCmd::List { status } => {
            let wanted = if status == "all" {
                None
            } else {
                Some(parse_status(&status)?)
            };
            let mut list: Vec<&Ticket> = src
                .snap()
                .tickets
                .iter()
                .filter(|t| wanted.is_none_or(|w| t.status == w))
                .collect();
            list.sort_by_key(|t| t.waiting_since);
            if json {
                print_json(&to_json(&list));
            } else {
                for t in list {
                    let who = t
                        .assignee
                        .as_deref()
                        .map(|a| user_name(src.snap(), a).to_owned())
                        .unwrap_or_else(|| "—".into());
                    let dot = if t.unread { "●" } else { " " };
                    println!(
                        "{dot} {:<8} {:<8} {:<24} {:<40} {:<12} {}",
                        waited(t.waiting_since),
                        status_name(t.status),
                        clean(&t.customer),
                        clean(&t.subject),
                        who,
                        t.id
                    );
                }
            }
        }
        DeskCmd::Customer { id } => customer_cmd(&mut src, &id, None, json).await?,
        DeskCmd::Spam { id, block } => {
            src.exec(Command::MarkSpam {
                ticket_id: id.clone(),
                block,
            })
            .await?;
            if json {
                print_json(&json!({ "spam": id, "blocked": block }));
            } else {
                println!(
                    "{id} moved to Spam{}",
                    if block { "; sender blocked" } else { "" }
                );
            }
        }
        DeskCmd::Block { id } => set_blocked(&mut src, &id, true, json).await?,
        DeskCmd::Unblock { id } => set_blocked(&mut src, &id, false, json).await?,
        DeskCmd::CustomerNote { id, text } => customer_cmd(&mut src, &id, Some(text), json).await?,
        DeskCmd::Read { id } => {
            let mut t = find(src.snap(), &id)?;
            if t.messages.is_empty()
                && let Some(Event::TicketUpdated(full)) = src
                    .exec(Command::LoadTicket {
                        ticket_id: id.clone(),
                    })
                    .await?
                    .into_iter()
                    .next()
            {
                t = full;
            }
            if json {
                print_json(&to_json(&t));
            } else {
                println!(
                    "{} · {} · {} · {}",
                    clean(&t.subject),
                    clean(&t.customer),
                    t.inbox,
                    status_name(t.status)
                );
                for m in &t.messages {
                    let note = if m.note { "  (internal note)" } else { "" };
                    println!("\n{}  {}{note}", local_time(m.at), clean(&m.from));
                    for line in clean(&m.body).lines() {
                        println!("    {line}");
                    }
                }
            }
        }
        DeskCmd::Reply { .. } | DeskCmd::Note { .. } => {
            let (id, text, note, files, all, to, cc, bcc) = match cmd {
                DeskCmd::Reply {
                    id,
                    text,
                    files,
                    all,
                    to,
                    cc,
                    bcc,
                } => (id, text, false, files, all, to, cc, bcc),
                DeskCmd::Note { id, text } => {
                    (id, text, true, vec![], false, vec![], vec![], vec![])
                }
                _ => unreachable!(),
            };
            let ticket = find(src.snap(), &id)?;
            if ticket.channel != outpost_core::model::TicketChannel::Email
                && (all || !to.is_empty() || !cc.is_empty() || !bcc.is_empty())
            {
                return Err(Error::Config(
                    "--all, --to, --cc and --bcc are for email; this conversation is a live chat or SMS".into(),
                ));
            }
            let text = body(text)?;
            if text.trim().is_empty() && files.is_empty() {
                return Err(Error::Config("nothing to send".into()));
            }
            let recipients = if note || (!all && to.is_empty() && cc.is_empty() && bcc.is_empty()) {
                None
            } else {
                // Reply-all needs the last email's recipients: load the conversation first.
                let full = if ticket.messages.is_empty() {
                    match src
                        .exec(Command::LoadTicket {
                            ticket_id: id.clone(),
                        })
                        .await?
                        .into_iter()
                        .last()
                    {
                        Some(Event::TicketUpdated(t)) => t,
                        _ => ticket,
                    }
                } else {
                    ticket
                };
                let mut r = outpost_core::compose::reply_recipients(&full, all);
                if !to.is_empty() {
                    r.to = to;
                }
                r.cc.extend(cc);
                r.bcc.extend(bcc);
                Some(r)
            };
            let ev = src
                .exec(Command::DeskReply {
                    ticket_id: id.clone(),
                    text,
                    note,
                    files,
                    recipients,
                })
                .await?;
            match ev.into_iter().last() {
                Some(Event::TicketUpdated(t)) if json => print_json(&to_json(&t)),
                _ => eprintln!("{} added to {id}", if note { "note" } else { "reply" }),
            }
        }
        DeskCmd::Tag { id, changes } => {
            find(src.snap(), &id)?;
            let (mut add, mut remove) = (Vec::new(), Vec::new());
            for c in changes {
                match c.split_at(c.len().min(1)) {
                    ("+", name) if !name.is_empty() => add.push(name.to_owned()),
                    ("-", name) if !name.is_empty() => remove.push(name.to_owned()),
                    _ => {
                        return Err(Error::Config(format!(
                            "`{c}`: write +name to add or -name to remove"
                        )));
                    }
                }
            }
            let known: Vec<&str> = src.snap().tags.iter().map(|t| t.name.as_str()).collect();
            if let Some(bad) = add
                .iter()
                .chain(&remove)
                .find(|n| !known.iter().any(|k| k.eq_ignore_ascii_case(n)))
            {
                return Err(Error::NotFound(format!(
                    "no tag `{bad}`; known: {}",
                    known.join(", ")
                )));
            }
            match src
                .exec(Command::SetTicketTags {
                    ticket_id: id.clone(),
                    add,
                    remove,
                })
                .await?
                .into_iter()
                .last()
            {
                Some(Event::TicketUpdated(t)) if json => print_json(&to_json(&t)),
                Some(Event::TicketUpdated(t)) => eprintln!(
                    "{} tags: {}",
                    t.id,
                    if t.tags.is_empty() {
                        "none".into()
                    } else {
                        t.tags.join(", ")
                    }
                ),
                _ => eprintln!("updated {id}"),
            }
        }
        DeskCmd::Forward { .. } | DeskCmd::Send { .. } => unreachable!("handled above"),
        DeskCmd::Set {
            ids,
            status,
            snooze,
            assign,
        } => {
            let mut ids = ids;
            let mut seen = std::collections::HashSet::new();
            ids.retain(|id| seen.insert(id.clone()));
            for id in &ids {
                find(src.snap(), id)?;
            }
            if status.is_none() && snooze.is_none() && assign.is_none() {
                return Err(Error::Config(
                    "nothing to change; use --status, --snooze and/or --assign".into(),
                ));
            }
            let until = match &snooze {
                Some(w) => Some(outpost_core::model::parse_when(w, now()).ok_or_else(|| {
                    Error::Config(format!(
                        "--snooze `{w}`: use 30m, 2h, 1d, tomorrow or 14:30"
                    ))
                })?),
                None => None,
            };
            let status = match (status, until) {
                (None, Some(_)) => Some("snoozed".to_owned()),
                (s, _) => s,
            };
            let user_id = assign.map(|who| {
                if who == "me" {
                    src.snap().me.clone()
                } else {
                    who
                }
            });
            if ids.len() > 1 {
                // Several at once: Inbox's bulk actions, one request each.
                let mut notices = Vec::new();
                if let Some(s) = status {
                    let events = src
                        .exec(Command::BulkTicketStatus {
                            ticket_ids: ids.clone(),
                            status: parse_status(&s)?,
                            until,
                        })
                        .await?;
                    notices.extend(events.into_iter().filter_map(|e| match e {
                        Event::Notice(n) => Some(n),
                        _ => None,
                    }));
                }
                if let Some(user_id) = user_id {
                    let events = src
                        .exec(Command::BulkAssign {
                            ticket_ids: ids.clone(),
                            user_id,
                        })
                        .await?;
                    notices.extend(events.into_iter().filter_map(|e| match e {
                        Event::Notice(n) => Some(n),
                        _ => None,
                    }));
                }
                if json {
                    print_json(&json!({ "ids": ids, "results": notices }));
                } else {
                    for n in notices {
                        eprintln!("{n}");
                    }
                }
                return Ok(());
            }
            let id = ids[0].clone();
            let mut last = None;
            if let Some(s) = status {
                let status = parse_status(&s)?;
                last = src
                    .exec(Command::SetTicketStatus {
                        ticket_id: id.clone(),
                        status,
                        until,
                    })
                    .await?
                    .into_iter()
                    .last();
            }
            if let Some(user_id) = user_id {
                last = src
                    .exec(Command::AssignTicket {
                        ticket_id: id.clone(),
                        user_id,
                    })
                    .await?
                    .into_iter()
                    .last()
                    .or(last);
            }
            match last {
                Some(Event::TicketUpdated(t)) if json => print_json(&to_json(&t)),
                Some(Event::TicketUpdated(t)) => eprintln!("{} is {}", t.id, status_name(t.status)),
                _ => eprintln!("updated {id}"),
            }
        }
    }
    Ok(())
}

/// `outpost analytics`: Inbox's help desk reports, as text or JSON.
pub async fn analytics(days: u32, demo: bool, profile: Option<&str>, json: bool) -> Result<()> {
    if !(1..=365).contains(&days) {
        return Err(Error::Config("--days must be between 1 and 365".into()));
    }
    let mut src = Source::open(demo, profile).await?;
    let a = src
        .exec(Command::LoadAnalytics { days })
        .await?
        .into_iter()
        .find_map(|e| match e {
            Event::AnalyticsLoaded(a) => Some(a),
            _ => None,
        })
        .ok_or_else(|| Error::Server("no analytics in the answer".into()))?;
    if json {
        print_json(&serde_json::to_value(&a).map_err(anyhow::Error::from)?);
        return Ok(());
    }
    let d = crate::tui::analytics_duration;
    println!(
        "Help desk, last {} days{}",
        a.days,
        if a.clamped {
            " (shortened by your plan's history limit)"
        } else {
            ""
        }
    );
    println!(
        "  {} new · {} replied · {} closed · {} replies sent",
        a.new, a.replied, a.closed, a.replies
    );
    println!(
        "  median first response {} · next response {} · to resolve {}",
        d(a.median_first_response_ms),
        d(a.median_next_response_ms),
        d(a.median_resolution_ms)
    );
    let spark = |values: Vec<u64>| -> String {
        const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        let max = values.iter().copied().max().unwrap_or(0).max(1) as f64;
        values
            .iter()
            .map(|v| BARS[((*v as f64 / max) * 7.0).round() as usize])
            .collect()
    };
    let per = if a.weekly { "week" } else { "day" };
    println!(
        "\n  new per {per}     {}",
        spark(a.trend.iter().map(|b| b.a).collect())
    );
    println!(
        "  closed per {per}  {}",
        spark(a.trend.iter().map(|b| b.b).collect())
    );
    println!(
        "  reopened        {}",
        spark(a.closed_vs_reopened.iter().map(|b| b.b).collect())
    );
    if !a.teammates.is_empty() {
        println!(
            "\n  {:<20} {:>8} {:>10} {:>8} {:>7} {:>15} {:>11}",
            "Teammate",
            "Assigned",
            "Replied to",
            "Replies",
            "Closed",
            "First response",
            "To resolve"
        );
        for t in &a.teammates {
            println!(
                "  {:<20} {:>8} {:>10} {:>8} {:>7} {:>15} {:>11}",
                t.name.chars().take(20).collect::<String>(),
                t.assigned,
                t.replied_to,
                t.replies,
                t.closed,
                d(t.median_first_response_ms),
                d(t.median_resolution_ms)
            );
        }
    }
    if let Some(ai) = &a.ai {
        println!(
            "\n  AI teammate: {} handled · {} resolved · {} handed to people · {} in progress",
            ai.handled, ai.resolved, ai.handed_over, ai.in_progress
        );
    }
    Ok(())
}

pub async fn search(
    query: String,
    desk: bool,
    demo: bool,
    profile: Option<&str>,
    json: bool,
) -> Result<()> {
    let src = Source::open(demo, profile).await?;
    let found: Vec<Message> = match &src {
        Source::Demo(s) => {
            let q = query.to_lowercase();
            s.messages
                .values()
                .flatten()
                .filter(|m| m.text.to_lowercase().contains(&q))
                .cloned()
                .collect()
        }
        Source::Live(l) => l.search(&query, desk).await?,
    };
    if json {
        print_json(&to_json(&found));
        return Ok(());
    }
    let snap = src.snap();
    for m in &found {
        let place = snap
            .channels
            .iter()
            .find(|c| c.id == m.channel_id)
            .map(label)
            .unwrap_or_else(|| m.channel_id.clone());
        println!(
            "{}  {:<20} {:<12} {}",
            local_time(m.at),
            place,
            user_name(snap, &m.author_id),
            clean(&m.text).replace('\n', " ")
        );
    }
    if found.is_empty() {
        eprintln!("No messages match.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_targets() {
        let snap = demo::snapshot(1_000_000);
        assert_eq!(resolve_channel(&snap, "#backend").unwrap().id, "backend");
        assert_eq!(resolve_channel(&snap, "@anna").unwrap().id, "dm-anna");
        assert_eq!(resolve_channel(&snap, "dm-piotr").unwrap().id, "dm-piotr");
        assert_eq!(
            resolve_channel(&snap, "support-team").unwrap().id,
            "support"
        );
        let err = resolve_channel(&snap, "#nope").unwrap_err();
        assert_eq!(err.exit_code(), 4);
    }

    /// The JSON contract (ADR-0011, docs/json-output.md): these keys may gain
    /// siblings but never disappear or change type within a major version.
    #[test]
    fn json_contract_keys() {
        let snap = demo::snapshot(1_000_000);
        let keys = |v: &Value| -> Vec<String> {
            let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
            k.sort();
            k
        };
        let channel = to_json(&snap.channels[0]);
        for k in ["id", "kind", "mentions", "name", "unread", "agent"] {
            assert!(keys(&channel).contains(&k.to_owned()), "channel lacks {k}");
        }
        assert_eq!(channel["kind"], "channel");
        let message = to_json(
            snap.messages["backend"]
                .iter()
                .find(|m| m.id == "b7")
                .unwrap(),
        );
        for k in [
            "attachments",
            "author_id",
            "at",
            "channel_id",
            "edited",
            "id",
            "pinned",
            "reactions",
            "reply_count",
            "text",
            "thread_root",
        ] {
            assert!(message.get(k).is_some(), "message lacks {k}");
        }
        assert!(message["at"].as_str().unwrap().ends_with('Z'));
        for k in ["id", "mime", "name", "size", "url"] {
            assert!(
                keys(&message["attachments"][0]).contains(&k.to_owned()),
                "attachment lacks {k}"
            );
        }
        let ticket = to_json(&snap.tickets[0]);
        for k in [
            "assignee",
            "customer",
            "id",
            "inbox",
            "messages",
            "status",
            "subject",
            "tags",
            "unread",
            "waiting_since",
        ] {
            assert!(ticket.get(k).is_some(), "ticket lacks {k}");
        }
        assert_eq!(ticket["status"], "open");
        for k in [
            "at", "body", "cc", "from", "id", "note", "outgoing", "tags", "to",
        ] {
            assert!(
                ticket["messages"][0].get(k).is_some(),
                "ticket message lacks {k}"
            );
        }
    }

    /// Every command the TUI can send has a way to do the same from a script
    /// (ADR-0011). A new `Command` variant fails to compile here until it is
    /// mapped to a subcommand or marked as UI-only.
    #[test]
    fn every_command_has_a_cli_path() {
        fn cli_path(c: &Command) -> Option<&'static str> {
            match c {
                Command::Send { .. } => Some("chat send"),
                Command::React { .. } => Some("chat react"),
                Command::Edit { .. } => Some("chat edit"),
                Command::Delete { .. } => Some("chat delete"),
                Command::Pin { .. } => Some("chat pin"),
                Command::Remind { .. } => Some("chat remind"),
                Command::SetChannelNotify { .. } => Some("chat notify"),
                Command::LoadAnalytics { .. } => Some("analytics"),
                Command::LoadCustomer { .. } => Some("desk customer"),
                Command::SetCustomStatus { .. } => Some("status custom"),
                Command::MarkSpam { .. } => Some("desk spam"),
                Command::LoadThreads => Some("chat threads"),
                Command::TicketDraft { .. } => Some("chat jira"),
                Command::FollowThread { .. } => Some("chat follow / chat unfollow"),
                Command::SetCustomerBlocked { .. } => Some("desk block / desk unblock"),
                Command::ClearCustomStatus => Some("status clear-custom"),
                Command::AddCustomerNote { .. } => Some("desk customer-note"),
                Command::SetTicketStatus { .. } | Command::AssignTicket { .. } => Some("desk set"),
                Command::BulkTicketStatus { .. } | Command::BulkAssign { .. } => {
                    Some("desk set ID ID …")
                }
                Command::SetTicketTags { .. } => Some("desk tag"),
                Command::DeskReply { .. } => Some("desk reply / desk note"),
                Command::DeskForward { .. } => Some("desk forward"),
                Command::DeskSend { .. } => Some("desk send"),
                Command::SetPresence(_) => Some("status set"),
                Command::Search { .. } => Some("search"),
                Command::LoadChannel { .. } => Some("chat read"),
                Command::LoadTicket { .. } => Some("desk read"),
                // UI-only by nature: read markers follow what the screen shows, typing follows the keyboard.
                Command::MarkRead { .. } | Command::Typing { .. } => None,
            }
        }
        assert_eq!(
            cli_path(&Command::Search {
                query: String::new()
            }),
            Some("search")
        );
    }

    #[test]
    fn json_timestamps_are_iso() {
        let v = to_json(&json!({"at": 0, "nested": [{"waiting_since": 86_400}], "count": 5}));
        assert_eq!(v["at"], "1970-01-01T00:00:00Z");
        assert_eq!(v["nested"][0]["waiting_since"], "1970-01-02T00:00:00Z");
        assert_eq!(v["count"], 5);
    }
}
