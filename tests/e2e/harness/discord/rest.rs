//! Discord's REST API for the routes the bot uses. Responses follow the
//! shapes in Discord's docs; side effects reach the gateway as Discord would
//! send them, such as GUILD_ROLE_CREATE after creating a role.

use std::net::SocketAddr;

use axum::{
    body::{Body as AxumBody, Bytes},
    extract::{FromRequest, Multipart},
    http::{header, Request as HttpRequest, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use serde_json::{json, Value};

use super::{
    gateway, user,
    validate::{self, Body, Upload},
    Guild, Request, Shared, World, APP_ID, BOT_ID, BOT_TOKEN,
};

const V2: u64 = 1 << 15;

pub(super) async fn serve(world: Shared) -> SocketAddr {
    let app = Router::new()
        .route("/gateway", get(gateway::upgrade))
        .fallback(handle)
        .with_state(world);
    let server = axum::Server::bind(&"127.0.0.1:0".parse().unwrap()).serve(app.into_make_service());
    let addr = server.local_addr();
    tokio::spawn(server);
    addr
}

async fn read_body(req: HttpRequest<AxumBody>) -> Body {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    if content_type.starts_with("multipart/form-data") {
        let mut form = Multipart::from_request(req, &()).await.expect("multipart");
        let mut payload_json = None;
        let mut files = vec![];
        while let Some(field) = form.next_field().await.expect("multipart field") {
            let name = field.name().unwrap_or_default().to_owned();
            let filename = field.file_name().map(str::to_owned);
            let content_type = field.content_type().map(str::to_owned);
            let bytes = field.bytes().await.expect("multipart bytes").to_vec();
            match filename {
                None if name == "payload_json" => {
                    payload_json = Some(serde_json::from_slice(&bytes).expect("payload_json"))
                }
                _ => files.push(Upload {
                    field: name,
                    filename: filename.unwrap_or_default(),
                    content_type,
                    bytes,
                }),
            }
        }
        return Body::Multipart {
            payload_json,
            files,
        };
    }
    let bytes = Bytes::from_request(req, &()).await.unwrap_or_default();
    if bytes.is_empty() {
        Body::Empty
    } else {
        Body::Json(
            serde_json::from_slice(&bytes).unwrap_or_else(
                |_| json!({"__unparseable_body__": String::from_utf8_lossy(&bytes)}),
            ),
        )
    }
}

fn error(status: u16, code: u64) -> (StatusCode, Value) {
    (
        StatusCode::from_u16(status).unwrap(),
        json!({"code": code, "message": super::error_message(status, code)}),
    )
}

async fn handle(
    axum::extract::State(world): axum::extract::State<Shared>,
    req: HttpRequest<AxumBody>,
) -> Response {
    let method = req.method().to_string();
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or_default().to_owned();
    let authorized = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        == Some(&format!("Bot {BOT_TOKEN}"));
    let body = read_body(req).await;

    let mut w = world.lock().unwrap();
    let ctx_roles = w.role_ids();
    let existing = existing_attachments(&w, &method, &path);
    let mut violations = validate::check(
        &method,
        &path,
        &body,
        &validate::Context {
            role_ids: &ctx_roles,
            existing_attachments: existing.as_deref(),
        },
    );
    let broke_contract = !violations.is_empty();
    // Interaction webhooks authenticate with their token, not the bot token.
    if !authorized && !path.contains("/webhooks/") && !path.contains("/interactions/") {
        violations.push("missing or wrong `Authorization: Bot <token>` header".into());
    }

    let (status, response) =
        if !authorized && !path.contains("/webhooks/") && !path.contains("/interactions/") {
            error(401, 0)
        } else {
            match path.strip_prefix("/api/v10/") {
                Some(rest) => {
                    let mut fired = None;
                    for fault in &mut w.faults {
                        if fault.fires(&method, rest) && fired.is_none() {
                            fired = Some((fault.status, fault.code));
                        }
                    }
                    if let Some((status, code)) = fired {
                        error(status, code)
                    } else if w.strict && broke_contract {
                        let (status, mut body) = error(400, 50035);
                        body["errors"] = json!({});
                        (status, body)
                    } else {
                        let segments: Vec<&str> = rest.split('/').collect();
                        let (status, response) = route(&mut w, &method, &segments, &query, &body);
                        if status == StatusCode::NOT_FOUND && response["code"] == 0 {
                            violations.push("the mock does not implement this route".into());
                        }
                        (status, response)
                    }
                }
                None => {
                    violations.push("the mock does not implement this route".into());
                    error(404, 0)
                }
            }
        };
    w.violations.extend(violations);
    w.requests.push(Request {
        method,
        path,
        status: status.as_u16(),
    });
    drop(w);
    if status == StatusCode::NO_CONTENT {
        return status.into_response();
    }
    (status, Json(response)).into_response()
}

/// Filenames on the message a PATCH edits, so `attachment://` can refer to them.
fn existing_attachments(w: &World, method: &str, path: &str) -> Option<Vec<String>> {
    if method != "PATCH" {
        return Some(vec![]);
    }
    let segments: Vec<&str> = path.split('/').collect();
    let message = match segments.as_slice() {
        ["", "api", "v10", "channels", c, "messages", m] => find_message(w, c, m),
        ["", "api", "v10", "webhooks", _, token, "messages", "@original"] => {
            w.interactions.get(*token).and_then(|i| i.original.as_ref())
        }
        _ => None,
    };
    message.map(|m| {
        m["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| a["filename"].as_str().unwrap_or_default().to_owned())
            .collect()
    })
}

fn find_message<'a>(w: &'a World, channel: &str, id: &str) -> Option<&'a Value> {
    w.messages.get(channel)?.iter().find(|m| m["id"] == id)
}

fn payload(body: &Body) -> Value {
    match body {
        Body::Json(v) => v.clone(),
        Body::Multipart { payload_json, .. } => payload_json.clone().unwrap_or(json!({})),
        Body::Empty => json!({}),
    }
}

fn uploads(body: &Body) -> &[Upload] {
    match body {
        Body::Multipart { files, .. } => files,
        _ => &[],
    }
}

/// Why the bot cannot reach a guild, if it cannot.
fn guild_error(w: &World, g: &str) -> Option<(StatusCode, Value)> {
    match w.guild(g) {
        None => Some(error(404, 10004)),
        Some(guild) if !guild.joined => Some(error(403, 50001)),
        Some(_) => None,
    }
}

/// Why the bot cannot reach a channel, if it cannot.
fn channel_error(w: &World, c: &str) -> Option<(StatusCode, Value)> {
    match w.channel_guild(c) {
        None => Some(error(404, 10003)),
        Some(guild) if !guild.joined => Some(error(403, 50001)),
        Some(_) => None,
    }
}

/// Removes a role from a guild and from every member holding it.
pub(super) fn remove_role(guild: &mut Guild, id: &str) {
    guild.roles.retain(|role| role["id"] != id);
    for m in &mut guild.members {
        if let Some(roles) = m["roles"].as_array_mut() {
            roles.retain(|r| r != id);
        }
    }
}

fn route(
    w: &mut World,
    method: &str,
    segments: &[&str],
    query: &str,
    body: &Body,
) -> (StatusCode, Value) {
    let ok = |v: Value| (StatusCode::OK, v);
    let no_content = || (StatusCode::NO_CONTENT, Value::Null);
    if let ["guilds", g, ..] | ["applications", _, "guilds", g, ..] = segments {
        if let Some(e) = guild_error(w, g) {
            return e;
        }
    }
    if let ["channels", c, ..] = segments {
        if let Some(e) = channel_error(w, c) {
            return e;
        }
    }
    match (method, segments) {
        ("GET", ["gateway"]) => ok(json!({"url": format!("ws://{}/gateway", w.addr)})),
        ("GET", ["gateway", "bot"]) => ok(json!({
            "url": format!("ws://{}/gateway", w.addr),
            "shards": 1,
            "session_start_limit": {"total": 1000, "remaining": 999, "reset_after": 0, "max_concurrency": 1}
        })),
        ("GET", ["users", "@me"]) => ok(super::current_user()),
        ("GET", ["oauth2", "applications", "@me"]) => ok(json!({
            "id": APP_ID, "name": "PaceManBot", "icon": null, "description": "",
            "bot_public": true, "bot_require_code_grant": false, "verify_key": "",
            "owner": user(super::OWNER_ID, "owner", false), "team": null, "flags": 0
        })),
        ("PUT", ["applications", app, "guilds", g, "commands"]) if *app == APP_ID => {
            let commands: Vec<Value> = payload(body)
                .as_array()
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|mut c| {
                    c["id"] = json!(w.snowflake());
                    c["application_id"] = json!(APP_ID);
                    c["guild_id"] = json!(g);
                    c["version"] = json!(w.snowflake());
                    c["type"] = c.get("type").cloned().unwrap_or(json!(1));
                    c["default_member_permissions"] = c
                        .get("default_member_permissions")
                        .cloned()
                        .unwrap_or(Value::Null);
                    c["nsfw"] = json!(false);
                    c
                })
                .collect();
            w.guild_mut(g).unwrap().commands = commands.clone();
            ok(Value::Array(commands))
        }
        ("GET", ["guilds", g, "roles"]) => ok(Value::Array(w.guild(g).unwrap().roles.clone())),
        ("POST", ["guilds", g, "roles"]) => {
            let p = payload(body);
            let mut role = w.new_role(p["name"].as_str().unwrap_or("new role"), 0);
            if let Some(color) = p["color"].as_u64() {
                role["color"] = json!(color);
                role["colors"]["primary_color"] = json!(color);
            }
            for key in ["hoist", "mentionable"] {
                if let Some(v) = p[key].as_bool() {
                    role[key] = json!(v);
                }
            }
            w.guild_mut(g).unwrap().add_role(role.clone());
            w.dispatch("GUILD_ROLE_CREATE", json!({"guild_id": g, "role": role}));
            ok(role)
        }
        ("DELETE", ["guilds", g, "roles", r]) => {
            let guild = w.guild_mut(g).unwrap();
            if guild.role(r).is_none() {
                return error(404, 10011);
            }
            // Permissions, "Permission Hierarchy": only roles below the bot's highest.
            if !guild.below_bot(r) {
                return error(403, 50013);
            }
            remove_role(guild, r);
            w.dispatch("GUILD_ROLE_DELETE", json!({"guild_id": g, "role_id": r}));
            no_content()
        }
        ("GET", ["guilds", g, "channels"]) => {
            ok(Value::Array(w.guild(g).unwrap().channels.clone()))
        }
        ("GET", ["guilds", g, "members", u]) => match w.guild(g).unwrap().member(u) {
            Some(m) => ok(m.clone()),
            None => error(404, 10007),
        },
        ("PATCH", ["guilds", g, "members", u]) => {
            let p = payload(body);
            let guild = w.guild_mut(g).unwrap();
            let Some(old) = guild.member(u).map(|m| m["roles"].clone()) else {
                return error(404, 10007);
            };
            if let Some(roles) = p.get("roles").and_then(Value::as_array) {
                // Snowflakes may arrive as numbers; Discord stores and returns strings.
                let roles: Vec<Value> = roles
                    .iter()
                    .map(|r| json!(r.as_str().map_or_else(|| r.to_string(), str::to_owned)))
                    .collect();
                let old = old.as_array().unwrap();
                let changed = roles
                    .iter()
                    .filter(|r| !old.contains(r))
                    .chain(old.iter().filter(|r| !roles.contains(r)));
                // Permissions, "Permission Hierarchy": the bot grants only roles below its highest.
                for r in changed {
                    if !guild.below_bot(r.as_str().unwrap_or_default()) {
                        return error(403, 50013);
                    }
                }
                guild.member_mut(u).unwrap()["roles"] = json!(roles);
            }
            let m = guild.member(u).unwrap().clone();
            member_update(w, g, &m);
            ok(m)
        }
        (op @ ("PUT" | "DELETE"), ["guilds", g, "members", u, "roles", r]) => {
            let guild = w.guild_mut(g).unwrap();
            if guild.role(r).is_none() {
                return error(404, 10011);
            }
            if guild.member(u).is_none() {
                return error(404, 10007);
            }
            // Permissions, "Permission Hierarchy": the bot grants only roles below its highest.
            if !guild.below_bot(r) {
                return error(403, 50013);
            }
            let m = guild.member_mut(u).unwrap();
            let roles = m["roles"].as_array_mut().unwrap();
            roles.retain(|id| id != r);
            if op == "PUT" {
                roles.push(json!(r));
            }
            let m = m.clone();
            member_update(w, g, &m);
            no_content()
        }
        ("GET", ["channels", c]) => {
            let guild = w.channel_guild(c).unwrap();
            ok(guild
                .channels
                .iter()
                .find(|ch| ch["id"] == *c)
                .unwrap()
                .clone())
        }
        ("GET", ["channels", c, "messages"]) => {
            let limit = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("limit="))
                .and_then(|v| v.parse().ok())
                .unwrap_or(50usize);
            // Newest first, as Discord returns them.
            let mut list: Vec<Value> = w
                .messages
                .get(*c)
                .into_iter()
                .flatten()
                .map(super::as_seen_by_bot)
                .collect();
            list.reverse();
            list.truncate(limit);
            ok(Value::Array(list))
        }
        ("POST", ["channels", c, "messages"]) => {
            let m = message(w, c, BOT_ID, &payload(body), uploads(body));
            w.messages.entry(c.to_string()).or_default().push(m.clone());
            w.relay("MESSAGE_CREATE", m.clone());
            ok(m)
        }
        ("GET", ["channels", c, "messages", id]) => match find_message(w, c, id) {
            Some(m) => ok(super::as_seen_by_bot(m)),
            None => error(404, 10008),
        },
        ("PATCH", ["channels", c, "messages", id]) => {
            let Some(old) = find_message(w, c, id).cloned() else {
                return error(404, 10008);
            };
            // Message Resource, "Edit Message": content, embeds and components
            // can be edited by the original author only.
            if old["author"]["id"] != BOT_ID {
                return error(403, 50005);
            }
            let m = edit(w, old, &payload(body), uploads(body));
            let list = w.messages.get_mut(*c).unwrap();
            *list.iter_mut().find(|x| x["id"] == *id).unwrap() = m.clone();
            w.relay("MESSAGE_UPDATE", m.clone());
            ok(m)
        }
        ("DELETE", ["channels", c, "messages", id]) => {
            let list = w.messages.entry(c.to_string()).or_default();
            let before = list.len();
            list.retain(|m| m["id"] != *id);
            if list.len() == before {
                return error(404, 10008);
            }
            let guild_id = w.channel_guild(c).unwrap().id.clone();
            w.dispatch(
                "MESSAGE_DELETE",
                json!({"id": id, "channel_id": c, "guild_id": guild_id}),
            );
            no_content()
        }
        ("POST", ["interactions", _, token, "callback"]) => {
            let p = payload(body);
            let Some(i) = w.interactions.get(*token) else {
                return error(404, 10062);
            };
            // Discord: an interaction can be acknowledged once.
            if !i.callbacks.is_empty() {
                return error(400, 40060);
            }
            let original =
                (p["type"] == 4).then(|| interaction_message(w, token, &p["data"], uploads(body)));
            let i = w.interactions.get_mut(*token).unwrap();
            i.callbacks.push(p);
            i.original = original;
            no_content()
        }
        (method @ ("GET" | "PATCH"), ["webhooks", app, token, "messages", "@original"])
            if *app == APP_ID =>
        {
            let Some(i) = w.interactions.get(*token) else {
                return error(404, 10015);
            };
            // Until the interaction is acknowledged there is no original response.
            if i.callbacks.is_empty() {
                return error(404, 10008);
            }
            let deferred = i.callbacks[0]["type"] == 5;
            let flags = i.callbacks[0]["data"]["flags"].clone();
            let current = match &i.original {
                Some(m) => m.clone(),
                None if deferred => {
                    let mut m = interaction_message(w, token, &json!({"flags": flags}), &[]);
                    m["flags"] = json!(flags.as_u64().unwrap_or(0) | 128);
                    m
                }
                None => return error(404, 10008),
            };
            if method == "GET" {
                return ok(current);
            }
            let mut m = edit(w, current, &payload(body), uploads(body));
            // Editing a deferred reply clears its LOADING flag.
            m["flags"] = json!(m["flags"].as_u64().unwrap_or(0) & !128);
            w.interactions.get_mut(*token).unwrap().original = Some(m.clone());
            ok(m)
        }
        ("POST", ["webhooks", app, token]) if *app == APP_ID => {
            if !w.interactions.contains_key(*token) {
                return error(404, 10015);
            }
            let m = interaction_message(w, token, &payload(body), uploads(body));
            w.interactions
                .get_mut(*token)
                .unwrap()
                .followups
                .push(m.clone());
            ok(m)
        }
        _ => error(404, 0),
    }
}

fn member_update(w: &mut World, guild_id: &str, m: &Value) {
    let mut event = m.clone();
    event["guild_id"] = json!(guild_id);
    w.dispatch("GUILD_MEMBER_UPDATE", event);
}

fn interaction_message(w: &mut World, token: &str, data: &Value, files: &[Upload]) -> Value {
    let i = &w.interactions[token];
    let (channel, user_id, kind) = (i.channel_id.clone(), i.user_id.clone(), i.kind);
    let mut m = message(w, &channel, BOT_ID, data, files);
    m["webhook_id"] = json!(APP_ID);
    m["application_id"] = json!(APP_ID);
    m["type"] = json!(20);
    m["interaction_metadata"] = json!({"id": token, "type": kind, "user": w.user(&user_id)});
    m
}

/// A message as Discord returns it after a create.
pub(super) fn message(
    w: &mut World,
    channel_id: &str,
    author_id: &str,
    p: &Value,
    files: &[Upload],
) -> Value {
    let id = w.snowflake();
    let author = w.user(author_id);
    let guild_id = w.channel_guild(channel_id).map(|g| g.id.clone());
    let mut m = json!({
        "id": id, "channel_id": channel_id, "guild_id": guild_id, "author": author,
        "content": "", "timestamp": "2024-01-01T00:00:00.000000+00:00",
        "edited_timestamp": null, "tts": false, "mention_everyone": false,
        "mentions": [], "mention_roles": [], "attachments": [], "embeds": [],
        "pinned": false, "type": 0, "flags": 0, "components": []
    });
    apply(w, &mut m, p, files);
    m
}

pub(super) fn edit(w: &mut World, mut m: Value, p: &Value, files: &[Upload]) -> Value {
    // Discord keeps attachments not listed in `attachments` only when the key is absent.
    if let Some(keep) = p.get("attachments").and_then(Value::as_array) {
        let ids: Vec<&Value> = keep.iter().filter_map(|a| a.get("id")).collect();
        let kept: Vec<Value> = m["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| ids.iter().any(|id| id.as_str() == a["id"].as_str()))
            .cloned()
            .collect();
        m["attachments"] = Value::Array(kept);
    }
    apply(w, &mut m, p, files);
    m["edited_timestamp"] = json!("2024-01-01T00:00:05.000000+00:00");
    m
}

fn apply(w: &mut World, m: &mut Value, p: &Value, files: &[Upload]) {
    if let Some(v) = p.get("content") {
        m["content"] = if v.is_null() { json!("") } else { v.clone() };
    }
    if let Some(v) = p.get("embeds") {
        let embeds = v
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|mut e| {
                e["type"] = json!("rich");
                e
            })
            .collect();
        m["embeds"] = Value::Array(embeds);
    }
    if let Some(v) = p.get("components") {
        m["components"] = if v.is_null() { json!([]) } else { v.clone() };
    }
    if let Some(v) = p.get("flags").and_then(Value::as_u64) {
        // Only SUPPRESS_EMBEDS, EPHEMERAL, SUPPRESS_NOTIFICATIONS and IS_COMPONENTS_V2 can be set.
        m["flags"] = json!(v & ((1 << 2) | (1 << 6) | (1 << 12) | V2));
    }
    let message_id = m["id"].as_str().unwrap().to_owned();
    for f in files {
        let id = w.snowflake();
        let mut a = json!({
            "id": id, "filename": f.filename, "size": f.bytes.len(),
            "url": format!("https://cdn.discordapp.com/attachments/{}/{id}/{}", m["channel_id"].as_str().unwrap(), f.filename),
            "proxy_url": format!("https://media.discordapp.net/attachments/{}/{id}/{}", m["channel_id"].as_str().unwrap(), f.filename),
            "content_type": f.content_type,
        });
        if let Ok(image) = image::load_from_memory(&f.bytes) {
            a["width"] = json!(image.width());
            a["height"] = json!(image.height());
        }
        m["attachments"].as_array_mut().unwrap().push(a);
        w.uploads
            .entry(message_id.clone())
            .or_default()
            .push(f.clone());
    }
    m["mention_roles"] = json!(pinged_roles(w, m, p));
}

/// Role ids that ping: mentioned in the content (or V2 text displays) and
/// allowed by `allowed_mentions`, which defaults to parsing every mention.
fn pinged_roles(w: &World, m: &Value, p: &Value) -> Vec<String> {
    let mut text = m["content"].as_str().unwrap_or_default().to_owned();
    collect_text(&m["components"], &mut text);
    let allowed = p.get("allowed_mentions");
    let parse_roles = allowed.is_none_or(|a| {
        a["parse"]
            .as_array()
            .is_some_and(|p| p.iter().any(|x| x == "roles"))
    });
    let listed: Vec<&str> = allowed
        .and_then(|a| a["roles"].as_array())
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut ids = vec![];
    for part in text.split("<@&").skip(1) {
        let Some(id) = part.split('>').next() else {
            continue;
        };
        let guild = m["channel_id"].as_str().and_then(|c| w.channel_guild(c));
        let exists = guild.is_some_and(|g| g.role(id).is_some());
        if exists && (parse_roles || listed.contains(&id)) && !ids.iter().any(|x| x == id) {
            ids.push(id.to_owned());
        }
    }
    ids
}

pub(super) fn collect_text(components: &Value, out: &mut String) {
    for c in components.as_array().into_iter().flatten() {
        if c["type"] == 10 {
            out.push('\n');
            out.push_str(c["content"].as_str().unwrap_or_default());
        }
        collect_text(&c["components"], out);
        if c.get("accessory").is_some() {
            collect_text(&json!([c["accessory"]]), out);
        }
    }
}
