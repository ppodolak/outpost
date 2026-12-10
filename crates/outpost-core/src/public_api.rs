//! Forwarding and new email through Inbox's public /v1 API and its official
//! SDK (ADR-0019). The app API has neither; /v1 needs an organization API key
//! and acts as the user who created it.

use elasticemail_inbox::apis::{configuration::Configuration, inboxes_api, messages_api};
use elasticemail_inbox::models;

use crate::config::Resolved;
use crate::{Error, Result};

async fn api_key(resolved: &Resolved) -> Result<String> {
    if let Some(k) = std::env::var("OUTPOST_API_KEY")
        .ok()
        .filter(|k| !k.is_empty())
    {
        return Ok(k);
    }
    let argv = resolved.profile.api_key_command.as_ref().ok_or_else(|| {
        Error::Config(
            "forwarding and new email need an Inbox API key (Settings → API keys): set OUTPOST_API_KEY \
             or `api_key_command` in the profile"
                .into(),
        )
    })?;
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| Error::Config("api_key_command is empty".into()))?;
    let out = tokio::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit())
        .output()
        .await
        .map_err(|e| Error::Config(format!("api_key_command `{program}`: {e}")))?;
    let key = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || key.is_empty() {
        return Err(Error::Config(format!(
            "api_key_command `{program}` gave no key ({})",
            out.status
        )));
    }
    Ok(key)
}

async fn config(resolved: &Resolved) -> Result<Configuration> {
    Ok(Configuration {
        base_path: format!("{}/v1", resolved.profile.api_url.trim_end_matches('/')),
        user_agent: Some(concat!("outpost/", env!("CARGO_PKG_VERSION")).into()),
        bearer_access_token: Some(api_key(resolved).await?),
        ..Configuration::default()
    })
}

fn sdk_err<T>(e: elasticemail_inbox::apis::Error<T>) -> Error {
    match e {
        elasticemail_inbox::apis::Error::ResponseError(r) => {
            // Problem JSON: prefer its `detail`/`title` over the whole body.
            let v: serde_json::Value = serde_json::from_str(&r.content).unwrap_or_default();
            let msg = v["detail"]
                .as_str()
                .or(v["title"].as_str())
                .unwrap_or(&r.content)
                .to_owned();
            Error::Server(format!("Inbox API {}: {msg}", r.status))
        }
        other => Error::Server(other.to_string()),
    }
}

/// Recipients of a new or forwarded email.
#[derive(Debug, Default, Clone)]
pub struct To {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
}

fn opt(v: &[String]) -> Option<Vec<String>> {
    (!v.is_empty()).then(|| v.to_vec())
}

/// Forwards a help desk message; returns the new message's conversation id.
pub async fn forward(
    resolved: &Resolved,
    message_id: &str,
    to: &To,
    comment: Option<String>,
) -> Result<String> {
    let cfg = config(resolved).await?;
    let req = models::ForwardMessageRequest {
        to: to.to.clone(),
        cc: opt(&to.cc),
        bcc: opt(&to.bcc),
        comment,
        include_attachments: Some(true),
        ..Default::default()
    };
    let r = messages_api::forward_message(&cfg, message_id, req, None)
        .await
        .map_err(sdk_err)?;
    Ok(r.data.conversation_id)
}

/// Sends a new email from one of the organization's inboxes, named by its
/// address or id; returns the new conversation id.
pub async fn send(
    resolved: &Resolved,
    from: &str,
    to: &To,
    subject: &str,
    text: &str,
) -> Result<String> {
    let cfg = config(resolved).await?;
    let inboxes = inboxes_api::list_inboxes(&cfg, None, Some(100), None)
        .await
        .map_err(sdk_err)?
        .data;
    let inbox = inboxes
        .iter()
        .find(|i| i.id == from || i.email_address.eq_ignore_ascii_case(from))
        .ok_or_else(|| {
            let known: Vec<&str> = inboxes.iter().map(|i| i.email_address.as_str()).collect();
            Error::Config(format!("no inbox `{from}`; inboxes: {}", known.join(", ")))
        })?;
    let req = models::SendEmailRequest {
        to: to.to.clone(),
        cc: opt(&to.cc),
        bcc: opt(&to.bcc),
        subject: subject.to_owned(),
        text: Some(text.to_owned()),
        ..Default::default()
    };
    let r = messages_api::send_email(&cfg, &inbox.id, req, None)
        .await
        .map_err(sdk_err)?;
    Ok(r.data.conversation_id)
}
