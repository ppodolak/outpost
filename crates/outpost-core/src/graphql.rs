//! GraphQL over HTTP with the user's Bearer token (ADR-0003). One retry after
//! a forced refresh when the server says the token is not accepted.

use serde_json::{Value, json};

use crate::config::Resolved;
use crate::{Error, Result, auth};

pub struct Api {
    http: reqwest::Client,
    resolved: Resolved,
}

fn is_unauthenticated(errors: &[Value]) -> bool {
    errors
        .iter()
        .any(|e| e.pointer("/extensions/code").and_then(Value::as_str) == Some("UNAUTHENTICATED"))
}

fn messages(errors: &[Value]) -> String {
    errors
        .iter()
        .map(|e| {
            e.get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error")
        })
        .collect::<Vec<_>>()
        .join("; ")
}

impl Api {
    pub fn new(http: reqwest::Client, resolved: Resolved) -> Self {
        Self { http, resolved }
    }

    pub fn resolved(&self) -> &Resolved {
        &self.resolved
    }

    pub fn endpoint(&self) -> String {
        format!(
            "{}/graphql",
            self.resolved.profile.api_url.trim_end_matches('/')
        )
    }

    /// Runs one operation and returns its `data`.
    pub async fn execute(&self, query: &str, variables: Value) -> Result<Value> {
        let body = json!({ "query": query, "variables": variables });
        for retry in [false, true] {
            let token = auth::access_token(&self.http, &self.resolved, retry).await?;
            let resp = self
                .http
                .post(self.endpoint())
                .bearer_auth(token)
                .json(&body)
                .send()
                .await?;
            let status = resp.status();
            if status == reqwest::StatusCode::UNAUTHORIZED {
                if retry {
                    break;
                }
                continue;
            }
            if status.is_server_error() {
                return Err(Error::Network(format!(
                    "{} answered {status}",
                    self.endpoint()
                )));
            }
            let mut answer: Value = resp.json().await?;
            if let Some(errors) = answer
                .get("errors")
                .and_then(Value::as_array)
                .filter(|e| !e.is_empty())
            {
                if is_unauthenticated(errors) && !retry {
                    continue;
                }
                return Err(Error::Server(messages(errors)));
            }
            return Ok(answer
                .get_mut("data")
                .map(Value::take)
                .unwrap_or(Value::Null));
        }
        Err(Error::NotSignedIn(format!(
            "the server refused the session for profile `{}`; run `outpost login`",
            self.resolved.name
        )))
    }
}
