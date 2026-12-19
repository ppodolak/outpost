//! Demo backend (ADR-0014): built-in fake workspace, no account, no network.
//! It speaks the same `Command` / `Event` types as the real backend, so the
//! UI cannot depend on demo shortcuts.

use std::time::Duration;

use tokio::sync::mpsc;

use crate::model::*;

fn user(id: &str, name: &str, presence: Presence) -> (Id, User) {
    (
        id.into(),
        User {
            id: id.into(),
            name: name.into(),
            presence,
            avatar: None,
            status: None,
        },
    )
}

fn channel(id: &str, name: &str, kind: ChannelKind, unread: u32, mentions: u32) -> Channel {
    Channel {
        id: id.into(),
        name: name.into(),
        kind,
        unread,
        mentions,
        agent: false,
        // Demo DMs are named after the person, whose id is the same name.
        peer: (kind == ChannelKind::Direct).then(|| name.into()),
        muted: false,
        notify: None,
    }
}

fn msg(id: &str, channel: &str, author: &str, at: i64, text: &str) -> Message {
    Message {
        id: id.into(),
        channel_id: channel.into(),
        author_id: author.into(),
        at,
        text: text.into(),
        reactions: vec![],
        attachments: vec![],
        reply_count: 0,
        thread_root: None,
        edited: false,
        pinned: false,
        reminder: None,
        system: None,
        link: None,
        blocks: vec![],
        ticket_draft: None,
        rich_html: None,
        mentions_me: false,
    }
}

fn reaction(emoji: &str, count: u32, mine: bool) -> Reaction {
    Reaction {
        emoji: emoji.into(),
        count,
        mine,
    }
}

/// The demo workspace as of `now` (Unix seconds).
pub fn snapshot(now: i64) -> Snapshot {
    let min = 60;
    let day = 24 * 3600;
    let users = [
        user("me", "you", Presence::Online),
        user("anna", "anna", Presence::Online),
        user("piotr", "piotr", Presence::Away),
        user("kasia", "kasia", Presence::Online),
        user("tom", "tom", Presence::Offline),
        user("bot", "deploy-bot", Presence::Online),
    ]
    .into_iter()
    .map(|(id, mut u)| {
        u.status = match id.as_str() {
            "anna" => Some(CustomStatus {
                emoji: "🎧".into(),
                text: Some("Focusing until 15:00".into()),
            }),
            "piotr" => Some(CustomStatus {
                emoji: "🌴".into(),
                text: Some("On holiday".into()),
            }),
            _ => None,
        };
        (id, u)
    })
    .collect();

    let channels = vec![
        channel("backend", "backend", ChannelKind::Channel, 3, 1),
        channel("general", "general", ChannelKind::Channel, 0, 0),
        channel("support", "support-team", ChannelKind::Channel, 2, 0),
        channel("releases", "releases", ChannelKind::Channel, 0, 0),
        Channel {
            agent: true,
            ..channel("milo", "milo", ChannelKind::Channel, 0, 0)
        },
        channel("dm-anna", "anna", ChannelKind::Direct, 1, 1),
        channel("dm-piotr", "piotr", ChannelKind::Direct, 0, 0),
    ];

    let mut backend = vec![
        msg(
            "b1",
            "backend",
            "piotr",
            now - day - 50 * min,
            "Migration for the read-state index is merged.",
        ),
        msg(
            "b2",
            "backend",
            "piotr",
            now - day - 49 * min,
            "It runs in the background, ~20 min on prod.",
        ),
        msg(
            "b3",
            "backend",
            "bot",
            now - 3 * 3600,
            "✅ Deploy `backend@2026.12.09-1` finished on staging.",
        ),
        msg(
            "b4",
            "backend",
            "anna",
            now - 42 * min,
            "deploy to prod done, rollback plan is in the doc",
        ),
        msg(
            "b5",
            "backend",
            "anna",
            now - 41 * min,
            "@you can you check the socket reconnect numbers?",
        ),
        msg(
            "b6",
            "backend",
            "kasia",
            now - 20 * min,
            "Grafana: reconnects dropped from 1.2k/h to 90/h 🎉",
        ),
        msg(
            "b6b",
            "backend",
            "kasia",
            now - 18 * min,
            "The fix in one place, **retry with jitter**:\n```rust\nlet delay = base * 2u32.pow(attempt).min(30);\nsleep(delay + jitter()).await; // spread reconnects\n```\n- before: ~~1.2k/h~~\n- after: `90/h`\n\nDetails in [the runbook](https://wiki.example/runbooks/socket).",
        ),
        msg(
            "b7",
            "backend",
            "piotr",
            now - 6 * min,
            "nice. Attaching the before/after export:",
        ),
    ];
    backend[3].reactions = vec![reaction("👍", 2, true), reaction("🚀", 1, false)];
    backend[3].reply_count = 2;
    backend[5].reactions = vec![reaction("🎉", 3, false)];
    backend[7].attachments = vec![
        Attachment {
            id: "a1".into(),
            name: "reconnects-before-after.png".into(),
            size: 245_000,
            mime: "image/png".into(),
            url: None,
        },
        Attachment {
            id: "a2".into(),
            name: "grafana-export.csv".into(),
            size: 18_400,
            mime: "text/csv".into(),
            url: None,
        },
    ];
    backend[6].link = Some(LinkPreview {
        url: "https://wiki.example/runbooks/socket".into(),
        title: Some("Socket reconnects: runbook".into()),
        description: Some("What to check when clients reconnect in waves, and how backoff with jitter spreads them out.".into()),
        site: Some("Team wiki".into()),
    });
    // An integration's message (incoming webhook template), with its colours.
    let mut alert = msg(
        "b3w",
        "backend",
        "bot",
        now - 2 * 3600,
        "Grafana alert: API latency FIRING",
    );
    alert.rich_html = Some(
        r#"<p><strong>Grafana</strong> · <span style="color:#e11d48"><strong>FIRING</strong></span> API latency p95</p><p><span style="color:#64748b">value</span> <strong>1.8 s</strong> <span style="color:#64748b">threshold</span> 1 s</p><p><span style="color:#16a34a">✔ resolved 14:05</span></p>"#.into(),
    );
    backend.push(alert);
    // A Jira ticket drafted from a message, waiting for review.
    if let Some(b) = backend.iter_mut().find(|m| m.id == "b5") {
        b.ticket_draft = Some(TicketDraft {
            status: "Pending".into(),
            title: Some("Check socket reconnect numbers after the deploy".into()),
            issue_type: Some("Task".into()),
            priority: Some("Medium".into()),
            labels: vec!["backend".into()],
            jira_key: None,
            jira_url: None,
            failed_reason: None,
        });
    }
    // Events read as one quiet line.
    let mut joined = msg("b5j", "backend", "kasia", now - 30 * min, "");
    joined.system = Some(SystemNote {
        text: "joined the channel".into(),
        people: vec![],
        actor: true,
    });
    backend.push(joined);
    // In time order, whatever was added where.
    backend.sort_by_key(|m| m.at);
    let mut r1 = msg("b4r1", "backend", "piotr", now - 40 * min, "which doc?");
    r1.thread_root = Some("b4".into());
    let mut r2 = msg(
        "b4r2",
        "backend",
        "anna",
        now - 39 * min,
        "Runbooks → Backend → Rollback, pinned in #releases",
    );
    r2.thread_root = Some("b4".into());
    backend.extend([r1, r2]);

    let mut messages: std::collections::BTreeMap<Id, Vec<Message>> = [
        ("backend".to_owned(), backend),
        (
            "general".to_owned(),
            vec![
                msg(
                    "g1",
                    "general",
                    "tom",
                    now - 2 * day,
                    "Office closed on Friday, see the calendar.",
                ),
                msg(
                    "g2",
                    "general",
                    "kasia",
                    now - 2 * day + 5 * min,
                    "🎄 party photos in the shared drive",
                ),
            ],
        ),
        (
            "support".to_owned(),
            vec![
                msg(
                    "s1",
                    "support",
                    "kasia",
                    now - 70 * min,
                    "Queue is growing, two VAT invoice tickets since 9:00.",
                ),
                msg(
                    "s2",
                    "support",
                    "kasia",
                    now - 68 * min,
                    "Can someone from billing take them?",
                ),
            ],
        ),
        (
            "releases".to_owned(),
            vec![msg(
                "r1",
                "releases",
                "bot",
                now - 3 * day,
                "📌 Rollback runbook: Runbooks → Backend → Rollback",
            )],
        ),
        (
            "dm-anna".to_owned(),
            vec![
                msg(
                    "d1",
                    "dm-anna",
                    "me",
                    now - 3 * 3600,
                    "thanks for the review!",
                ),
                msg(
                    "d2",
                    "dm-anna",
                    "anna",
                    now - 15 * min,
                    "got 5 min for a call about the socket numbers?",
                ),
                {
                    let mut call = msg("d3", "dm-anna", "anna", now - 9 * min, "");
                    call.system = Some(SystemNote {
                        text: "📞 call · 4 min".into(),
                        people: vec![],
                        actor: true,
                    });
                    call
                },
            ],
        ),
        (
            "dm-piotr".to_owned(),
            vec![msg("p1", "dm-piotr", "piotr", now - day, "lunch tomorrow?")],
        ),
    ]
    .into_iter()
    .collect();
    if let Some(m) = messages
        .get_mut("general")
        .and_then(|l| l.iter_mut().find(|m| m.id == "g2"))
    {
        m.attachments = vec![Attachment {
            id: "a3".into(),
            name: "party.gif".into(),
            size: 52_000,
            mime: "image/gif".into(),
            url: None,
        }];
    }

    let ticket = |id: &str,
                  customer: &str,
                  subject: &str,
                  waiting: i64,
                  assignee: Option<&str>,
                  tags: &[&str],
                  unread: bool,
                  body: &str| Ticket {
        id: id.into(),
        inbox: "support@".into(),
        customer: customer.into(),
        subject: subject.into(),
        status: TicketStatus::Open,
        waiting_since: now - waiting,
        assignee: assignee.map(Into::into),
        tags: tags.iter().map(|t| (*t).into()).collect(),
        unread,
        messages: vec![TicketMessage {
            from: customer.into(),
            at: now - waiting,
            body: body.into(),
            note: false,
            ..Default::default()
        }],
        channel: TicketChannel::Email,
    };
    let mut tickets = vec![
        ticket(
            "t1",
            "jan@acme.io",
            "Invoice shows wrong VAT rate",
            134 * min,
            None,
            &["billing"],
            true,
            "Hi,\n\nour December invoice uses 23% VAT but we are registered in Germany.\nCan you reissue it with reverse charge?\n\nJan",
        ),
        ticket(
            "t2",
            "ola@shop.pl",
            "Can't log in after password reset",
            47 * min,
            Some("me"),
            &["auth"],
            true,
            "The reset link works but then I land on the login page again.\nTried Chrome and Firefox.",
        ),
        ticket(
            "t3",
            "tom@corp.com",
            "Refund request for duplicate charge",
            12 * min,
            Some("anna"),
            &["billing"],
            false,
            "We were charged twice on Dec 1. Please refund one of the payments.",
        ),
        ticket(
            "t4",
            "eve@mail.com",
            "Thanks for the quick fix!",
            3 * min,
            None,
            &[],
            false,
            "Just wanted to say the export works now. Thanks!",
        ),
    ];
    // A visitor on the website's live chat: replies go back to the chat, not by email.
    let mut chat = ticket(
        "t5",
        "Visitor 4821",
        "Do you ship to Norway?",
        5 * min,
        None,
        &[],
        true,
        "Hi! Do you ship to Norway, and how long does it take?",
    );
    chat.channel = TicketChannel::LiveChat;
    chat.inbox = "website chat".into();
    tickets.push(chat);
    tickets[1].messages.push(TicketMessage {
        from: "you".into(),
        at: now - 30 * min,
        body: "Checked the logs: session cookie is rejected, likely clock skew. Asking backend."
            .into(),
        note: true,
        ..Default::default()
    });

    let activity = vec![
        Activity {
            kind: ActivityKind::Direct,
            at: now - 15 * min,
            actor: "anna".into(),
            summary: "got 5 min for a call about the socket numbers?".into(),
            target: Target::Message {
                channel_id: "dm-anna".into(),
                message_id: "d2".into(),
            },
            read: false,
        },
        Activity {
            kind: ActivityKind::Mention,
            at: now - 41 * min,
            actor: "anna".into(),
            summary: "@you can you check the socket reconnect numbers?".into(),
            target: Target::Message {
                channel_id: "backend".into(),
                message_id: "b5".into(),
            },
            read: false,
        },
        Activity {
            kind: ActivityKind::Assigned,
            at: now - 47 * min,
            actor: "kasia".into(),
            summary: "Can't log in after password reset".into(),
            target: Target::Ticket("t2".into()),
            read: false,
        },
        Activity {
            kind: ActivityKind::ThreadReply,
            at: now - 39 * min,
            actor: "anna".into(),
            summary: "Runbooks → Backend → Rollback, pinned in #releases".into(),
            target: Target::Message {
                channel_id: "backend".into(),
                message_id: "b4r2".into(),
            },
            read: true,
        },
    ];

    let tags = ["billing", "auth", "vip", "bug", "refund"]
        .iter()
        .map(|t| Tag {
            id: format!("tag-{t}"),
            name: (*t).into(),
        })
        .collect();
    Snapshot {
        me: "me".into(),
        users,
        channels,
        messages,
        tickets,
        activity,
        tags,
        custom_emoji: vec!["partyparrot".into()],
        notify: NotifySettings::default(),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

const SCRIPT: [(&str, &str, &str); 4] = [
    (
        "backend",
        "anna",
        "staging is green again, merging the reconnect fix",
    ),
    ("backend", "kasia", "📈 p95 socket handshake is 180 ms now"),
    (
        "support",
        "kasia",
        "VAT tickets: billing says reverse charge is fine, reply template in the doc",
    ),
    ("dm-anna", "anna", "ping me when you're back 🙂"),
];

/// Runs the demo backend until the UI drops its command sender.
pub async fn run(
    mut state: Snapshot,
    mut commands: mpsc::Receiver<Command>,
    events: mpsc::Sender<Event>,
) {
    let mut next_id = 0u64;
    let mut id = move || {
        next_id += 1;
        format!("demo-{next_id}")
    };
    let mut script = SCRIPT.iter().cycle();
    let mut tick = tokio::time::interval(Duration::from_secs(25));
    tick.tick().await;
    loop {
        tokio::select! {
            cmd = commands.recv() => {
                let Some(cmd) = cmd else { return };
                let asked_agent = match &cmd {
                    Command::Send { channel_id, text, .. } if state.channels.iter().any(|c| &c.id == channel_id && c.agent) => {
                        Some((channel_id.clone(), text.clone()))
                    }
                    _ => None,
                };
                for e in apply(&mut state, cmd, &mut id) {
                    if events.send(e).await.is_err() { return; }
                }
                // The demo AI teammate types for a moment, then answers in its channel.
                if let Some((channel, question)) = asked_agent {
                    let _ = events.send(Event::Typing { channel_id: channel.clone(), thread_root: None, user_id: "bot".into() }).await;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    let answer = format!(
                        "Here is what I found about **{}**:\n- the rollback runbook is pinned in #releases\n- reconnects dropped to `90/h` after the fix\n\n_(demo answer: in a real workspace your AI teammate replies here)_",
                        question.chars().take(60).collect::<String>()
                    );
                    let mut m = msg(&id(), &channel, "bot", now(), &answer);
                    // AI teammates add visuals; the demo shows figures and a chart.
                    m.blocks = vec![
                        UiBlock {
                            kind: "kpis".into(),
                            spec: r#"{"items":[{"label":"Reconnects","value":90,"unit":"/h","deltaPercent":-92.5},{"label":"Error rate","value":0.4,"unit":"%","deltaPercent":-61}]}"#.into(),
                        },
                        UiBlock {
                            kind: "chart".into(),
                            spec: r#"{"type":"line","title":"Reconnects this week","unit":"/h","labels":["Mon","Sun"],"series":[{"name":"prod","values":[1200,1150,980,640,210,95,90]}]}"#.into(),
                        },
                    ];
                    state.messages.entry(channel).or_default().push(m.clone());
                    if events.send(Event::MessageCreated(m)).await.is_err() { return; }
                }
            }
            _ = tick.tick() => {
                let (channel, author, text) = script.next().expect("cycle");
                let _ = events.send(Event::Typing { channel_id: (*channel).into(), thread_root: None, user_id: (*author).into() }).await;
                tokio::time::sleep(Duration::from_secs(3)).await;
                let m = msg(&id(), channel, author, now(), text);
                state.messages.entry(m.channel_id.clone()).or_default().push(m.clone());
                if events.send(Event::MessageCreated(m)).await.is_err() { return; }
            }
        }
    }
}

/// The demo's customer behind a ticket: details made up from its address.
pub fn sample_customer(state: &Snapshot, ticket_id: &str) -> Option<Customer> {
    let t = state.tickets.iter().find(|t| t.id == ticket_id)?;
    let email = t.customer.contains('@').then(|| t.customer.clone());
    let name = email
        .as_deref()
        .and_then(|e| e.split('@').next())
        .map(|n| {
            let mut c = n.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        })
        .unwrap_or_else(|| t.customer.clone());
    Some(Customer {
        id: format!("contact-{ticket_id}"),
        name,
        email,
        phone: None,
        blocked: false,
        attributes: vec![
            ("Plan".into(), "Pro, yearly".into()),
            ("Country".into(), "Germany".into()),
            ("Customer since".into(), "2023-04".into()),
        ],
        notes: vec![CustomerNote {
            author: "anna".into(),
            at: now() - 6 * 86_400,
            text: "Reseller for two agencies; billing questions go to their finance team.".into(),
        }],
    })
}

/// Applies one command to the demo state and returns the events a server would push.
pub fn apply(state: &mut Snapshot, cmd: Command, id: &mut impl FnMut() -> String) -> Vec<Event> {
    match cmd {
        Command::Send {
            channel_id,
            text,
            thread_root,
            files,
        } => {
            let mut m = msg(&id(), &channel_id, &state.me, now(), &text);
            m.thread_root = thread_root.clone();
            // Demo uploads point at the local file; the media layer reads it from there.
            m.attachments = files
                .iter()
                .map(|path| {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    Attachment {
                        id: format!("file:{}", path.display()),
                        size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
                        mime: mime_for(&name).into(),
                        url: None,
                        name,
                    }
                })
                .collect();
            let list = state.messages.entry(channel_id).or_default();
            let mut out = vec![];
            if let Some(root) = thread_root.and_then(|r| list.iter_mut().find(|x| x.id == r)) {
                root.reply_count += 1;
                out.push(Event::MessageUpdated(root.clone()));
            }
            list.push(m.clone());
            out.insert(0, Event::MessageCreated(m));
            out
        }
        Command::React {
            channel_id,
            message_id,
            emoji,
        } => {
            let Some(m) = state
                .messages
                .get_mut(&channel_id)
                .and_then(|l| l.iter_mut().find(|m| m.id == message_id))
            else {
                return vec![];
            };
            match m.reactions.iter_mut().position(|r| r.emoji == emoji) {
                Some(i) if m.reactions[i].mine => {
                    m.reactions[i].count -= 1;
                    m.reactions[i].mine = false;
                    if m.reactions[i].count == 0 {
                        m.reactions.remove(i);
                    }
                }
                Some(i) => {
                    m.reactions[i].count += 1;
                    m.reactions[i].mine = true;
                }
                None => m.reactions.push(reaction(&emoji, 1, true)),
            }
            vec![Event::MessageUpdated(m.clone())]
        }
        Command::SetTicketStatus {
            ticket_id, status, ..
        } => update_ticket(state, &ticket_id, |t| t.status = status),
        Command::BulkTicketStatus {
            ticket_ids, status, ..
        } => {
            let mut out: Vec<Event> = ticket_ids
                .iter()
                .flat_map(|id| update_ticket(state, id, |t| t.status = status))
                .collect();
            out.push(Event::Notice(format!("{} updated", ticket_ids.len())));
            out
        }
        Command::BulkAssign {
            ticket_ids,
            user_id,
        } => {
            let mut out: Vec<Event> = ticket_ids
                .iter()
                .flat_map(|id| update_ticket(state, id, |t| t.assignee = Some(user_id.clone())))
                .collect();
            out.push(Event::Notice(format!("{} assigned", ticket_ids.len())));
            out
        }
        Command::AssignTicket { ticket_id, user_id } => {
            update_ticket(state, &ticket_id, |t| t.assignee = Some(user_id))
        }
        Command::SetCustomStatus { emoji, text, .. } => {
            let status = Some(CustomStatus { emoji, text });
            if let Some(u) = state.users.get_mut(&state.me) {
                u.status = status.clone();
            }
            vec![Event::StatusChanged {
                user_id: state.me.clone(),
                status,
            }]
        }
        Command::MarkSpam { ticket_id, .. } => {
            state.tickets.retain(|t| t.id != ticket_id);
            vec![Event::TicketRemoved { ticket_id }]
        }
        Command::SetCustomerBlocked {
            ticket_id, blocked, ..
        } => {
            let mut customer = sample_customer(state, &ticket_id);
            if let Some(c) = customer.as_mut() {
                c.blocked = blocked;
            }
            vec![Event::CustomerLoaded {
                ticket_id,
                customer,
            }]
        }
        Command::TicketDraft { message_id, action } => {
            let Some(m) = state
                .messages
                .values_mut()
                .flatten()
                .find(|m| m.id == message_id)
            else {
                return vec![];
            };
            let d = m.ticket_draft.get_or_insert_with(|| TicketDraft {
                status: "Pending".into(),
                title: Some("Follow up on this message".into()),
                issue_type: Some("Task".into()),
                priority: Some("Medium".into()),
                labels: vec![],
                jira_key: None,
                jira_url: None,
                failed_reason: None,
            });
            match action {
                DraftAction::Create | DraftAction::Refresh => d.status = "Pending".into(),
                DraftAction::Accept { title } => {
                    d.title = title.or(d.title.take());
                    d.status = "Accepted".into();
                    d.jira_key = Some("DEMO-101".into());
                }
                DraftAction::Reject => d.status = "Rejected".into(),
                DraftAction::Retitle { title } => d.title = Some(title),
            }
            vec![Event::MessageUpdated(m.clone())]
        }
        Command::LoadThreads => {
            let mut threads: Vec<FollowedThread> = state
                .messages
                .iter()
                .flat_map(|(cid, list)| {
                    list.iter()
                        .filter(|m| m.reply_count > 0)
                        .map(move |m| (cid, m))
                })
                .map(|(cid, m)| FollowedThread {
                    channel_id: cid.clone(),
                    channel_name: state
                        .channels
                        .iter()
                        .find(|c| &c.id == cid)
                        .map(|c| c.name.clone())
                        .unwrap_or_default(),
                    root: m.clone(),
                    replies: m.reply_count,
                    unread: 1,
                    mention: false,
                    last_reply_at: m.at,
                })
                .collect();
            threads.sort_by_key(|t| std::cmp::Reverse(t.last_reply_at));
            vec![Event::ThreadsLoaded(threads)]
        }
        Command::FollowThread { follow, .. } => vec![Event::Notice(
            if follow {
                "following the thread"
            } else {
                "stopped following the thread"
            }
            .into(),
        )],
        Command::ClearCustomStatus => {
            if let Some(u) = state.users.get_mut(&state.me) {
                u.status = None;
            }
            vec![Event::StatusChanged {
                user_id: state.me.clone(),
                status: None,
            }]
        }
        Command::SetPresence(presence) => {
            let me = state.me.clone();
            vec![Event::PresenceChanged {
                user_id: me,
                presence,
            }]
        }
        Command::Edit {
            channel_id,
            message_id,
            text,
        } => with_message(state, &channel_id, &message_id, |m| {
            m.text = text;
            m.edited = true;
        }),
        Command::Pin {
            channel_id,
            message_id,
            pinned,
        } => with_message(state, &channel_id, &message_id, |m| m.pinned = pinned),
        Command::Remind {
            channel_id,
            message_id,
            at,
        } => {
            let rid = id();
            with_message(state, &channel_id, &message_id, |m| {
                m.reminder = at.map(|at| Reminder {
                    id: rid,
                    at,
                    due: false,
                })
            })
        }
        Command::Delete {
            channel_id,
            message_id,
        } => {
            let Some(list) = state.messages.get_mut(&channel_id) else {
                return vec![];
            };
            list.retain(|m| m.id != message_id);
            vec![Event::MessageDeleted {
                channel_id,
                message_id,
            }]
        }
        Command::DeskReply {
            ticket_id,
            text,
            note,
            recipients,
            ..
        } => update_ticket(state, &ticket_id, |t| {
            let r = recipients.unwrap_or_else(|| crate::compose::reply_recipients(t, false));
            t.messages.push(TicketMessage {
                from: "you".into(),
                at: now(),
                body: text,
                note,
                outgoing: !note,
                to: if note { vec![] } else { r.to },
                cc: if note { vec![] } else { r.cc },
                ..Default::default()
            });
            if !note {
                t.waiting_since = now();
            }
        }),
        Command::SetTicketTags {
            ticket_id,
            add,
            remove,
        } => update_ticket(state, &ticket_id, |t| {
            t.tags.retain(|x| !remove.contains(x));
            for name in add {
                if !t.tags.contains(&name) {
                    t.tags.push(name);
                }
            }
        }),
        Command::Search { .. } => vec![],
        // Forwarding goes out through the public API; the demo has nothing to show for it.
        Command::DeskForward { .. } | Command::DeskSend { .. } => vec![],
        Command::LoadAnalytics { days } => vec![Event::AnalyticsLoaded(sample_analytics(days))],
        Command::LoadCustomer { ticket_id } => vec![Event::CustomerLoaded {
            customer: sample_customer(state, &ticket_id),
            ticket_id,
        }],
        Command::AddCustomerNote {
            ticket_id, text, ..
        } => {
            let mut customer = sample_customer(state, &ticket_id);
            if let Some(c) = customer.as_mut() {
                c.notes.insert(
                    0,
                    CustomerNote {
                        author: state.me.clone(),
                        at: now(),
                        text,
                    },
                );
            }
            vec![Event::CustomerLoaded {
                ticket_id,
                customer,
            }]
        }
        Command::SetChannelNotify { channel_id, level } => {
            if let Some(c) = state.channels.iter_mut().find(|c| c.id == channel_id) {
                c.muted = level.is_none();
                c.notify = level;
            }
            vec![Event::ChannelsUpdated(state.channels.clone())]
        }
        Command::MarkRead { .. }
        | Command::LoadChannel { .. }
        | Command::LoadTicket { .. }
        | Command::Typing { .. } => vec![],
    }
}

fn with_message(
    state: &mut Snapshot,
    channel_id: &str,
    message_id: &str,
    f: impl FnOnce(&mut Message),
) -> Vec<Event> {
    match state
        .messages
        .get_mut(channel_id)
        .and_then(|l| l.iter_mut().find(|m| m.id == message_id))
    {
        Some(m) => {
            f(m);
            vec![Event::MessageUpdated(m.clone())]
        }
        None => vec![],
    }
}

fn update_ticket(state: &mut Snapshot, id: &str, f: impl FnOnce(&mut Ticket)) -> Vec<Event> {
    state
        .tickets
        .iter_mut()
        .find(|t| t.id == id)
        .map(|t| {
            f(t);
            vec![Event::TicketUpdated(t.clone())]
        })
        .unwrap_or_default()
}

/// Plausible numbers for the demo's Analytics tab.
pub fn sample_analytics(days: u32) -> Analytics {
    // Daily points up to 60 days, weekly beyond (as Inbox does), dated back from today.
    let weekly = days > 60;
    let step = if weekly { 7 } else { 1 };
    let points = days.div_ceil(step) as usize;
    let scale = step as f64;
    let wave = move |i: usize, base: f64, swing: f64| {
        (scale * (base + swing * ((i as f64) * 0.7).sin()))
            .max(0.0)
            .round() as u64
    };
    let today = jiff::civil::date(1970, 1, 1)
        .checked_add(jiff::Span::new().days(jiff::Timestamp::now().as_second() / 86_400))
        .unwrap_or_default();
    let label = move |i: usize| {
        let back = i64::from(step) * (points - 1 - i) as i64;
        today
            .checked_sub(jiff::Span::new().days(back))
            .map(|d| d.to_string())
            .unwrap_or_default()
    };
    let series = |base_a: f64, base_b: f64| -> Vec<Bucket> {
        (0..points)
            .map(|i| Bucket {
                label: label(i),
                a: wave(i, base_a, base_a * 0.4),
                b: wave(i + 2, base_b, base_b * 0.35),
            })
            .collect()
    };
    let trend = series(42.0, 38.0);
    let new = trend.iter().map(|b| b.a).sum();
    let closed = trend.iter().map(|b| b.b).sum();
    let person = |name: &str, k: u64, frt: f64| TeammateStats {
        name: name.into(),
        assigned: 9 * k,
        replied_to: 8 * k,
        replies: 13 * k,
        closed: 7 * k,
        median_first_response_ms: Some(frt * 60_000.0),
        median_resolution_ms: Some(frt * 9.0 * 60_000.0),
    };
    Analytics {
        days,
        weekly,
        clamped: false,
        new,
        replied: new * 9 / 10,
        closed,
        replies: new * 2,
        median_first_response_ms: Some(23.0 * 60_000.0),
        median_next_response_ms: Some(41.0 * 60_000.0),
        median_resolution_ms: Some(5.2 * 3_600_000.0),
        median_duration_ms: Some(19.0 * 3_600_000.0),
        trend,
        closed_vs_reopened: series(38.0, 4.0),
        replied_vs_replies: series(37.0, 80.0),
        levels: series(64.0, 12.0),
        teammates: vec![
            person("Anna", 6, 14.0),
            person("You", 5, 22.0),
            person("Piotr", 3, 35.0),
        ],
        ai: Some(AiStats {
            handled: 120,
            resolved: 74,
            in_progress: 9,
            handed_over: 31,
            taken_over: 6,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("x{n}")
        }
    }

    #[test]
    fn reaction_toggles_mine() {
        let mut s = snapshot(1_000_000);
        let react = |emoji: &str| Command::React {
            channel_id: "backend".into(),
            message_id: "b4".into(),
            emoji: emoji.into(),
        };
        let count = |s: &Snapshot, e: &str| {
            s.messages["backend"]
                .iter()
                .find(|m| m.id == "b4")
                .unwrap()
                .reactions
                .iter()
                .find(|r| r.emoji == e)
                .map(|r| r.count)
        };
        apply(&mut s, react("👍"), &mut ids());
        assert_eq!(count(&s, "👍"), Some(1));
        apply(&mut s, react("👀"), &mut ids());
        assert_eq!(count(&s, "👀"), Some(1));
        apply(&mut s, react("👀"), &mut ids());
        assert_eq!(count(&s, "👀"), None);
    }

    #[test]
    fn thread_reply_bumps_root() {
        let mut s = snapshot(1_000_000);
        let ev = apply(
            &mut s,
            Command::Send {
                channel_id: "backend".into(),
                text: "ok".into(),
                thread_root: Some("b4".into()),
                files: vec![],
            },
            &mut ids(),
        );
        assert!(
            matches!(&ev[0], Event::MessageCreated(m) if m.thread_root.as_deref() == Some("b4"))
        );
        assert!(matches!(&ev[1], Event::MessageUpdated(m) if m.reply_count == 3));
    }
}
