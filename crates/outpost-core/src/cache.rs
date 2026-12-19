//! SQLite cache and read model (ADR-0006). One file per profile under the
//! cache directory, mode 0600. The server is the source of truth: the cache
//! is disposable except for drafts.
//!
//! Entities are stored as JSON with the columns queries need next to them,
//! so a model change is not a migration.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::model::*;
use crate::{Error, Result, paths};

/// Bump when the schema below changes; older files are rebuilt.
const SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE users (id TEXT PRIMARY KEY, json TEXT NOT NULL);
CREATE TABLE channels (id TEXT PRIMARY KEY, position INTEGER NOT NULL, json TEXT NOT NULL);
CREATE TABLE messages (
    id TEXT PRIMARY KEY,
    channel_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    json TEXT NOT NULL
);
CREATE INDEX messages_by_channel ON messages (channel_id, at);
CREATE VIRTUAL TABLE messages_fts USING fts5 (id UNINDEXED, channel_id UNINDEXED, text, tokenize = 'unicode61 remove_diacritics 2');
CREATE TABLE tickets (id TEXT PRIMARY KEY, waiting_since INTEGER NOT NULL, json TEXT NOT NULL);
CREATE TABLE activity (seq INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, json TEXT NOT NULL);
CREATE TABLE drafts (key TEXT PRIMARY KEY, text TEXT NOT NULL, updated_at INTEGER NOT NULL);
";

pub struct Cache {
    conn: Connection,
}

fn json<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|e| Error::Other(e.into()))
}

fn parse<T: DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_str(s).map_err(|e| Error::Other(e.into()))
}

fn db(e: rusqlite::Error) -> Error {
    Error::Other(e.into())
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// FTS5 query from user input: every word must match as a prefix.
fn fts_query(input: &str) -> String {
    input
        .split_whitespace()
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Cache {
    pub fn path_for(profile: &str) -> PathBuf {
        paths::cache_dir().join(format!("{profile}.db"))
    }

    /// Opens or creates the cache. A file with an older schema, or one that
    /// fails to open, is moved aside and rebuilt; its drafts are carried over.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            crate::platform::private_dir(dir)?;
        }
        match Self::open_existing(path) {
            Ok(c) => Ok(c),
            Err(e) => {
                tracing::warn!("rebuilding cache {}: {e}", path.display());
                let drafts = Self::salvage_drafts(path);
                let aside = path.with_extension(format!("broken-{}", now()));
                let _ = std::fs::rename(path, &aside);
                for ext in ["db-wal", "db-shm"] {
                    let _ = std::fs::remove_file(path.with_extension(ext));
                }
                let mut c = Self::open_existing(path)?;
                for (k, t) in drafts {
                    c.set_draft(&k, &t)?;
                }
                let _ = std::fs::remove_file(aside);
                Ok(c)
            }
        }
    }

    fn open_existing(path: &Path) -> Result<Self> {
        // Create with 0600 before SQLite touches it; WAL files inherit the mode.
        crate::platform::private_file()
            .create(true)
            .append(true)
            .open(path)?;
        let conn = Connection::open(path).map_err(db)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory().map_err(db)?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;",
        )
        .map_err(db)?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(db)?;
        match version {
            0 => {
                conn.execute_batch(&format!(
                    "BEGIN; {SCHEMA} PRAGMA user_version = {SCHEMA_VERSION}; COMMIT;"
                ))
                .map_err(db)?;
            }
            SCHEMA_VERSION => {}
            other => {
                return Err(Error::Other(anyhow::anyhow!(
                    "cache schema {other}, expected {SCHEMA_VERSION}"
                )));
            }
        }
        // Added after schema 2; created in place so existing caches keep their data.
        conn.execute_batch("CREATE TABLE IF NOT EXISTS outbox (id TEXT PRIMARY KEY, created_at INTEGER NOT NULL, json TEXT NOT NULL);")
            .map_err(db)?;
        Ok(Self { conn })
    }

    fn salvage_drafts(path: &Path) -> Vec<(String, String)> {
        let Ok(conn) = Connection::open(path) else {
            return vec![];
        };
        let Ok(mut stmt) = conn.prepare("SELECT key, text FROM drafts") else {
            return vec![];
        };
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// Replaces everything except drafts with `snap`.
    pub fn save_snapshot(&mut self, snap: &Snapshot) -> Result<()> {
        let tx = self.conn.transaction().map_err(db)?;
        tx.execute_batch("DELETE FROM users; DELETE FROM channels; DELETE FROM messages; DELETE FROM messages_fts; DELETE FROM tickets; DELETE FROM activity;")
            .map_err(db)?;
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('me', ?1)",
            [&snap.me],
        )
        .map_err(db)?;
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('tags', ?1)",
            [json(&snap.tags)?],
        )
        .map_err(db)?;
        for u in snap.users.values() {
            tx.execute(
                "INSERT INTO users (id, json) VALUES (?1, ?2)",
                params![u.id, json(u)?],
            )
            .map_err(db)?;
        }
        for (i, c) in snap.channels.iter().enumerate() {
            tx.execute(
                "INSERT INTO channels (id, position, json) VALUES (?1, ?2, ?3)",
                params![c.id, i as i64, json(c)?],
            )
            .map_err(db)?;
        }
        for m in snap.messages.values().flatten() {
            upsert_message(&tx, m)?;
        }
        for t in &snap.tickets {
            upsert_ticket(&tx, t)?;
        }
        // Oldest first, so `seq` orders newest last.
        for a in snap.activity.iter().rev() {
            tx.execute(
                "INSERT INTO activity (at, json) VALUES (?1, ?2)",
                params![a.at, json(a)?],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)
    }

    /// The cached workspace, or `None` when nothing was saved yet.
    pub fn load_snapshot(&self) -> Result<Option<Snapshot>> {
        let me: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'me'", [], |r| r.get(0))
            .optional()
            .map_err(db)?;
        let Some(me) = me else { return Ok(None) };
        let rows = |sql: &str| -> Result<Vec<String>> {
            let mut stmt = self.conn.prepare(sql).map_err(db)?;
            let out = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(db)?
                .collect::<Result<_, _>>()
                .map_err(db)?;
            Ok(out)
        };
        let mut snap = Snapshot {
            me,
            ..Default::default()
        };
        let tags: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'tags'", [], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db)?;
        snap.tags = tags.map(|t| parse(&t)).transpose()?.unwrap_or_default();
        for j in rows("SELECT json FROM users")? {
            let u: User = parse(&j)?;
            snap.users.insert(u.id.clone(), u);
        }
        snap.channels = rows("SELECT json FROM channels ORDER BY position")?
            .iter()
            .map(|j| parse(j))
            .collect::<Result<_>>()?;
        for j in rows("SELECT json FROM messages ORDER BY at, rowid")? {
            let m: Message = parse(&j)?;
            snap.messages
                .entry(m.channel_id.clone())
                .or_default()
                .push(m);
        }
        snap.tickets = rows("SELECT json FROM tickets ORDER BY waiting_since")?
            .iter()
            .map(|j| parse(j))
            .collect::<Result<_>>()?;
        snap.activity = rows("SELECT json FROM activity ORDER BY seq DESC")?
            .iter()
            .map(|j| parse(j))
            .collect::<Result<_>>()?;
        Ok(Some(snap))
    }

    /// Writes one backend event through to the cache. Applying the same
    /// event twice leaves the same state.
    pub fn apply(&mut self, event: &Event) -> Result<()> {
        match event {
            Event::MessageCreated(m) | Event::MessageUpdated(m) => upsert_message(&self.conn, m),
            Event::TicketUpdated(t) => upsert_ticket(&self.conn, t),
            Event::TicketRemoved { ticket_id } => {
                self.conn
                    .execute("DELETE FROM tickets WHERE id = ?1", [ticket_id])
                    .map_err(db)?;
                Ok(())
            }
            Event::PresenceChanged { user_id, presence } => {
                let j: Option<String> = self
                    .conn
                    .query_row("SELECT json FROM users WHERE id = ?1", [user_id], |r| {
                        r.get(0)
                    })
                    .optional()
                    .map_err(db)?;
                if let Some(j) = j {
                    let mut u: User = parse(&j)?;
                    u.presence = *presence;
                    self.conn
                        .execute(
                            "UPDATE users SET json = ?2 WHERE id = ?1",
                            params![user_id, json(&u)?],
                        )
                        .map_err(db)?;
                }
                Ok(())
            }
            Event::ActivityAdded(a) => {
                self.conn
                    .execute(
                        "INSERT INTO activity (at, json) VALUES (?1, ?2)",
                        params![a.at, json(a)?],
                    )
                    .map_err(db)?;
                Ok(())
            }
            // Emoji names are reloaded at start; nothing to keep.
            Event::Typing { .. }
            | Event::SearchResults { .. }
            | Event::CustomEmojiUpdated(_)
            | Event::CallChanged { .. }
            | Event::CustomerLoaded { .. }
            | Event::StatusChanged { .. }
            | Event::ThreadsLoaded(_)
            | Event::Notice(_)
            | Event::AnalyticsLoaded(_) => Ok(()),
            Event::MessageDeleted { message_id, .. } => {
                self.conn
                    .execute("DELETE FROM messages WHERE id = ?1", [message_id])
                    .map_err(db)?;
                self.conn
                    .execute("DELETE FROM messages_fts WHERE id = ?1", [message_id])
                    .map_err(db)?;
                Ok(())
            }
            Event::MessagesLoaded { messages, .. } => {
                let tx = self.conn.transaction().map_err(db)?;
                for m in messages {
                    upsert_message(&tx, m)?;
                }
                tx.commit().map_err(db)
            }
            Event::ChannelsUpdated(channels) => {
                let tx = self.conn.transaction().map_err(db)?;
                tx.execute("DELETE FROM channels", []).map_err(db)?;
                for (i, c) in channels.iter().enumerate() {
                    tx.execute(
                        "INSERT INTO channels (id, position, json) VALUES (?1, ?2, ?3)",
                        params![c.id, i as i64, json(c)?],
                    )
                    .map_err(db)?;
                }
                tx.commit().map_err(db)
            }
            // Keeps the cached history: a resync replaces lists, not the messages already fetched.
            Event::Resynced(snap) => {
                let mut merged = snap.clone();
                if let Some(old) = self.load_snapshot()? {
                    for (k, v) in old.messages {
                        merged.messages.entry(k).or_insert(v);
                    }
                }
                self.save_snapshot(&merged)
            }
        }
    }

    /// Unread state as the UI sees it now, for `outpost unread --cache`
    /// (status bars poll it without signing in).
    pub fn save_unread(&mut self, channels: &[Channel], tickets: &[Ticket]) -> Result<()> {
        let tx = self.conn.transaction().map_err(db)?;
        tx.execute("DELETE FROM channels", []).map_err(db)?;
        for (i, c) in channels.iter().enumerate() {
            tx.execute(
                "INSERT INTO channels (id, position, json) VALUES (?1, ?2, ?3)",
                params![c.id, i as i64, json(c)?],
            )
            .map_err(db)?;
        }
        for t in tickets {
            upsert_ticket(&tx, t)?;
        }
        tx.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('synced_at', ?1)",
            [now().to_string()],
        )
        .map_err(db)?;
        tx.commit().map_err(db)
    }

    /// When the UI last wrote its state (Unix seconds).
    pub fn synced_at(&self) -> Result<Option<i64>> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'synced_at'", [], |r| {
                r.get(0)
            })
            .optional()
            .map_err(db)?;
        Ok(v.and_then(|v| v.parse().ok()))
    }

    /// A command that could not be sent yet (ADR-0006 outbox), under its client id.
    pub fn outbox_add(&mut self, id: &str, cmd: &Command) -> Result<()> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO outbox (id, created_at, json) VALUES (?1, ?2, ?3)",
                params![id, now(), json(cmd)?],
            )
            .map_err(db)?;
        Ok(())
    }

    pub fn outbox_remove(&mut self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM outbox WHERE id = ?1", [id])
            .map_err(db)?;
        Ok(())
    }

    /// Unsent commands, oldest first.
    pub fn outbox(&self) -> Result<Vec<(String, Command)>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, json FROM outbox ORDER BY created_at, rowid")
            .map_err(db)?;
        let rows: Vec<(String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db)?
            .collect::<Result<_, _>>()
            .map_err(db)?;
        rows.into_iter()
            .map(|(id, j)| Ok((id, parse(&j)?)))
            .collect()
    }

    pub fn drafts(&self) -> Result<BTreeMap<String, String>> {
        let mut stmt = self
            .conn
            .prepare("SELECT key, text FROM drafts")
            .map_err(db)?;
        let out = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(db)?
            .collect::<Result<_, _>>()
            .map_err(db)?;
        Ok(out)
    }

    /// Stores a draft; an empty text deletes it.
    pub fn set_draft(&mut self, key: &str, text: &str) -> Result<()> {
        if text.trim().is_empty() {
            self.conn
                .execute("DELETE FROM drafts WHERE key = ?1", [key])
                .map_err(db)?;
        } else {
            self.conn
                .execute(
                    "INSERT INTO drafts (key, text, updated_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (key) DO UPDATE SET text = excluded.text, updated_at = excluded.updated_at",
                    params![key, text, now()],
                )
                .map_err(db)?;
        }
        Ok(())
    }

    /// Full-text search over cached messages, newest first.
    pub fn search(&self, input: &str, limit: usize) -> Result<Vec<Message>> {
        let q = fts_query(input);
        if q.is_empty() {
            return Ok(vec![]);
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT m.json FROM messages_fts f JOIN messages m ON m.id = f.id
                 WHERE messages_fts MATCH ?1 ORDER BY m.at DESC LIMIT ?2",
            )
            .map_err(db)?;
        let rows: Vec<String> = stmt
            .query_map(params![q, limit as i64], |r| r.get(0))
            .map_err(db)?
            .collect::<Result<_, _>>()
            .map_err(db)?;
        rows.iter().map(|j| parse(j)).collect()
    }

    /// Retention (ADR-0006): at most `per_channel` messages per channel and
    /// nothing older than `max_age_days`.
    pub fn prune(&mut self, per_channel: usize, max_age_days: i64) -> Result<usize> {
        let cutoff = now() - max_age_days * 86_400;
        let tx = self.conn.transaction().map_err(db)?;
        let removed = tx
            .execute(
                "DELETE FROM messages WHERE at < ?1 OR id IN (
                    SELECT id FROM (
                        SELECT id, ROW_NUMBER() OVER (PARTITION BY channel_id ORDER BY at DESC, rowid DESC) AS n FROM messages
                    ) WHERE n > ?2)",
                params![cutoff, per_channel as i64],
            )
            .map_err(db)?;
        tx.execute(
            "DELETE FROM messages_fts WHERE id NOT IN (SELECT id FROM messages)",
            [],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        Ok(removed)
    }
}

fn upsert_message(conn: &Connection, m: &Message) -> Result<()> {
    conn.execute(
        "INSERT INTO messages (id, channel_id, at, json) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (id) DO UPDATE SET channel_id = excluded.channel_id, at = excluded.at, json = excluded.json",
        params![m.id, m.channel_id, m.at, json(m)?],
    )
    .map_err(db)?;
    conn.execute("DELETE FROM messages_fts WHERE id = ?1", [&m.id])
        .map_err(db)?;
    conn.execute(
        "INSERT INTO messages_fts (id, channel_id, text) VALUES (?1, ?2, ?3)",
        params![m.id, m.channel_id, m.text],
    )
    .map_err(db)?;
    Ok(())
}

fn upsert_ticket(conn: &Connection, t: &Ticket) -> Result<()> {
    conn.execute(
        "INSERT INTO tickets (id, waiting_since, json) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET waiting_since = excluded.waiting_since, json = excluded.json",
        params![t.id, t.waiting_since, json(t)?],
    )
    .map_err(db)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn demo_cache() -> (Cache, Snapshot) {
        let snap = demo::snapshot(now());
        let mut c = Cache::open_in_memory().unwrap();
        c.save_snapshot(&snap).unwrap();
        (c, snap)
    }

    #[test]
    fn snapshot_round_trip() {
        let (c, snap) = demo_cache();
        let back = c.load_snapshot().unwrap().unwrap();
        assert_eq!(back.me, snap.me);
        assert_eq!(
            back.channels.iter().map(|c| &c.id).collect::<Vec<_>>(),
            snap.channels.iter().map(|c| &c.id).collect::<Vec<_>>()
        );
        assert_eq!(
            back.messages["backend"].len(),
            snap.messages["backend"].len()
        );
        assert_eq!(
            back.activity.first().map(|a| &a.summary),
            snap.activity.first().map(|a| &a.summary)
        );
        assert!(
            Cache::open_in_memory()
                .unwrap()
                .load_snapshot()
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn events_are_idempotent_and_searchable() {
        let (mut c, snap) = demo_cache();
        let mut m = snap.messages["general"][0].clone();
        m.id = "n1".into();
        m.text = "Quarterly roadmap review".into();
        let ev = Event::MessageCreated(m.clone());
        c.apply(&ev).unwrap();
        c.apply(&ev).unwrap();
        let back = c.load_snapshot().unwrap().unwrap();
        assert_eq!(
            back.messages["general"]
                .iter()
                .filter(|x| x.id == "n1")
                .count(),
            1
        );

        assert_eq!(c.search("roadm", 10).unwrap()[0].id, "n1");
        m.text = "edited away".into();
        c.apply(&Event::MessageUpdated(m)).unwrap();
        assert!(c.search("roadmap", 10).unwrap().is_empty());
        assert!(c.search("\"; DROP TABLE messages", 10).unwrap().is_empty());
    }

    #[test]
    fn outbox_survives_and_drains() {
        let (mut c, _) = demo_cache();
        let send = Command::Send {
            channel_id: "backend".into(),
            text: "later".into(),
            thread_root: None,
            files: vec![],
        };
        c.outbox_add("outpost-1", &send).unwrap();
        c.outbox_add(
            "outpost-2",
            &Command::MarkRead {
                channel_id: "x".into(),
            },
        )
        .unwrap();
        assert_eq!(c.outbox().unwrap()[0], ("outpost-1".to_owned(), send));
        c.outbox_remove("outpost-1").unwrap();
        assert_eq!(c.outbox().unwrap().len(), 1);
    }

    #[test]
    fn drafts_set_and_clear() {
        let (mut c, _) = demo_cache();
        c.set_draft("backend", "half a thought").unwrap();
        assert_eq!(c.drafts().unwrap()["backend"], "half a thought");
        c.set_draft("backend", "  ").unwrap();
        assert!(c.drafts().unwrap().is_empty());
    }

    #[test]
    fn prune_keeps_newest_per_channel() {
        let (mut c, _) = demo_cache();
        c.prune(2, 365).unwrap();
        let back = c.load_snapshot().unwrap().unwrap();
        assert!(back.messages.values().all(|l| l.len() <= 2));
        assert_eq!(back.messages["backend"].last().unwrap().id, "b7");
    }

    #[test]
    fn file_is_private_and_bad_file_is_rebuilt_keeping_drafts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache").join("p.db");
        {
            let mut c = Cache::open(&path).unwrap();
            c.set_draft("k", "keep me").unwrap();
            c.conn.execute_batch("PRAGMA user_version = 99").unwrap();
        }
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(
                &std::fs::metadata(&path).unwrap().permissions()
            ) & 0o777,
            0o600
        );
        let c = Cache::open(&path).unwrap();
        assert_eq!(c.drafts().unwrap()["k"], "keep me");
        assert!(c.load_snapshot().unwrap().is_none());
    }
}
