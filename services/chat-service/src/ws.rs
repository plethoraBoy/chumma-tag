//! Chat WebSocket: authenticated upgrade, JSON client/server events and
//! real-time fan-out through the PostgreSQL-backed broadcast channel.

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures::{SinkExt, StreamExt};
use uuid::Uuid;

use chummatag_authentication::check_session;
use chummatag_contracts::{ChatClientEvent, ChatServerEvent};

use crate::AppState;

pub async fn upgrade(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return (StatusCode::UNAUTHORIZED, "missing bearer token").into_response();
    };
    ws.on_upgrade(move |socket| handle(socket, state, token))
}

/// WebSocket clients authenticate with the same `Authorization: Bearer`
/// header as every other call, so the token never lands in a URL or an access
/// log.
fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::to_string)
}

pub async fn handle(socket: WebSocket, state: AppState, token: String) {
    let claims = match state.tokens.validate_access(&token).await {
        Ok(claims) => claims,
        Err(err) => {
            tracing::debug!(error = %err, "chat ws rejected: bad token");
            return;
        }
    };
    let (Ok(user_id), Ok(session_id)) =
        (Uuid::parse_str(&claims.sub), Uuid::parse_str(&claims.sid))
    else {
        return;
    };
    if check_session(&state.pool, user_id, session_id)
        .await
        .is_err()
    {
        return;
    }

    let mut events = state.events.subscribe();
    let (mut sink, mut stream) = socket.split();

    let ready = serde_json::to_string(&ChatServerEvent::Ready { user_id }).unwrap_or_default();
    if sink.send(WsMessage::Text(ready.into())).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(WsMessage::Text(text))) => {
                        match serde_json::from_str::<ChatClientEvent>(&text) {
                            Ok(ChatClientEvent::Ping) => {
                                let payload = serde_json::to_string(&ChatServerEvent::Pong).unwrap_or_default();
                                if sink.send(WsMessage::Text(payload.into())).await.is_err() { break; }
                            }
                            Ok(ChatClientEvent::MarkRead { conversation_id, message_id }) => {
                                if let Err(err) = crate::handlers::mark_read_core(
                                    &state, conversation_id, user_id, message_id,
                                ).await {
                                    let payload = serde_json::to_string(
                                        &ChatServerEvent::Error { message: err.to_string() },
                                    ).unwrap_or_default();
                                    if sink.send(WsMessage::Text(payload.into())).await.is_err() { break; }
                                }
                            }
                            Err(_) => {
                                let payload = serde_json::to_string(
                                    &ChatServerEvent::Error { message: "invalid event".into() },
                                ).unwrap_or_default();
                                if sink.send(WsMessage::Text(payload.into())).await.is_err() { break; }
                            }
                        }
                    }
                    Some(Ok(WsMessage::Ping(payload))) => {
                        if sink.send(WsMessage::Pong(payload)).await.is_err() { break; }
                    }
                    Some(Ok(WsMessage::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
            event = events.recv() => {
                match event {
                    Ok(envelope) if envelope.recipients.contains(&user_id) => {
                        let text = serde_json::to_string(&envelope.event).unwrap_or_default();
                        if sink.send(WsMessage::Text(text.into())).await.is_err() { break; }
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }
    }
    tracing::debug!(%user_id, "chat ws disconnected");
}
