//! Mock of the PaceMan services the bot calls: the ActiveRunsService websocket
//! feed (`/ws`, `/ws-aa`), the UserService profile and head endpoints, and the
//! live runs list used to warm player heads.
//!
//! A client whose `auth` header is wrong gets the text frame "Connection
//! refused." and a close. Every accepted client receives each pace as one JSON
//! text frame.

use std::{
    collections::HashMap,
    io::Cursor,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

pub const WS_KEY: &str = "e2e-ws-key";
/// The texture UserService reports for players without one in the feed.
pub const TEXTURE: &str = "6d3f2bd5ff0a41e2a5a1f4fbd1d8c01f6b5bd1e2f6c5e0b5d0e6a8a2b3c4d5e6";

#[derive(Default)]
struct Shared {
    clients: Vec<UnboundedSender<String>>,
    refused: usize,
    head_requests: usize,
}

#[derive(Clone)]
struct AppState(Arc<Mutex<Shared>>);

pub struct MockPaceman {
    addr: SocketAddr,
    state: AppState,
}

impl MockPaceman {
    pub async fn start() -> Self {
        let state = AppState(Default::default());
        let app = Router::new()
            .route("/ws", get(feed))
            .route("/ws-aa", get(feed))
            .route("/api/us/profiles", get(profiles))
            .route("/api/us/heads/:file", get(head))
            .route("/api/ars/liveruns", get(live_runs))
            .with_state(state.clone());
        let server =
            axum::Server::bind(&"127.0.0.1:0".parse().unwrap()).serve(app.into_make_service());
        let addr = server.local_addr();
        tokio::spawn(server);
        Self { addr, state }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn host(&self) -> String {
        self.addr.to_string()
    }

    /// The `/ws` feed; the AA bot reads `/ws-aa` instead.
    pub fn ws_url(&self) -> String {
        format!("ws://{}/ws", self.addr)
    }

    pub fn refused_connections(&self) -> usize {
        self.state.0.lock().unwrap().refused
    }

    pub fn head_requests(&self) -> usize {
        self.state.0.lock().unwrap().head_requests
    }

    pub async fn wait_for_client(&self, bot_log: &dyn Fn() -> String) {
        super::eventually(
            "the bot to join the PaceMan feed",
            Duration::from_secs(30),
            bot_log,
            || {
                let connected = self.client_count() > 0;
                async move { connected.then_some(()) }
            },
        )
        .await
    }

    /// Broadcasts one pace payload, as ActiveRunsService does on a new split.
    pub fn send(&self, payload: &Value) {
        let text = payload.to_string();
        let mut shared = self.state.0.lock().unwrap();
        shared.clients.retain(|c| c.send(text.clone()).is_ok());
        assert!(
            !shared.clients.is_empty(),
            "no bot is connected to the feed"
        );
    }

    /// Sends a frame that is not a pace, such as ActiveRunsService's refusal text.
    pub fn send_raw(&self, text: &str) {
        let mut shared = self.state.0.lock().unwrap();
        shared.clients.retain(|c| c.send(text.into()).is_ok());
    }

    /// Drops every feed connection, as a restart of ActiveRunsService would.
    pub fn disconnect_all(&self) {
        self.state.0.lock().unwrap().clients.clear();
    }

    pub fn client_count(&self) -> usize {
        let mut shared = self.state.0.lock().unwrap();
        shared.clients.retain(|c| !c.is_closed());
        shared.clients.len()
    }
}

async fn feed(ws: WebSocketUpgrade, headers: HeaderMap, State(state): State<AppState>) -> Response {
    let authorized = headers.get("auth").and_then(|v| v.to_str().ok()) == Some(WS_KEY);
    ws.on_upgrade(move |socket| serve_feed(socket, authorized, state))
}

async fn serve_feed(mut socket: WebSocket, authorized: bool, state: AppState) {
    if !authorized {
        state.0.lock().unwrap().refused += 1;
        let _ = socket
            .send(Message::Text("Connection refused.".into()))
            .await;
        let _ = socket.close().await;
        return;
    }
    let (tx, mut rx) = unbounded_channel();
    state.0.lock().unwrap().clients.push(tx);
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(text) => if socket.send(Message::Text(text)).await.is_err() { return },
                // Dropped by disconnect_all.
                None => { let _ = socket.close().await; return }
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => (),
            },
        }
    }
}

/// One active run of the requested version, with the fields the bot reads.
async fn live_runs(Query(query): Query<HashMap<String, String>>) -> Json<Value> {
    Json(json!([{
        "gameVersion": query.get("gameVersion"),
        "user": {"uuid": "e2e00000000000000000000000000001"},
    }]))
}

async fn profiles(Query(query): Query<HashMap<String, String>>) -> Json<Value> {
    let rows = query
        .get("ids")
        .map(|ids| ids.split(',').collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|id| json!({"id": id, "username": "e2e_runner", "texture": TEXTURE, "pending": false}))
        .collect();
    Json(Value::Array(rows))
}

async fn head(Path(file): Path<String>, State(state): State<AppState>) -> Response {
    let texture = file.strip_suffix(".png").unwrap_or_default();
    if !(40..=64).contains(&texture.len()) || !texture.bytes().all(|b| b.is_ascii_hexdigit()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    state.0.lock().unwrap().head_requests += 1;
    // An 8x8 face like UserService serves: a teal square with a dark border.
    let face = image::RgbImage::from_fn(8, 8, |x, y| {
        if x == 0 || y == 0 || x == 7 || y == 7 {
            image::Rgb([20, 40, 40])
        } else {
            image::Rgb([40, 190, 170])
        }
    });
    let mut png = Vec::new();
    face.write_to(&mut Cursor::new(&mut png), image::ImageOutputFormat::Png)
        .unwrap();
    ([(header::CONTENT_TYPE, "image/png")], png).into_response()
}
