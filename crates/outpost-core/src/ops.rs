//! Typed operations generated from `graphql/operations/*.graphql` against the
//! committed, pruned `graphql/schema.graphql` (ADR-0016). A field the schema
//! lacks fails the build, not the user.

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
    variables_derives = "Debug, Clone"
)]
pub struct HelpdeskChannels;

#[derive(GraphQLQuery)]
#[graphql(
    schema_path = "../../graphql/schema.graphql",
    query_path = "../../graphql/operations/HelpdeskConversations.graphql",
    response_derives = "Debug, Clone",
    variables_derives = "Debug, Clone"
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
    variables_derives = "Debug, Clone"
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
    variables_derives = "Debug, Clone"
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
    variables_derives = "Debug, Clone"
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
    variables_derives = "Debug, Clone"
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
            "profile": { "__typename": "User", "_id": "u1", "username": "anna", "displayName": "Anna", "organization": "o1", "defaultChatChannelId": "c1" }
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
        assert_eq!(v["operationName"], "CreateMessage");
    }
}
