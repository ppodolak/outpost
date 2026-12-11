//! GraphQL over HTTP with the user's Bearer token (ADR-0003). One retry after
//! a forced refresh when the server says the token is not accepted.

use serde_json::{Value, json};

use crate::config::Resolved;
use crate::{Error, Result, auth};

#[derive(Clone)]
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

    /// Runs one raw operation and returns its `data`.
    pub async fn execute(&self, query: &str, variables: Value) -> Result<Value> {
        self.send(json!({ "query": query, "variables": variables }), &[])
            .await
    }

    /// Runs a generated operation (`crate::ops`) and returns its `data`.
    pub async fn run<Q: graphql_client::GraphQLQuery>(
        &self,
        variables: Q::Variables,
    ) -> Result<Value> {
        let body =
            serde_json::to_value(Q::build_query(variables)).map_err(|e| Error::Other(e.into()))?;
        self.send(body, &[]).await
    }

    /// Like `run`, uploading `files` into the `attachments` variable using
    /// the GraphQL multipart request spec.
    pub async fn run_with_files<Q: graphql_client::GraphQLQuery>(
        &self,
        variables: Q::Variables,
        files: &[std::path::PathBuf],
    ) -> Result<Value> {
        let mut body =
            serde_json::to_value(Q::build_query(variables)).map_err(|e| Error::Other(e.into()))?;
        if !files.is_empty() {
            body["variables"]["attachments"] = Value::Array(vec![Value::Null; files.len()]);
        }
        self.send(body, files).await
    }

    /// The session cookie or bearer token requests are signed with.
    pub async fn credential(&self, force_refresh: bool) -> Result<auth::Credential> {
        auth::credential(&self.http, &self.resolved, force_refresh).await
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    async fn send(&self, body: Value, files: &[std::path::PathBuf]) -> Result<Value> {
        for retry in [false, true] {
            let cred = self.credential(retry).await?;
            let req = cred.apply(self.http.post(self.endpoint()));
            let req = if files.is_empty() {
                req.json(&body)
            } else {
                req.multipart(multipart(&body, files).await?)
            };
            let resp = req.send().await?;
            // A web session rolls: keep what the server sends back.
            if matches!(cred, auth::Credential::Cookie(_)) {
                auth::store_session_cookies(&self.resolved, &resp).await?;
            }
            let status = resp.status();
            if status == reqwest::StatusCode::UNAUTHORIZED {
                if retry {
                    break;
                }
                continue;
            }
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                let wait = resp
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .map(|s| format!(" in {s} s"))
                    .unwrap_or_else(|| " in a minute".into());
                return Err(Error::Network(format!(
                    "Inbox is limiting requests (too many in a short time); try again{wait}"
                )));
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

async fn multipart(body: &Value, files: &[std::path::PathBuf]) -> Result<reqwest::multipart::Form> {
    let map: serde_json::Map<String, Value> = (0..files.len())
        .map(|i| (i.to_string(), json!([format!("variables.attachments.{i}")])))
        .collect();
    let mut form = reqwest::multipart::Form::new()
        .text("operations", body.to_string())
        .text("map", Value::Object(map).to_string());
    for (i, path) in files.iter().enumerate() {
        let bytes = tokio::fs::read(path).await?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".into());
        let mime = crate::model::mime_for(&name);
        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(name)
            .mime_str(mime)
            .map_err(|e| Error::Other(e.into()))?;
        form = form.part(i.to_string(), part);
    }
    Ok(form)
}
