//! Discord's gateway: HELLO, IDENTIFY, READY then GUILD_CREATE, heartbeats,
//! presence updates and dispatches. A RESUME gets INVALID_SESSION, so the
//! client identifies again and receives a fresh READY.

use axum::{
    extract::{
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
        State,
    },
    response::Response,
};
use serde_json::{json, Value};
use tokio::sync::mpsc::unbounded_channel;

use super::{current_user, gateway_event_error, Shared, APP_ID, BOT_TOKEN};

pub(super) async fn upgrade(ws: WebSocketUpgrade, State(world): State<Shared>) -> Response {
    ws.on_upgrade(move |socket| session(socket, world))
}

fn note(world: &Shared, line: String) {
    world.lock().unwrap().gateway_log.push(line);
}

async fn send(socket: &mut WebSocket, world: &Shared, frame: Value) -> bool {
    note(
        world,
        format!(
            "-> op {} {}",
            frame["op"],
            frame["t"].as_str().unwrap_or("")
        ),
    );
    socket.send(Message::Text(frame.to_string())).await.is_ok()
}

async fn session(mut socket: WebSocket, world: Shared) {
    if !send(
        &mut socket,
        &world,
        json!({"op": 10, "d": {"heartbeat_interval": 41250}}),
    )
    .await
    {
        return;
    }
    let (tx, mut rx) = unbounded_channel::<(String, Value)>();
    let mut tx = Some(tx);
    let mut seq = 0u64;
    loop {
        tokio::select! {
            out = rx.recv(), if tx.is_none() => {
                let Some((event, data)) = out else {
                    // MockDiscord::drop_gateway: close like a Discord restart.
                    let _ = socket.send(Message::Close(Some(CloseFrame { code: 4000, reason: "mock restart".into() }))).await;
                    return;
                };
                seq += 1;
                if !send(&mut socket, &world, json!({"op": 0, "s": seq, "t": event, "d": data})).await { return }
            }
            incoming = socket.recv() => {
                let text = match incoming {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Binary(bytes))) => String::from_utf8_lossy(&bytes).into_owned(),
                    Some(Ok(Message::Close(frame))) => { note(&world, format!("<- close {frame:?}")); return }
                    None | Some(Err(_)) => { note(&world, "<- connection lost".into()); return }
                    Some(Ok(_)) => continue,
                };
                let Ok(frame) = serde_json::from_str::<Value>(&text) else {
                    note(&world, format!("<- unparseable {text:?}"));
                    continue
                };
                note(&world, format!("<- op {}", frame["op"]));
                match frame["op"].as_u64() {
                    // HEARTBEAT gets HEARTBEAT_ACK; RESUME gets INVALID_SESSION.
                    Some(op @ (1 | 6)) => {
                        let reply = if op == 1 { json!({"op": 11}) } else { json!({"op": 9, "d": false}) };
                        if !send(&mut socket, &world, reply).await { return }
                    }
                    Some(2) => {
                        let token = frame["d"]["token"].as_str().unwrap_or_default();
                        if token.trim_start_matches("Bot ") != BOT_TOKEN {
                            note(&world, "-> close 4004 (wrong token)".into());
                            let _ = socket.send(Message::Close(Some(CloseFrame { code: 4004, reason: "Authentication failed.".into() }))).await;
                            return;
                        }
                        let guilds: Vec<Value> = {
                            let w = world.lock().unwrap();
                            w.guilds.iter().filter(|g| g.joined).map(|g| json!({"id": g.id, "unavailable": true})).collect()
                        };
                        let ready = json!({
                            "v": 10, "user": current_user(),
                            "guilds": guilds,
                            "session_id": format!("e2e-session-{seq}"),
                            "resume_gateway_url": "ws://127.0.0.1/gateway",
                            "shard": [0, 1], "application": {"id": APP_ID, "flags": 0},
                            "private_channels": [], "presences": [], "_trace": ["e2e-mock"]
                        });
                        let mut events = vec![("READY", ready)];
                        {
                            let mut w = world.lock().unwrap();
                            w.intents = frame["d"]["intents"].as_u64().unwrap_or(0);
                            if let Some(tx) = tx.take() { w.sessions.push(tx) }
                            events.extend(w.guilds.iter().filter(|g| g.joined).map(|g| ("GUILD_CREATE", g.to_json())));
                        }
                        for (event, data) in &events {
                            if let Some(err) = gateway_event_error(event, data) {
                                let mut w = world.lock().unwrap();
                                w.gateway_log.push(err.clone());
                                w.violations.push(err);
                                return;
                            }
                        }
                        for (event, data) in events {
                            seq += 1;
                            if !send(&mut socket, &world, json!({"op": 0, "s": seq, "t": event, "d": data})).await { return }
                        }
                    }
                    Some(3) => world.lock().unwrap().presences.push(frame["d"].clone()),
                    _ => (),
                }
            }
        }
    }
}
