//! Typed operations generated from `graphql/operations/*.graphql` against the
//! committed, pruned `graphql/schema.graphql` (ADR-0016). A field the schema
//! lacks fails the build, not the user. Read queries skip `None` variables;
//! mutations send `null` explicitly, where it can mean "clear".

#![allow(clippy::all, missing_docs)]

use graphql_client::GraphQLQuery;

/// Files go as GraphQL multipart parts; in the JSON body they are `null`.
pub type Upload = serde_json::Value;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/AddReaction.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct AddReaction;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/AssignConversation.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct AssignConversation;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/ChatConversations.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct ChatConversations;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/ChatUnread.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct ChatUnread;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/CreateMessage.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct CreateMessage;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/DeleteMessage.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct DeleteMessage;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/DeleteReaction.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct DeleteReaction;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/EditConversationStatus.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct EditConversationStatus;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/EditMessage.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct EditMessage;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/HelpdeskChannels.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone",
    // Unset filters are left out: Inbox reads an explicit `null` as "equals null"
    // (`status: null` returned no help desk conversations at all).
    skip_serializing_none
)]
pub struct HelpdeskChannels;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/HelpdeskConversations.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone",
    // Unset filters are left out: Inbox reads an explicit `null` as "equals null"
    // (`status: null` returned no help desk conversations at all).
    skip_serializing_none
)]
pub struct HelpdeskConversations;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/MarkThreadRead.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct MarkThreadRead;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/Me.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct Me;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/Messages.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone",
    // Unset filters are left out: Inbox reads an explicit `null` as "equals null"
    // (`status: null` returned no help desk conversations at all).
    skip_serializing_none
)]
pub struct Messages;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/PinMessage.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct PinMessage;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/SearchMessages.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone",
    // Unset filters are left out: Inbox reads an explicit `null` as "equals null"
    // (`status: null` returned no help desk conversations at all).
    skip_serializing_none
)]
pub struct SearchMessages;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/SetAvailability.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct SetAvailability;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/TeamChatStatuses.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct TeamChatStatuses;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/UnpinMessage.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct UnpinMessage;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/Users.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone",
    // Unset filters are left out: Inbox reads an explicit `null` as "equals null"
    // (`status: null` returned no help desk conversations at all).
    skip_serializing_none
)]
pub struct Users;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/MarkConversationRead.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct MarkConversationRead;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/MarkTicketRead.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct MarkTicketRead;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/AllTags.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone",
    // Unset filters are left out: Inbox reads an explicit `null` as "equals null"
    // (`status: null` returned no help desk conversations at all).
    skip_serializing_none
)]
pub struct AllTags;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/UpdateMessageTags.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct UpdateMessageTags;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_types_decode_union_results() {
        let data: me::ResponseData = serde_json::from_value(serde_json::json!({
            "profile": { "__typename": "User", "_id": "u1", "username": "anna", "displayName": "Anna", "organization": "o1", "defaultChatChannelId": "c1",
                "settings": { "teamChatNotifications": { "level": "Mentions", "paused": false } },
                "conversationsStatuses": [{ "_id": "c9", "statuses": ["Muted"], "notificationLevel": null }] }
        }))
        .unwrap();
        match data.profile {
            Some(me::MeProfile::User(u)) => {
                assert_eq!(u.default_chat_channel_id.as_deref(), Some("c1"))
            }
            other => panic!("{other:?}"),
        }
        let err: me::ResponseData = serde_json::from_value(serde_json::json!({
            "profile": { "__typename": "Error", "errorCode": "USER_NOT_FOUND", "errorMessage": "no" }
        }))
        .unwrap();
        assert!(
            matches!(err.profile, Some(me::MeProfile::Error(e)) if e.error_code.as_deref() == Some("USER_NOT_FOUND"))
        );
        let body = CreateMessage::build_query(create_message::Variables {
            conversation_id: "c".into(),
            type_: create_message::MessageType::Chat,
            status: create_message::MessageStatus::Sent,
            content: Some("hi".into()),
            html: None,
            mentions: None,
            thread_id: None,
            send_to_channel: None,
            attachments: None,
            email_details: None,
            sender_socket_id: None,
            client_message_id: None,
        });
        let v = serde_json::to_value(&body).unwrap();
        assert_eq!(v["variables"]["type"], "Chat");
        // Read queries leave unset filters out instead of sending null.
        let q = HelpdeskConversations::build_query(helpdesk_conversations::Variables {
            status: None,
            limit: 3,
            next_cursor: None,
            channel: None,
        });
        let qv = serde_json::to_value(&q).unwrap();
        assert!(qv["variables"].get("status").is_none(), "{qv}");
        assert_eq!(qv["variables"]["limit"], 3);
        assert_eq!(v["operationName"], "CreateMessage");
    }
}

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/SetMessageReminder.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct SetMessageReminder;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/RemoveMessageReminder.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct RemoveMessageReminder;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/CompleteMessageReminder.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct CompleteMessageReminder;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/MessageReminders.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone",
    skip_serializing_none
)]
pub struct MessageReminders;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/CustomEmojis.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct CustomEmojis;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/BulkEditConversationStatus.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct BulkEditConversationStatus;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/BulkAssignConversations.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct BulkAssignConversations;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/CreateLiveChatMessage.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct CreateLiveChatMessage;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/SetConversationNotification.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct SetConversationNotification;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/Analytics.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct Analytics;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/Contact.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct Contact;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/AddContactNote.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct AddContactNote;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/SetCustomStatus.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct SetCustomStatus;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/ClearCustomStatus.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct ClearCustomStatus;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/MarkSpam.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct MarkSpam;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/BlockContact.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct BlockContact;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/UnblockContact.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct UnblockContact;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/FollowedThreads.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct FollowedThreads;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/FollowThread.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct FollowThread;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/UnfollowThread.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct UnfollowThread;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/DraftTicket.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct DraftTicket;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/AcceptTicketDraft.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct AcceptTicketDraft;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/RejectTicketDraft.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct RejectTicketDraft;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/RefreshTicketDraft.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct RefreshTicketDraft;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/UpdateTicketDraft.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
)]
pub struct UpdateTicketDraft;
