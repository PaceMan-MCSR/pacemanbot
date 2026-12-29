//! Mock of the PaceMan services the bot calls: the ActiveRunsService websocket
//! feed (`/ws`, `/ws-aa`), the UserService profile and head endpoints, and the
//! live runs list used to warm player heads.
//!
//! A client whose `auth` header is wrong gets the text frame "Connection
//! refused." and a close. Every accepted client receives each pace as one JSON
//! text frame. Every HTTP request, including each feed connection attempt, is
//! logged with its arrival time. Tests can refuse the feed, script profiles
//! and break any HTTP endpoint with [`MockPaceman::set_fault`].

use std::{
    collections::HashMap,
    io::Cursor,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, Query, State,
    },
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

pub const WS_KEY: &str = "e2e-ws-key";
/// The texture UserService reports for players without one in the feed.
pub const TEXTURE: &str = "6d3f2bd5ff0a41e2a5a1f4fbd1d8c01f6b5bd1e2f6c5e0b5d0e6a8a2b3c4d5e6";
/// The runner in the live runs list and in every fixture.
pub const RUNNER_UUID: &str = "e2e00000000000000000000000000001";

/// An HTTP endpoint of the mock that a test can break.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Endpoint {
    LiveRuns,
    Profiles,
    Heads,
}

/// How a broken endpoint answers.
#[derive(Clone, Debug)]
pub enum Fault {
    /// This status with an empty body.
    Status(u16),
    /// The normal answer, after this long.
    Delay(Duration),
    /// 200 with this content type and body.
    Body(&'static str, Vec<u8>),
}

/// One HTTP request the bot made to the mock.
#[derive(Clone, Debug)]
pub struct PacemanRequest {
    pub path: String,
    pub query: String,
    pub at: Instant,
}

#[derive(Default)]
struct Shared {
    clients: Vec<UnboundedSender<Message>>,
    refused: usize,
    refuse_feed: Option<u16>,
    requests: Vec<PacemanRequest>,
    faults: HashMap<Endpoint, Fault>,
    profiles: HashMap<String, (Option<String>, bool)>,
}

#[derive(Clone)]
struct AppState(Arc<Mutex<Shared>>);

impl AppState {
    fn note(&self, uri: &Uri) {
        self.0.lock().unwrap().requests.push(PacemanRequest {
            path: uri.path().into(),
            query: uri.query().unwrap_or_default().into(),
            at: Instant::now(),
        });
    }

    /// The fault's early answer, if the endpoint is broken; waits out a delay.
    async fn fault(&self, endpoint: Endpoint) -> Option<Response> {
        let fault = self.0.lock().unwrap().faults.get(&endpoint).cloned();
        match fault? {
            Fault::Status(status) => Some(StatusCode::from_u16(status).unwrap().into_response()),
            Fault::Delay(delay) => {
                tokio::time::sleep(delay).await;
                None
            }
            Fault::Body(content_type, bytes) => {
                Some(([(header::CONTENT_TYPE, content_type)], bytes).into_response())
            }
        }
    }
}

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

    /// Head PNG downloads, including failed ones.
    pub fn head_requests(&self) -> usize {
        self.requests_to("/api/us/heads/").len()
    }

    /// Every request so far, oldest first; feed connection attempts are
    /// requests to [`MockPaceman::ws_url`]'s path.
    pub fn requests(&self) -> Vec<PacemanRequest> {
        self.state.0.lock().unwrap().requests.clone()
    }

    /// Requests whose path starts with `prefix`, such as `/ws` or `/api/us/profiles`.
    pub fn requests_to(&self, prefix: &str) -> Vec<PacemanRequest> {
        let mut requests = self.requests();
        requests.retain(|r| r.path.starts_with(prefix));
        requests
    }

    /// Answers feed upgrades with this HTTP status instead of accepting them
    /// (`None` accepts again). Open connections stay open.
    pub fn refuse_feed(&self, status: Option<u16>) {
        self.state.0.lock().unwrap().refuse_feed = status;
    }

    /// Breaks an endpoint (`None` repairs it).
    pub fn set_fault(&self, endpoint: Endpoint, fault: Option<Fault>) {
        let mut shared = self.state.0.lock().unwrap();
        match fault {
            Some(fault) => shared.faults.insert(endpoint, fault),
            None => shared.faults.remove(&endpoint),
        };
    }

    /// What UserService reports for one player. By default every player has
    /// [`TEXTURE`] and is not pending.
    pub fn set_profile(&self, uuid: &str, texture: Option<&str>, pending: bool) {
        self.state
            .0
            .lock()
            .unwrap()
            .profiles
            .insert(uuid.into(), (texture.map(str::to_owned), pending));
    }

    /// Broadcasts one pace payload, as ActiveRunsService does on a new split.
    pub fn send(&self, payload: &Value) {
        let mut shared = self.state.0.lock().unwrap();
        shared
            .clients
            .retain(|c| c.send(Message::Text(payload.to_string())).is_ok());
        assert!(
            !shared.clients.is_empty(),
            "no bot is connected to the feed"
        );
    }

    /// Sends a frame that is not a pace, such as ActiveRunsService's refusal text.
    pub fn send_raw(&self, text: &str) {
        self.broadcast(Message::Text(text.into()));
    }

    /// Sends a pace as a binary frame holding its JSON bytes.
    pub fn send_binary(&self, payload: &Value) {
        self.broadcast(Message::Binary(payload.to_string().into_bytes()));
    }

    /// Sends an empty ping control frame.
    pub fn send_ping(&self) {
        self.broadcast(Message::Ping(Vec::new()));
    }

    fn broadcast(&self, message: Message) {
        let mut shared = self.state.0.lock().unwrap();
        shared.clients.retain(|c| c.send(message.clone()).is_ok());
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

/// The inner colour of the face the mock serves for a texture: its first
/// three bytes, so each texture has its own face.
pub fn face_color(texture: &str) -> [u8; 3] {
    let byte = |i: usize| u8::from_str_radix(&texture[i * 2..i * 2 + 2], 16).unwrap();
    [byte(0), byte(1), byte(2)]
}

/// Whether a pace card PNG shows the mock's face for `texture`: the face is
/// drawn scaled up, so its colour covers a large block of pixels.
pub fn card_shows_face(png: &[u8], texture: &str) -> bool {
    let card = image::load_from_memory(png).expect("a PNG").into_rgb8();
    let color = face_color(texture);
    card.pixels().filter(|p| p.0 == color).count() > 1000
}

async fn feed(
    ws: WebSocketUpgrade,
    headers: HeaderMap,
    uri: Uri,
    State(state): State<AppState>,
) -> Response {
    state.note(&uri);
    if let Some(status) = state.0.lock().unwrap().refuse_feed {
        return StatusCode::from_u16(status).unwrap().into_response();
    }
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
                Some(message) => if socket.send(message).await.is_err() { return },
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
async fn live_runs(
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> Response {
    state.note(&uri);
    if let Some(response) = state.fault(Endpoint::LiveRuns).await {
        return response;
    }
    Json(json!([{
        "gameVersion": query.get("gameVersion"),
        "user": {"uuid": RUNNER_UUID},
    }]))
    .into_response()
}

async fn profiles(
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
    State(state): State<AppState>,
) -> Response {
    state.note(&uri);
    if let Some(response) = state.fault(Endpoint::Profiles).await {
        return response;
    }
    let scripted = state.0.lock().unwrap().profiles.clone();
    let rows = query
        .get("ids")
        .map(|ids| ids.split(',').collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|id| {
            let (texture, pending) = scripted
                .get(id)
                .cloned()
                .unwrap_or((Some(TEXTURE.into()), false));
            json!({"id": id, "username": "e2e_runner", "texture": texture, "pending": pending})
        })
        .collect();
    Json(Value::Array(rows)).into_response()
}

async fn head(uri: Uri, Path(file): Path<String>, State(state): State<AppState>) -> Response {
    state.note(&uri);
    let texture = file.strip_suffix(".png").unwrap_or_default();
    if !(40..=64).contains(&texture.len()) || !texture.bytes().all(|b| b.is_ascii_hexdigit()) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Some(response) = state.fault(Endpoint::Heads).await {
        return response;
    }
    // An 8x8 face like UserService serves: a coloured square with a dark border.
    let color = image::Rgb(face_color(texture));
    let face = image::RgbImage::from_fn(8, 8, |x, y| {
        if x == 0 || y == 0 || x == 7 || y == 7 {
            image::Rgb([20, 40, 40])
        } else {
            color
        }
    });
    let mut png = Vec::new();
    face.write_to(&mut Cursor::new(&mut png), image::ImageOutputFormat::Png)
        .unwrap();
    ([(header::CONTENT_TYPE, "image/png")], png).into_response()
}
