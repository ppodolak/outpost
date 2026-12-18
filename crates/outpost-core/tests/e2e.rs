//! End to end against a mock Inbox: the GraphQL calls outpost makes for its
//! main flows, and what it makes of the answers. Runs in CI on every OS.

use std::sync::{Arc, Mutex};

use outpost_core::config::{LoginMethod, Profile, Resolved};
use outpost_core::graphql::Api;
use outpost_core::live::Live;
use outpost_core::model::*;
use serde_json::{Value, json};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

type Seen = Arc<Mutex<Vec<(String, Value, Option<String>)>>>;

/// Answers by GraphQL operation name and records every request.
#[derive(Clone, Default)]
struct FakeInbox {
    seen: Seen,
}

impl FakeInbox {
    fn calls(&self, op: &str) -> Vec<Value> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(o, _, _)| o == op)
            .map(|(_, v, _)| v.clone())
            .collect()
    }
}

fn conv(id: &str, name: Option<&str>, users: &[&str]) -> Value {
    json!({ "__typename": "Conversation", "_id": id, "name": name, "type": "Public", "users": users,
            "unreadCount": 0, "lastMessageAt": "1765400000000" })
}

fn ticket(id: &str, customer: &str, channel_type: &str) -> Value {
    json!({ "__typename": "Conversation", "_id": id, "name": customer, "title": "Hello", "status": "Active",
            "waitingSince": "2026-12-11T08:00:00Z", "unreadCount": 1,
            "channel": { "_id": format!("ch-{id}"), "name": "Support", "inboxEmailAddress": "support@x", "type": channel_type },
            "assignee": null, "myReadState": { "unread": true } })
}

impl Respond for FakeInbox {
    fn respond(&self, req: &Request) -> ResponseTemplate {
        let body: Value = serde_json::from_slice(&req.body).unwrap_or_default();
        let op = body["operationName"].as_str().unwrap_or("").to_owned();
        let v = body["variables"].clone();
        let auth = req
            .headers
            .get("authorization")
            .and_then(|h| h.to_str().ok())
            .map(str::to_owned);
        self.seen
            .lock()
            .unwrap()
            .push((op.clone(), v.clone(), auth));
        let data = match op.as_str() {
            "Me" => {
                json!({ "profile": { "__typename": "User", "_id": "me", "username": "you", "displayName": "You",
                "organization": "o1", "defaultChatChannelId": "root",
                "settings": { "teamChatNotifications": { "level": "Mentions", "paused": false } },
                "conversationsStatuses": [{ "_id": "c1", "statuses": ["Muted"], "notificationLevel": null }] } })
            }
            "Users" => json!({ "users": { "__typename": "UserList", "totalCount": 2, "items": [
                { "_id": "me", "username": "you", "displayName": "You" },
                { "_id": "u1", "username": "anna", "displayName": "Anna Kowalska" }] } }),
            "TeamChatStatuses" => json!({ "teamChatStatuses": [] }),
            "ChatUnread" => {
                json!({ "chatUnread": { "__typename": "ChatUnread", "totalUnreadMessages": 0,
                "unreadConversationsCount": 0, "perConversation": [] } })
            }
            "ChatConversations" => json!({ "conversations": { "__typename": "ConversationList",
                "conversationsChannels": [conv("c1", Some("backend"), &["me", "u1"])],
                "conversationsDirect": [conv("d1", None, &["me", "u1"]), conv("g1", Some("x"), &["me", "u1", "u2", "u3", "u4"]),
                                        conv("n1", Some("x"), &["me"])] } }),
            "HelpdeskConversations" => {
                json!({ "conversationListEmail": { "__typename": "ConversationListEmail",
                "pageInfo": { "nextCursor": null, "hasNextPage": false },
                "items": [ticket("t1", "Visitor 7", "LiveChat"), ticket("t2", "jan@acme.io", "Email")] } })
            }
            "AllTags" => {
                json!({ "getAllTags": { "__typename": "AllTagsResponseType", "items": [] } })
            }
            "CustomEmojis" => {
                json!({ "organization": { "__typename": "Organization", "customEmojis": [{ "name": "frytka" }] } })
            }
            "Messages" => {
                json!({ "messages": { "__typename": "MessageList", "conversationId": v["conversationId"],
                "pageInfo": {}, "items": [] } })
            }
            "MessageReminders" => json!({ "messageReminders": [] }),
            "Analytics" => json!({
                "analyticsOverall": { "__typename": "AnalyticsOverallResult",
                    "range": { "from": v["from"], "to": v["to"], "granularity": "day", "wasClamped": false },
                    "tiles": { "newCount": 12, "repliedCount": 10, "closedCount": 9, "repliesCount": 20,
                               "medianTtrMs": 3600000.0, "medianFrtMs": 600000.0, "medianNrtMs": null, "medianConversationDurationMs": null },
                    "trend": [{ "bucket": "2026-12-10", "newCount": 5, "closedCount": 4 }, { "bucket": "2026-12-11", "newCount": 7, "closedCount": 5 }],
                    "closedVsReopened": [], "repliedVsReplies": [] },
                "analyticsTeammates": { "__typename": "Error", "errorCode": "ACCESS_DENIED", "errorMessage": "no" },
                "analyticsAiSupport": { "__typename": "AnalyticsAiSupportResult",
                    "outcomes": { "handledCount": 3, "resolvedCount": 2, "stillInProgressCount": 0, "handedOverCount": 1, "takenOverCount": 0 } } }),
            "Contact" => json!({
                "contactByConversation": { "__typename": "Contact", "_id": "k1", "displayName": "Jan Nowak", "email": "jan@acme.io",
                    "phone": null, "isBlocked": false, "attributes": [{ "label": "Plan", "value": "Pro" }, { "label": "Empty", "value": null }] },
                "contactNotes": { "__typename": "ContactNotesList", "contactId": "k1", "items": [
                    { "_id": "n1", "value": "older", "createdAt": "1765300000000", "authorUser": "u1" },
                    { "_id": "n2", "value": "newer", "createdAt": "1765400000000", "authorUser": "me" }] } }),
            "AddContactNote" => {
                json!({ "addContactNote": { "__typename": "AddContactNote", "_id": "n3", "success": true } })
            }
            "CreateMessage" => {
                json!({ "createMessage": { "__typename": "CreateMessage", "success": true, "errors": [],
                "message": { "_id": "sent1", "userId": "me", "content": v["content"], "createdAt": "1765400100000",
                             "type": "Chat", "status": "Sent", "attachments": [] } } })
            }
            "CreateLiveChatMessage" => {
                json!({ "createLiveChatMessage": { "__typename": "CreateLiveChatMessage", "_id": "lc1", "success": true } })
            }
            "BulkEditConversationStatus" => {
                json!({ "bulkEditConversationStatus": { "__typename": "BulkActionResult",
                "succeeded": 1, "failed": [{ "conversationId": "t2", "code": "ACCESS_DENIED" }] } })
            }
            "SetConversationNotification" => {
                json!({ "setConversationNotification": { "__typename": "SetConversationNotification",
                "success": true, "conversationStatus": { "_id": v["conversationId"], "statuses": [], "notificationLevel": v["value"] } } })
            }
            _ => {
                return ResponseTemplate::new(200).set_body_json(
                    json!({ "errors": [{ "message": format!("no fixture for {op}") }] }),
                );
            }
        };
        ResponseTemplate::new(200).set_body_json(json!({ "data": data }))
    }
}

#[tokio::test]
async fn main_flows_against_a_mock_inbox() {
    // A token instead of a stored session: no keychain, no files.
    // SAFETY: set once, before any request, by this binary's only test.
    unsafe { std::env::set_var("OUTPOST_TOKEN", "test-token") };
    let server = MockServer::start().await;
    let fake = FakeInbox::default();
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(fake.clone())
        .mount(&server)
        .await;
    let resolved = Resolved {
        name: "e2e".into(),
        profile: Profile::new(
            &server.uri(),
            &format!("{}/auth/", server.uri()),
            "test",
            LoginMethod::Handoff,
        ),
    };
    let (mut live, snap) = Live::connect(Api::new(outpost_core::http_client(), resolved))
        .await
        .expect("connect");

    // Loading: people, channels with your Inbox settings, the help desk queue.
    let dm = snap.channels.iter().find(|c| c.id == "d1").unwrap();
    assert_eq!(
        (dm.name.as_str(), dm.peer.as_deref()),
        ("Anna Kowalska", Some("u1")),
        "DMs know the person"
    );
    let group = snap.channels.iter().find(|c| c.id == "g1").unwrap();
    assert_eq!(
        (group.name.as_str(), group.peer.as_deref()),
        ("Anna Kowalska, u2 +2", None),
        "group DMs name their members"
    );
    assert_eq!(
        snap.channels.iter().find(|c| c.id == "n1").unwrap().name,
        "Notes to self"
    );
    assert!(
        snap.channels.iter().find(|c| c.id == "c1").unwrap().muted,
        "mutes come from Inbox"
    );
    assert_eq!(snap.notify.level, NotifyLevel::Mentions);
    assert_eq!(snap.custom_emoji, vec!["frytka".to_owned()]);
    assert_eq!(
        snap.tickets.iter().find(|t| t.id == "t1").unwrap().channel,
        TicketChannel::LiveChat
    );
    assert!(
        fake.seen
            .lock()
            .unwrap()
            .iter()
            .all(|(_, _, a)| a.as_deref() == Some("Bearer test-token")),
        "every call is signed"
    );

    // Sending a chat message.
    let ev = live
        .handle(Command::Send {
            channel_id: "c1".into(),
            text: "deploy is out".into(),
            thread_root: None,
            files: vec![],
        })
        .await
        .expect("send");
    assert!(
        ev.iter()
            .any(|e| matches!(e, Event::MessageCreated(m) if m.text == "deploy is out")),
        "{ev:?}"
    );
    assert_eq!(fake.calls("CreateMessage")[0]["content"], "deploy is out");

    // A reply on a live chat goes out as a live chat message, not an email.
    live.handle(Command::DeskReply {
        ticket_id: "t1".into(),
        text: "Yes, we ship there.".into(),
        note: false,
        files: vec![],
        recipients: None,
    })
    .await
    .expect("chat reply");
    let lc = fake.calls("CreateLiveChatMessage");
    assert_eq!(
        (lc[0]["type"].as_str(), lc[0]["content"].as_str()),
        (Some("LiveChatOut"), Some("Yes, we ship there."))
    );

    // Bulk close: one request, and a readable account of what failed.
    let ev = live
        .handle(Command::BulkTicketStatus {
            ticket_ids: vec!["t1".into(), "t2".into()],
            status: TicketStatus::Closed,
            until: None,
        })
        .await
        .expect("bulk");
    assert_eq!(
        fake.calls("BulkEditConversationStatus")[0]["status"],
        "Inactive"
    );
    assert!(
        ev.iter().any(
            |e| matches!(e, Event::Notice(n) if n == "1 of 2 closed; 1 failed (ACCESS_DENIED)")
        ),
        "{ev:?}"
    );

    // Analytics: the overview and AI support, even when the teammates report is not allowed.
    let ev = live
        .handle(Command::LoadAnalytics { days: 7 })
        .await
        .expect("analytics");
    let a = ev
        .iter()
        .find_map(|e| match e {
            Event::AnalyticsLoaded(a) => Some(a.clone()),
            _ => None,
        })
        .expect("loaded");
    assert_eq!((a.new, a.closed, a.trend.len()), (12, 9, 2));
    assert_eq!(a.median_first_response_ms, Some(600_000.0));
    assert!(a.teammates.is_empty());
    assert_eq!(a.ai.map(|x| x.handled), Some(3));
    let from = fake.calls("Analytics")[0]["from"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    assert!(
        from.ends_with('Z')
            && !fake.calls("Analytics")[0]["timezone"]
                .as_str()
                .unwrap_or("")
                .is_empty()
    );

    // The customer behind a ticket, and a note about them.
    let ev = live
        .handle(Command::LoadCustomer {
            ticket_id: "t2".into(),
        })
        .await
        .expect("customer");
    let c = ev
        .iter()
        .find_map(|e| match e {
            Event::CustomerLoaded { customer, .. } => customer.clone(),
            _ => None,
        })
        .expect("a contact");
    assert_eq!(
        (c.name.as_str(), c.email.as_deref()),
        ("Jan Nowak", Some("jan@acme.io"))
    );
    assert_eq!(
        c.attributes,
        vec![("Plan".to_owned(), "Pro".to_owned())],
        "empty fields are left out"
    );
    assert_eq!(c.notes[0].text, "newer", "newest note first");
    live.handle(Command::AddCustomerNote {
        ticket_id: "t2".into(),
        contact_id: c.id.clone(),
        text: "VIP".into(),
    })
    .await
    .expect("note");
    let added = &fake.calls("AddContactNote")[0];
    assert_eq!(
        (added["contactId"].as_str(), added["value"].as_str()),
        (Some("k1"), Some("VIP"))
    );

    // Notification level, saved in Inbox and reflected in the channel.
    let ev = live
        .handle(Command::SetChannelNotify {
            channel_id: "c1".into(),
            level: Some(NotifyLevel::All),
        })
        .await
        .expect("notify");
    assert_eq!(fake.calls("SetConversationNotification")[0]["value"], "All");
    assert!(ev.iter().any(|e| matches!(e, Event::ChannelsUpdated(cs)
        if cs.iter().any(|c| c.id == "c1" && !c.muted && c.notify == Some(NotifyLevel::All)))));
}
