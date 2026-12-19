//! Events for scripts (ADR-0013): the NDJSON lines of `outpost watch` and
//! the input of `[[hooks]]`. One classifier for both, so a hook sees exactly
//! what `watch` prints.

use std::time::Duration;

use outpost_core::model::*;
use serde::Deserialize;
use serde_json::{Value, json};

/// `[[hooks]]` in config.toml.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    /// Event kinds, e.g. `["mention", "dm", "desk.assigned"]`.
    pub on: Vec<String>,
    /// argv; the event JSON arrives on stdin.
    pub run: Vec<String>,
}

pub const KINDS: &[&str] = &[
    "message.created",
    "message.updated",
    "message.deleted",
    "mention",
    "dm",
    "thread.reply",
    "ticket.updated",
    "desk.assigned",
    "typing",
    "presence",
    "channels.updated",
    "reminder",
    "_resync",
];

fn now_iso() -> String {
    jiff::Timestamp::now().to_string()
}

/// The kinds an event counts as. `snap` is the state *before* the event,
/// which tells whether a ticket just became yours.
pub fn kinds(e: &Event, snap: &Snapshot) -> Vec<&'static str> {
    let me = snap.me.as_str();
    match e {
        Event::MessageCreated(m) => {
            let mut k = vec!["message.created"];
            if m.author_id != me && m.system.is_none() {
                let name = snap.users.get(me).map(|u| u.name.as_str()).unwrap_or(me);
                if snap
                    .channels
                    .iter()
                    .any(|c| c.id == m.channel_id && c.kind == ChannelKind::Direct)
                {
                    k.push("dm");
                }
                if m.mentions_me || m.text.contains(&format!("@{name}")) {
                    k.push("mention");
                }
                let root_mine = m.thread_root.as_ref().is_some_and(|r| {
                    snap.messages
                        .get(&m.channel_id)
                        .and_then(|l| l.iter().find(|x| &x.id == r))
                        .is_some_and(|x| x.author_id == me)
                });
                if root_mine {
                    k.push("thread.reply");
                }
            }
            k
        }
        Event::MessageUpdated(_) => vec!["message.updated"],
        Event::MessageDeleted { .. } => vec!["message.deleted"],
        Event::TicketUpdated(t) => {
            let mut k = vec!["ticket.updated"];
            let was_mine = snap
                .tickets
                .iter()
                .find(|x| x.id == t.id)
                .is_some_and(|x| x.assignee.as_deref() == Some(me));
            if t.assignee.as_deref() == Some(me) && !was_mine {
                k.push("desk.assigned");
            }
            k
        }
        Event::Typing { .. } => vec!["typing"],
        Event::PresenceChanged { .. } | Event::StatusChanged { .. } => vec!["presence"],
        Event::ChannelsUpdated(_) => vec!["channels.updated"],
        Event::Resynced(_) => vec!["_resync"],
        // History pages and search answers are replies to the UI, not events.
        Event::ActivityAdded(a) if a.kind == ActivityKind::Reminder => vec!["reminder"],
        Event::CustomEmojiUpdated(_)
        | Event::Notice(_)
        | Event::AnalyticsLoaded(_)
        | Event::CallChanged { .. }
        | Event::CustomerLoaded { .. }
        | Event::TicketRemoved { .. }
        | Event::ThreadsLoaded(_) => vec![],
        Event::MessagesLoaded { .. } | Event::SearchResults { .. } | Event::ActivityAdded(_) => {
            vec![]
        }
    }
}

/// The JSON envelope: `{ type, kinds, at, … }` with the payload fields of
/// `--json` (ADR-0011).
pub fn envelope(e: &Event, kinds: &[&str]) -> Option<Value> {
    let at = now_iso();
    let payload = match e {
        Event::MessageCreated(m) | Event::MessageUpdated(m) => {
            json!({ "message": crate::cli::to_json(m) })
        }
        Event::MessageDeleted {
            channel_id,
            message_id,
        } => json!({ "channel_id": channel_id, "message_id": message_id }),
        Event::TicketUpdated(t) => json!({ "ticket": crate::cli::to_json(t) }),
        Event::Typing {
            channel_id,
            thread_root,
            user_id,
        } => json!({ "channel_id": channel_id, "thread_root": thread_root, "user_id": user_id }),
        Event::PresenceChanged { user_id, presence } => {
            json!({ "user_id": user_id, "presence": presence })
        }
        Event::StatusChanged { user_id, status } => {
            json!({ "user_id": user_id, "custom_status": status })
        }
        Event::ChannelsUpdated(c) => json!({ "channels": crate::cli::to_json(c) }),
        Event::ActivityAdded(a) => json!({ "activity": crate::cli::to_json(a) }),
        Event::Resynced(_) => {
            json!({ "note": "reconnected; events while away may be missing, re-read what you need" })
        }
        _ => return None,
    };
    let mut v = json!({ "type": kinds.first()?, "kinds": kinds, "at": at });
    if let (Some(obj), Value::Object(p)) = (v.as_object_mut(), payload) {
        obj.extend(p);
    }
    Some(v)
}

/// Runs the hooks whose `on` matches, at most 4 at a time, each with 10 s.
pub struct Hooks {
    hooks: Vec<Hook>,
    slots: std::sync::Arc<tokio::sync::Semaphore>,
}

impl Hooks {
    pub fn new(hooks: Vec<Hook>) -> Self {
        Self {
            hooks,
            slots: std::sync::Arc::new(tokio::sync::Semaphore::new(4)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }

    pub fn fire(&self, kinds: &[&str], event: &Value) {
        for h in self
            .hooks
            .iter()
            .filter(|h| h.on.iter().any(|o| kinds.contains(&o.as_str())))
        {
            let (argv, input, slots) = (h.run.clone(), event.to_string(), self.slots.clone());
            tokio::spawn(async move {
                let Ok(_slot) = slots.acquire_owned().await else {
                    return;
                };
                if let Err(e) = run_hook(&argv, &input).await {
                    tracing::warn!(
                        "hook {}: {e}",
                        argv.first().map(String::as_str).unwrap_or("?")
                    );
                }
            });
        }
    }
}

async fn run_hook(argv: &[String], input: &str) -> std::io::Result<()> {
    run_hook_within(argv, input, Duration::from_secs(10)).await
}

async fn run_hook_within(argv: &[String], input: &str, limit: Duration) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| std::io::Error::other("empty run"))?;
    let mut child = tokio::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(input.as_bytes()).await?;
    }
    match tokio::time::timeout(limit, child.wait()).await {
        Ok(status) => status.map(|_| ()),
        Err(_) => Err(std::io::Error::other(format!(
            "timed out after {} s; killed",
            limit.as_secs()
        ))),
    }
}

/// Hooks run user programs: refuse them from a config file others can edit.
pub fn load_hooks(raw: &[outpost_core::config::TomlValue]) -> outpost_core::Result<Vec<Hook>> {
    if raw.is_empty() {
        return Ok(vec![]);
    }
    let path = outpost_core::config::config_path();
    if let Ok(meta) = std::fs::metadata(&path)
        && outpost_core::platform::writable_by_others(&meta)
    {
        return Err(outpost_core::Error::Config(format!(
            "{} has [[hooks]] but others can write to it; run `chmod go-w {}`",
            path.display(),
            path.display()
        )));
    }
    let hooks: Vec<Hook> = raw
        .iter()
        .map(|v| {
            v.clone()
                .try_into()
                .map_err(|e| outpost_core::Error::Config(format!("[[hooks]]: {e}")))
        })
        .collect::<outpost_core::Result<_>>()?;
    for h in &hooks {
        if h.run.is_empty() {
            return Err(outpost_core::Error::Config(
                "[[hooks]]: `run` is empty".into(),
            ));
        }
        if let Some(bad) = h.on.iter().find(|o| !KINDS.contains(&o.as_str())) {
            return Err(outpost_core::Error::Config(format!(
                "[[hooks]]: unknown event `{bad}`; known: {}",
                KINDS.join(", ")
            )));
        }
    }
    Ok(hooks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use outpost_core::demo;

    fn msg(
        snap: &Snapshot,
        channel: &str,
        author: &str,
        text: &str,
        root: Option<&str>,
    ) -> Message {
        let mut m = snap.messages["general"][0].clone();
        m.channel_id = channel.into();
        m.author_id = author.into();
        m.text = text.into();
        m.thread_root = root.map(Into::into);
        m
    }

    #[test]
    fn kinds_for_messages_and_tickets() {
        let snap = demo::snapshot(1_000_000);
        assert_eq!(
            kinds(
                &Event::MessageCreated(msg(&snap, "general", "tom", "hi", None)),
                &snap
            ),
            vec!["message.created"]
        );
        assert_eq!(
            kinds(
                &Event::MessageCreated(msg(&snap, "general", "tom", "@you hi", None)),
                &snap
            ),
            vec!["message.created", "mention"]
        );
        assert_eq!(
            kinds(
                &Event::MessageCreated(msg(&snap, "dm-anna", "anna", "hi", None)),
                &snap
            ),
            vec!["message.created", "dm"]
        );
        // A reply in a thread you started (d1 in the anna DM is yours).
        assert!(
            kinds(
                &Event::MessageCreated(msg(&snap, "dm-anna", "anna", "re", Some("d1"))),
                &snap
            )
            .contains(&"thread.reply")
        );
        // Your own message is only message.created.
        assert_eq!(
            kinds(
                &Event::MessageCreated(msg(&snap, "dm-anna", "me", "@you", None)),
                &snap
            ),
            vec!["message.created"]
        );
        let mut t = snap
            .tickets
            .iter()
            .find(|t| t.assignee.is_none())
            .unwrap()
            .clone();
        t.assignee = Some("me".into());
        assert_eq!(
            kinds(&Event::TicketUpdated(t), &snap),
            vec!["ticket.updated", "desk.assigned"]
        );
    }

    #[test]
    fn envelope_carries_type_kinds_and_payload() {
        let snap = demo::snapshot(1_000_000);
        let e = Event::MessageCreated(msg(&snap, "general", "tom", "@you hi", None));
        let k = kinds(&e, &snap);
        let v = envelope(&e, &k).unwrap();
        assert_eq!(v["type"], "message.created");
        assert_eq!(v["kinds"], json!(["message.created", "mention"]));
        assert_eq!(v["message"]["text"], "@you hi");
        assert!(v["message"]["at"].as_str().unwrap().ends_with('Z'));
        assert!(
            envelope(
                &Event::SearchResults {
                    query: "x".into(),
                    messages: vec![]
                },
                &[]
            )
            .is_none()
        );
    }

    #[tokio::test]
    #[cfg(unix)]
    async fn hooks_get_the_event_on_stdin_and_time_out() {
        let out = std::env::temp_dir().join(format!("outpost-hook-{}", std::process::id()));
        let argv = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            format!("cat > '{}'", out.display()),
        ];
        run_hook(&argv, r#"{"type":"dm"}"#).await.unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), r#"{"type":"dm"}"#);
        let _ = std::fs::remove_file(out);
        let slow = vec!["sleep".to_owned(), "30".to_owned()];
        let started = std::time::Instant::now();
        assert!(
            run_hook_within(&slow, "", Duration::from_millis(300))
                .await
                .is_err()
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
