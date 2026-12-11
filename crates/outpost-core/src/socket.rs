//! Minimal Socket.IO v4 client over a plain WebSocket (Engine.IO 4,
//! `transport=websocket` only, default namespace). Replaces `rust_socketio`,
//! whose dependency on native-tls rules out static musl builds (ADR-0002).
//!
//! Wire format, text frames only: Engine.IO type digit, then for type 4 a
//! Socket.IO packet: `0` connect, `1` disconnect, `2` event, `4` connect
//! error, `5` binary event.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::{Error, Result};

#[derive(Debug, PartialEq)]
pub enum Packet {
    Open {
        ping_interval: u64,
        ping_timeout: u64,
    },
    Ping,
    Close,
    Connected,
    ConnectError(String),
    Event {
        name: String,
        args: Vec<Value>,
    },
    Disconnect,
    Unsupported(String),
}

pub fn parse(text: &str) -> Packet {
    let (kind, rest) = text.split_at(text.len().min(1));
    match kind {
        "0" => {
            let v: Value = serde_json::from_str(rest).unwrap_or_default();
            Packet::Open {
                ping_interval: v["pingInterval"].as_u64().unwrap_or(25_000),
                ping_timeout: v["pingTimeout"].as_u64().unwrap_or(20_000),
            }
        }
        "1" => Packet::Close,
        "2" => Packet::Ping,
        "4" => parse_socketio(rest),
        _ => Packet::Unsupported(text.chars().take(40).collect()),
    }
}

fn parse_socketio(p: &str) -> Packet {
    let (kind, rest) = p.split_at(p.len().min(1));
    match kind {
        "0" => Packet::Connected,
        "1" => Packet::Disconnect,
        "4" => {
            let v: Value = serde_json::from_str(rest).unwrap_or_default();
            Packet::ConnectError(v["message"].as_str().unwrap_or(rest).to_owned())
        }
        "2" => {
            // An optional ack id (digits) precedes the JSON array.
            let json = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            match serde_json::from_str::<Vec<Value>>(json) {
                Ok(mut items) if items.first().is_some_and(Value::is_string) => {
                    let name = items.remove(0).as_str().unwrap_or_default().to_owned();
                    Packet::Event { name, args: items }
                }
                _ => Packet::Unsupported(p.chars().take(40).collect()),
            }
        }
        _ => Packet::Unsupported(p.chars().take(40).collect()),
    }
}

/// A Socket.IO event on the default namespace: `42["name",payload]`.
pub fn emit_frame(name: &str, payload: &Value) -> String {
    format!("42{}", json!([name, payload]))
}

pub fn socket_url(api_url: &str) -> String {
    let base = api_url.trim_end_matches('/');
    let ws = base
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);
    format!("{ws}/socket.io/?EIO=4&transport=websocket")
}

/// One connection: connects, authenticates, calls `on_event` for every event
/// until the server closes. Reconnecting (and resyncing) is the caller's job.
pub async fn run(
    api_url: &str,
    credential: &crate::auth::Credential,
    outgoing: &mut tokio::sync::mpsc::UnboundedReceiver<(String, Value)>,
    mut on_event: impl FnMut(&str, &[Value]),
) -> Result<()> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    let mut request = socket_url(api_url)
        .into_client_request()
        .map_err(|e| Error::Network(format!("socket address: {e}")))?;
    // A web session signs the handshake itself; a token goes in the connect packet.
    let auth = match credential {
        crate::auth::Credential::Cookie(c) => {
            let v = c.parse().map_err(|_| {
                Error::Config("unusable session cookie; run `outpost login`".into())
            })?;
            request.headers_mut().insert("cookie", v);
            json!({})
        }
        crate::auth::Credential::Bearer(t) => json!({ "token": t }),
    };
    let (mut ws, _) = tokio_tungstenite::connect_async(request)
        .await
        .map_err(|e| Error::Network(format!("socket connect: {e}")))?;
    let net = |e: tokio_tungstenite::tungstenite::Error| Error::Network(format!("socket: {e}"));

    // Until the open packet arrives, allow a generous wait.
    let mut silence = Duration::from_secs(30);
    let mut connected = false;
    loop {
        let frame = tokio::select! {
            frame = tokio::time::timeout(silence, ws.next()) => {
                frame.map_err(|_| Error::Network("socket: no ping from server".into()))?
            }
            // Client events (typing) wait until the namespace is connected.
            Some((name, payload)) = outgoing.recv(), if connected => {
                ws.send(Message::text(emit_frame(&name, &payload))).await.map_err(net)?;
                continue;
            }
        };
        let text = match frame {
            None | Some(Ok(Message::Close(_))) => return Ok(()),
            Some(Err(e)) => return Err(net(e)),
            Some(Ok(Message::Text(t))) => t,
            Some(Ok(_)) => continue,
        };
        match parse(text.as_str()) {
            Packet::Open {
                ping_interval,
                ping_timeout,
            } => {
                silence = Duration::from_millis(ping_interval + ping_timeout);
                let connect = format!("40{auth}");
                ws.send(Message::text(connect)).await.map_err(net)?;
            }
            Packet::Ping => ws.send(Message::text("3")).await.map_err(net)?,
            Packet::Connected => {
                connected = true;
                tracing::info!("socket connected");
            }
            Packet::ConnectError(msg) => {
                return Err(if msg.to_ascii_lowercase().contains("token") {
                    Error::NotSignedIn(format!("socket refused the session: {msg}"))
                } else {
                    Error::Server(format!("socket refused the connection: {msg}"))
                });
            }
            Packet::Event { name, args } => on_event(&name, &args),
            Packet::Close | Packet::Disconnect => return Ok(()),
            // ponytail: binary events (attachments over the socket) are not decoded; add when a feature needs them.
            Packet::Unsupported(head) => tracing::warn!("socket: unsupported packet {head:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_packets() {
        assert_eq!(
            parse(r#"0{"sid":"x","pingInterval":25000,"pingTimeout":5000}"#),
            Packet::Open {
                ping_interval: 25000,
                ping_timeout: 5000
            }
        );
        assert_eq!(parse("2"), Packet::Ping);
        assert_eq!(parse(r#"40{"sid":"y"}"#), Packet::Connected);
        assert_eq!(
            parse(r#"44{"message":"Invalid token"}"#),
            Packet::ConnectError("Invalid token".into())
        );
        assert_eq!(
            parse(r#"42["message:new",{"id":1}]"#),
            Packet::Event {
                name: "message:new".into(),
                args: vec![json!({"id":1})]
            }
        );
        assert_eq!(
            parse(r#"4212["typing",1,2]"#),
            Packet::Event {
                name: "typing".into(),
                args: vec![json!(1), json!(2)]
            }
        );
        assert!(matches!(
            parse("451-[\"x\",{\"_placeholder\":true}]"),
            Packet::Unsupported(_)
        ));
        assert_eq!(parse(""), Packet::Unsupported(String::new()));
    }

    #[test]
    fn emit_frames() {
        assert_eq!(
            emit_frame("typing_update", &json!({"isTyping": true})),
            r#"42["typing_update",{"isTyping":true}]"#
        );
    }

    #[test]
    fn socket_url_from_api_url() {
        assert_eq!(
            socket_url("https://api.example/"),
            "wss://api.example/socket.io/?EIO=4&transport=websocket"
        );
        assert_eq!(
            socket_url("http://localhost:4000"),
            "ws://localhost:4000/socket.io/?EIO=4&transport=websocket"
        );
    }
}
