//! Decides whether a REST request would be accepted by Discord and render as
//! intended: first against Discord's OpenAPI spec (`openapi.json`, pruned by
//! `tests/e2e/tools/update-discord-spec.py`), then against documented rules
//! the spec cannot express. Docs: https://discord.com/developers/docs

use std::{collections::HashSet, sync::LazyLock};

use regex::Regex;
use serde_json::{json, Value};

#[derive(Clone, Debug)]
pub enum Body {
    Empty,
    Json(Value),
    Multipart {
        payload_json: Option<Value>,
        files: Vec<Upload>,
    },
}

#[derive(Clone, Debug)]
pub struct Upload {
    pub field: String,
    pub filename: String,
    pub content_type: Option<String>,
    pub bytes: Vec<u8>,
}

/// What the mock knows that affects rendering.
pub struct Context<'a> {
    pub role_ids: &'a [String],
    /// Known attachment filenames, or None for an edit of an unknown message.
    pub existing_attachments: Option<&'a [String]>,
}

const PREFIX: &str = "/api/v10";
const IS_COMPONENTS_V2: u64 = 1 << 15;

struct Operation {
    method: String,
    template: String,
    body: Option<RequestBody>,
}

struct RequestBody {
    validator: jsonschema::Validator,
    multipart: bool,
}

static OPERATIONS: LazyLock<Vec<Operation>> = LazyLock::new(|| {
    let spec: Value = serde_json::from_str(include_str!("openapi.json")).expect("openapi.json");
    let mut ops = Vec::new();
    for (template, item) in spec["paths"].as_object().expect("paths") {
        for (method, op) in item.as_object().expect("path item") {
            if method == "parameters" {
                continue;
            }
            let body = op.get("requestBody").map(|rb| {
                let content = rb["content"].as_object().expect("requestBody content");
                let media = content.get("application/json").or(content.values().next());
                // Refs point into the spec's components, so carry them along.
                let mut root = media.expect("media type")["schema"].clone();
                root["components"] = spec["components"].clone();
                let validator = jsonschema::options()
                    .with_draft(jsonschema::Draft::Draft202012)
                    .should_validate_formats(true)
                    .build(&root)
                    .unwrap_or_else(|e| panic!("{method} {template}: {e}"));
                RequestBody {
                    validator,
                    multipart: content.contains_key("multipart/form-data"),
                }
            });
            ops.push(Operation {
                method: method.to_uppercase(),
                template: template.clone(),
                body,
            });
        }
    }
    ops
});

static ROLE_MENTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<@&(\d+)>").unwrap());

/// Returns the number of literal segments if `path` matches `template`.
fn matches(template: &str, path: &str) -> Option<usize> {
    let (t, p): (Vec<_>, Vec<_>) = (template.split('/').collect(), path.split('/').collect());
    if t.len() != p.len() {
        return None;
    }
    let mut literal = 0;
    for (t, p) in t.iter().zip(&p) {
        if t.starts_with('{') && t.ends_with('}') {
            if p.is_empty() {
                return None;
            }
        } else if t == p {
            literal += 1;
        } else {
            return None;
        }
    }
    Some(literal)
}

/// `path` is the concrete request path including the /api/v10 prefix, e.g. "/api/v10/channels/123/messages/456", query string stripped.
/// Returns human-readable violations; empty means Discord would accept and render it as intended.
pub fn check(method: &str, path: &str, body: &Body, ctx: &Context) -> Vec<String> {
    let mut out = Vec::new();
    let method = method.to_uppercase();
    let at = format!("{method} {path}");
    let Some(rest) = path.strip_prefix(PREFIX) else {
        return vec![format!("{at}: path lacks the {PREFIX} prefix")];
    };
    let Some(template) = OPERATIONS
        .iter()
        .filter_map(|op| Some((matches(&op.template, rest)?, &op.template)))
        .max_by_key(|(literal, _)| *literal)
        .map(|(_, t)| t.as_str())
    else {
        return vec![format!(
            "{at}: no endpoint in Discord's spec matches this path"
        )];
    };
    let Some(op) = OPERATIONS
        .iter()
        .find(|op| op.template == template && op.method == method)
    else {
        let allowed: Vec<_> = OPERATIONS
            .iter()
            .filter(|op| op.template == template)
            .map(|op| op.method.as_str())
            .collect();
        return vec![format!(
            "{at}: {template} does not support {method} (spec allows {})",
            allowed.join(", ")
        )];
    };

    let empty = json!({});
    let (payload, files): (Option<&Value>, &[Upload]) = match body {
        Body::Empty => (None, &[]),
        Body::Json(v) => (Some(v), &[]),
        Body::Multipart {
            payload_json,
            files,
        } => (payload_json.as_ref(), files),
    };
    if let Some(rb) = &op.body {
        if matches!(body, Body::Empty) {
            out.push(format!("{at}: request body is required"));
        }
        if matches!(body, Body::Multipart { .. }) && !rb.multipart {
            out.push(format!(
                "{at}: endpoint does not accept multipart/form-data"
            ));
        }
        if !matches!(body, Body::Empty) {
            let mut normalized = payload.unwrap_or(&empty).clone();
            // Serenity 0.11 serializes member role snowflakes as integers; Discord
            // accepts these even though this operation's pinned schema requires strings.
            if method == "PATCH" && template == "/guilds/{guild_id}/members/{user_id}" {
                if let Some(roles) = normalized.get_mut("roles").and_then(Value::as_array_mut) {
                    for role in roles {
                        if let Some(id) = role.as_u64().filter(|id| *id > 0) {
                            *role = Value::String(id.to_string());
                        }
                    }
                }
            }
            let instance = &normalized;
            for e in rb.validator.iter_errors(instance) {
                out.push(format!("{at}: spec: {e} (at body{})", e.instance_path()));
            }
        }
    }
    check_uploads(files, &mut out);

    let payload = payload.unwrap_or(&empty);
    match (method.as_str(), template) {
        ("POST", "/channels/{channel_id}/messages" | "/webhooks/{webhook_id}/{webhook_token}") => {
            check_message(payload, files, false, ctx, &mut out)
        }
        (
            "PATCH",
            "/channels/{channel_id}/messages/{message_id}"
            | "/webhooks/{webhook_id}/{webhook_token}/messages/@original",
        ) => check_message(payload, files, true, ctx, &mut out),
        // Interaction callback types: https://discord.com/developers/docs/interactions/receiving-and-responding#interaction-response-object-interaction-callback-type
        ("POST", "/interactions/{interaction_id}/{interaction_token}/callback") => {
            match payload["type"].as_u64() {
                Some(4) => check_message(&payload["data"], files, false, ctx, &mut out),
                Some(7) => check_message(&payload["data"], files, true, ctx, &mut out),
                _ => (),
            }
        }
        _ => (),
    }
    out.into_iter()
        .map(|v| {
            if v.starts_with(&at) {
                v
            } else {
                format!("{at}: {v}")
            }
        })
        .collect()
}

fn check_uploads(files: &[Upload], out: &mut Vec<String>) {
    // https://discord.com/developers/docs/reference#uploading-files: file parts need a
    // filename and a unique name, `files[n]`. Serenity 0.11 sends the legacy `file`,
    // which Discord still accepts.
    let mut names = HashSet::new();
    for f in files {
        let indexed = f
            .field
            .strip_prefix("files[")
            .and_then(|s| s.strip_suffix(']'))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !indexed && f.field != "file" {
            out.push(format!("file part `{}` must be named files[n]", f.field));
        }
        if !names.insert(f.field.as_str()) {
            out.push(format!("file part name `{}` is not unique", f.field));
        }
        if f.filename.is_empty() {
            out.push(format!("file part `{}` has no filename", f.field));
        }
        // An empty or corrupt PNG renders as a broken image in the client.
        if f.filename.to_ascii_lowercase().ends_with(".png") {
            if f.bytes.is_empty() {
                out.push(format!("{} is empty", f.filename));
            } else if let Err(e) =
                image::load_from_memory_with_format(&f.bytes, image::ImageFormat::Png)
            {
                out.push(format!("{} does not decode as PNG: {e}", f.filename));
            }
        }
    }
}

fn chars(v: &Value) -> usize {
    v.as_str().map_or(0, |s| s.chars().count())
}

fn set(v: &Value) -> bool {
    !v.is_null()
}

#[derive(Default)]
struct Walk<'a> {
    count: usize,
    text_chars: usize,
    texts: Vec<&'a str>,
    /// (where, url) of every unfurled media item
    media: Vec<(String, &'a str)>,
    custom_ids: Vec<&'a str>,
}

fn walk<'a>(c: &'a Value, at: String, v2: bool, w: &mut Walk<'a>, out: &mut Vec<String>) {
    w.count += 1;
    let kind = c["type"].as_u64().unwrap_or(0);
    // Every component reference section: "To use this component in messages you
    // must send the message flag 1 << 15 (IS_COMPONENTS_V2)".
    if !v2 && matches!(kind, 9..=14 | 17 | 24 | 25) {
        out.push(format!(
            "{at}: component type {kind} requires the IS_COMPONENTS_V2 flag"
        ));
    }
    if let Some(id) = c["custom_id"].as_str() {
        w.custom_ids.push(id);
    }
    let children = |key: &str| c[key].as_array().into_iter().flatten().enumerate();
    match kind {
        2 => check_button(c, &at, out),
        9 => {
            // https://discord.com/developers/docs/components/reference#section
            let n = c["components"].as_array().map_or(0, Vec::len);
            if !(1..=3).contains(&n) {
                out.push(format!("{at}: a section needs 1-3 text displays, has {n}"));
            }
            if c["accessory"].is_null() {
                out.push(format!("{at}: a section needs an accessory"));
            } else {
                walk(&c["accessory"], format!("{at}.accessory"), v2, w, out);
            }
        }
        10 => {
            w.text_chars += chars(&c["content"]);
            w.texts.extend(c["content"].as_str());
        }
        11 => w.media.extend(
            c["media"]["url"]
                .as_str()
                .map(|u| (format!("{at}.media"), u)),
        ),
        12 => {
            // https://discord.com/developers/docs/components/reference#media-gallery: 1-10 items
            let n = c["items"].as_array().map_or(0, Vec::len);
            if !(1..=10).contains(&n) {
                out.push(format!("{at}: a media gallery needs 1-10 items, has {n}"));
            }
            for (i, item) in children("items") {
                w.media.extend(
                    item["media"]["url"]
                        .as_str()
                        .map(|u| (format!("{at}.items[{i}]"), u)),
                );
            }
        }
        13 => {
            // https://discord.com/developers/docs/components/reference#file: only attachment:// URLs
            let url = c["file"]["url"].as_str().unwrap_or("");
            if !url.starts_with("attachment://") {
                out.push(format!(
                    "{at}: a file component must use an attachment:// URL, got {url:?}"
                ));
            }
            w.media.push((format!("{at}.file"), url));
        }
        24 => {
            // Collapsible items don't count toward the 40 components; their children do.
            for (i, item) in children("items") {
                for (j, child) in item["components"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    walk(
                        child,
                        format!("{at}.items[{i}].components[{j}]"),
                        v2,
                        w,
                        out,
                    );
                }
            }
        }
        25 => {
            for (i, group) in children("groups") {
                for (j, child) in group["components"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    walk(
                        child,
                        format!("{at}.groups[{i}].components[{j}]"),
                        v2,
                        w,
                        out,
                    );
                }
            }
        }
        _ => (),
    }
    if kind != 24 && kind != 25 {
        for (i, child) in children("components") {
            walk(child, format!("{at}.components[{i}]"), v2, w, out);
        }
    }
}

/// https://discord.com/developers/docs/components/reference#button-button-styles
fn check_button(c: &Value, at: &str, out: &mut Vec<String>) {
    let has = |k: &str| set(&c[k]);
    match c["style"].as_u64() {
        Some(5) => {
            if !has("url") {
                out.push(format!("{at}: link buttons must have a url"));
            }
            if has("custom_id") {
                out.push(format!("{at}: link buttons cannot have a custom_id"));
            }
        }
        Some(6) => {
            if !has("sku_id") {
                out.push(format!("{at}: premium buttons must have a sku_id"));
            }
            for k in ["custom_id", "label", "url", "emoji"]
                .into_iter()
                .filter(|k| has(k))
            {
                out.push(format!("{at}: premium buttons cannot have {k}"));
            }
        }
        _ => {
            if !has("custom_id") {
                out.push(format!("{at}: non-link buttons must have a custom_id"));
            }
            for k in ["url", "sku_id"].into_iter().filter(|k| has(k)) {
                out.push(format!("{at}: non-link buttons cannot have {k}"));
            }
        }
    }
    // https://discord.com/developers/docs/components/reference#button-button-structure
    if chars(&c["label"]) > 80 {
        out.push(format!("{at}: button label is over 80 characters"));
    }
}

fn check_message(m: &Value, files: &[Upload], edit: bool, ctx: &Context, out: &mut Vec<String>) {
    let v2 = m["flags"]
        .as_u64()
        .is_some_and(|f| f & IS_COMPONENTS_V2 != 0);
    let non_empty = |k: &str| match &m[k] {
        Value::Null => false,
        Value::Array(a) => !a.is_empty(),
        Value::String(s) => !s.is_empty(),
        _ => true,
    };

    // https://discord.com/developers/docs/resources/message#create-message-jsonform-params:
    // "At least one of content, embeds, sticker_ids, components, files[n], poll, or
    // shared_client_theme is required. When forwarding a message, only message_reference is required."
    let forward = m["message_reference"]["type"] == 1;
    if !edit
        && !forward
        && files.is_empty()
        && ![
            "content",
            "embeds",
            "sticker_ids",
            "components",
            "poll",
            "shared_client_theme",
        ]
        .into_iter()
        .any(non_empty)
    {
        out.push(
            "message is empty: needs content, embeds, components, files, sticker_ids or a poll"
                .into(),
        );
    }

    if v2 {
        // Create Message: "When the flag IS_COMPONENTS_V2 is set, the message can only contain
        // components." Edit Message: such fields "must have their values reset to empty. For
        // content and poll this is null. For embeds and sticker_ids this is []."
        for k in ["content", "poll", "shared_client_theme"] {
            if set(&m[k]) {
                out.push(format!(
                    "IS_COMPONENTS_V2 messages cannot set {k} (send null or omit it), got {}",
                    m[k]
                ));
            }
        }
        for k in ["embeds", "sticker_ids"]
            .into_iter()
            .filter(|k| non_empty(k))
        {
            out.push(format!("IS_COMPONENTS_V2 messages cannot set {k}"));
        }
    }
    // https://discord.com/developers/docs/resources/message#create-message-jsonform-params: content up to 2000 characters
    let content_chars = chars(&m["content"]);
    if content_chars > 2000 {
        out.push(format!("content is {content_chars} characters, over 2000"));
    }

    let mut media: Vec<(String, &str)> = Vec::new();
    check_embeds(m, &mut media, out);

    let mut w = Walk::default();
    for (i, c) in m["components"].as_array().into_iter().flatten().enumerate() {
        walk(c, format!("components[{i}]"), v2, &mut w, out);
    }
    if v2 {
        // https://discord.com/developers/docs/components/reference: "Messages allow up to 40 total components"
        if w.count > 40 {
            out.push(format!(
                "message has {} components including nested ones, over 40",
                w.count
            ));
        }
        // https://discord.com/developers/docs/components/reference#text-display: all text displays total up to 4000
        if w.text_chars > 4000 {
            out.push(format!(
                "text displays total {} characters, over 4000",
                w.text_chars
            ));
        }
    }
    // https://discord.com/developers/docs/components/reference#anatomy-of-a-component-custom-id
    let mut seen = HashSet::new();
    for id in &w.custom_ids {
        if !seen.insert(id) {
            out.push(format!(
                "custom_id {id:?} is used by more than one component"
            ));
        }
    }
    media.extend(w.media.iter().cloned());

    check_attachments(m, files, edit, v2, &media, ctx, out);

    let mut texts = w.texts.clone();
    texts.extend(m["content"].as_str());
    check_role_mentions(m, &texts, ctx, out);
}

/// https://discord.com/developers/docs/resources/message#embed-object-embed-limits
fn check_embeds<'a>(m: &'a Value, media: &mut Vec<(String, &'a str)>, out: &mut Vec<String>) {
    let embeds = m["embeds"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if embeds.len() > 10 {
        out.push(format!("{} embeds, over 10", embeds.len()));
    }
    let mut total = 0;
    for (i, e) in embeds.iter().enumerate() {
        let mut limit = |what: String, v: &Value, max: usize| {
            let n = chars(v);
            total += n;
            if n > max {
                out.push(format!("embeds[{i}].{what} is {n} characters, over {max}"));
            }
        };
        limit("title".into(), &e["title"], 256);
        limit("description".into(), &e["description"], 4096);
        limit("footer.text".into(), &e["footer"]["text"], 2048);
        limit("author.name".into(), &e["author"]["name"], 256);
        let fields = e["fields"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        for (j, f) in fields.iter().enumerate() {
            limit(format!("fields[{j}].name"), &f["name"], 256);
            limit(format!("fields[{j}].value"), &f["value"], 1024);
        }
        if fields.len() > 25 {
            out.push(format!("embeds[{i}] has {} fields, over 25", fields.len()));
        }
        for k in ["image", "thumbnail"] {
            if let Some(url) = e[k]["url"].as_str() {
                // https://discord.com/developers/docs/reference#uploading-files-using-attachments-within-embeds
                if let Some(name) = url.strip_prefix("attachment://") {
                    let ext = name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase());
                    if !matches!(
                        ext.as_deref(),
                        Some("jpg" | "jpeg" | "png" | "webp" | "gif")
                    ) {
                        out.push(format!("embeds[{i}].{k}: only .jpg, .jpeg, .png, .webp and .gif attachments work in embeds, got {name}"));
                    }
                }
                media.push((format!("embeds[{i}].{k}"), url));
            }
        }
        for k in ["author", "footer"] {
            media.extend(
                e[k]["icon_url"]
                    .as_str()
                    .map(|u| (format!("embeds[{i}].{k}.icon_url"), u)),
            );
        }
    }
    if total > 6000 {
        out.push(format!("embeds total {total} characters, over 6000"));
    }
}

/// https://discord.com/developers/docs/reference#uploading-files and
/// https://discord.com/developers/docs/resources/message#attachment-object-attachment-request-structure
fn check_attachments(
    m: &Value,
    files: &[Upload],
    edit: bool,
    v2: bool,
    media: &[(String, &str)],
    ctx: &Context,
    out: &mut Vec<String>,
) {
    let index = |f: &Upload| {
        f.field
            .strip_prefix("files[")?
            .strip_suffix(']')?
            .parse::<u64>()
            .ok()
    };
    let indexes: Vec<u64> = files.iter().filter_map(index).collect();
    let existing = ctx.existing_attachments.unwrap_or_default();
    let unknown_edit = edit && ctx.existing_attachments.is_none();
    // Files the message will carry, and whether they must be shown (V2 hides the rest).
    let mut available: Vec<&str> = files.iter().map(|f| f.filename.as_str()).collect();
    let mut kept_unknown = false;
    match m["attachments"].as_array() {
        // Editing: "Any previously-added files that aren't included will be removed."
        None if edit => available.extend(existing.iter().map(String::as_str)),
        None => (),
        Some(list) => {
            for (i, a) in list.iter().enumerate() {
                let id = match &a["id"] {
                    Value::String(s) => s.parse::<u64>().ok(),
                    v => v.as_u64(),
                };
                let new = id.is_some_and(|id| indexes.contains(&id));
                let name = a["filename"].as_str();
                if new {
                    available.extend(name);
                } else if !edit {
                    // "for new attachments this must match the n in files[n]"
                    out.push(format!(
                        "attachments[{i}].id {} matches no uploaded files[n] part",
                        a["id"]
                    ));
                } else if let Some(name) = name {
                    if existing.iter().any(|e| e == name) {
                        available.push(name);
                    } else if !unknown_edit {
                        out.push(format!(
                            "attachments[{i}] keeps {name:?}, which is not on the message"
                        ));
                    }
                } else {
                    // Kept by id alone; the mock only knows filenames.
                    kept_unknown = true;
                }
            }
        }
    }
    for (at, url) in media {
        if let Some(name) = url.strip_prefix("attachment://") {
            if !unknown_edit
                && !available.contains(&name)
                && !(kept_unknown && existing.iter().any(|e| e == name))
            {
                out.push(format!(
                    "{at}: attachment://{name} names no file uploaded or kept on this message"
                ));
            }
        }
    }
    // https://discord.com/developers/docs/components/reference: with IS_COMPONENTS_V2
    // "Attachments won't show by default - they must be exposed through components".
    if v2 {
        let shown: HashSet<&str> = media
            .iter()
            .filter_map(|(_, u)| u.strip_prefix("attachment://"))
            .collect();
        for name in available.iter().collect::<HashSet<_>>() {
            if !shown.contains(name) {
                out.push(format!(
                    "attachment {name} is not referenced by any component, so it won't be shown"
                ));
            }
        }
    }
}

/// https://discord.com/developers/docs/resources/message#allowed-mentions-object
fn check_role_mentions(m: &Value, texts: &[&str], ctx: &Context, out: &mut Vec<String>) {
    let am = &m["allowed_mentions"];
    let list = |k: &str| am[k].as_array().cloned().unwrap_or_default();
    let parse = list("parse");
    let roles = list("roles");
    // "the parse field is mutually exclusive with the other fields"
    for (kind, ids) in [("roles", &roles), ("users", &list("users"))] {
        if parse.contains(&json!(kind)) && !ids.is_empty() {
            out.push(format!("allowed_mentions.parse contains {kind:?} and allowed_mentions.{kind} is set; Discord rejects both"));
        }
    }
    for text in texts {
        for id in ROLE_MENTION
            .captures_iter(text)
            .map(|c| c.get(1).unwrap().as_str())
        {
            if !ctx.role_ids.iter().any(|r| r == id) {
                out.push(format!(
                    "<@&{id}> is not a role in the guild; it renders as @deleted-role"
                ));
            } else if am.is_object()
                && !parse.contains(&json!("roles"))
                && !roles.contains(&json!(id))
            {
                out.push(format!("<@&{id}> won't ping: allowed_mentions allows neither parse \"roles\" nor this role id"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROLE: &str = "1100000000000000300";
    const EMOJI: &str = "1306295796932808804";

    fn png() -> Vec<u8> {
        let mut bytes = Vec::new();
        image::DynamicImage::new_rgba8(2, 2)
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageOutputFormat::Png,
            )
            .unwrap();
        bytes
    }

    fn upload(field: &str, filename: &str, bytes: Vec<u8>) -> Upload {
        Upload {
            field: field.into(),
            filename: filename.into(),
            content_type: Some("image/png".into()),
            bytes,
        }
    }

    fn run(method: &str, path: &str, body: Body, existing: &[&str]) -> Vec<String> {
        let roles = vec![ROLE.to_owned()];
        let existing: Vec<String> = existing.iter().map(|s| s.to_string()).collect();
        check(
            method,
            path,
            &body,
            &Context {
                role_ids: &roles,
                existing_attachments: Some(&existing),
            },
        )
    }

    const MESSAGES: &str = "/api/v10/channels/1200000000000001001/messages";
    const MESSAGE: &str = "/api/v10/channels/1200000000000001001/messages/1200000000000001002";

    fn create(payload: Value) -> Vec<String> {
        run("POST", MESSAGES, Body::Json(payload), &[])
    }

    fn create_with_png(payload: Value) -> Vec<String> {
        let files = vec![upload("file", "pace.png", png())];
        run(
            "POST",
            MESSAGES,
            Body::Multipart {
                payload_json: Some(payload),
                files,
            },
            &[],
        )
    }

    fn edit(payload: Value) -> Vec<String> {
        run("PATCH", MESSAGE, Body::Json(payload), &["pace.png"])
    }

    fn flagged(violations: Vec<String>, needle: &str) {
        assert!(
            violations.iter().any(|v| v.contains(needle)),
            "expected a violation containing {needle:?}, got {violations:#?}"
        );
    }

    fn ok(violations: Vec<String>) {
        assert!(violations.is_empty(), "{violations:#?}");
    }

    // Reconstructions of src/presentation/mod.rs Layout.
    fn live_section() -> Value {
        json!({"type":9,"components":[{"type":10,"content":"<t:1700000000:R>  ·  **[Splits](<https://paceman.gg/splits/1>)**  ·  **[Stats](<https://paceman.gg/stats/player/xQcOW/>)**"}],
            "accessory":{"type":2,"style":5,"label":"Watch Live","emoji":{"name":"twitch","id":EMOJI},"url":"https://twitch.tv/xqc"}})
    }

    fn offline_section() -> Value {
        json!({"type":9,"components":[{"type":10,"content":"<t:1700000000:R>  ·  **[Splits](<https://paceman.gg/splits/1>)**"}],
            "accessory":{"type":2,"style":2,"label":"Offline","custom_id":"pace_offline","disabled":true}})
    }

    fn layout_payload(content: &str, section: Value) -> Value {
        let mut components = vec![];
        if !matches!(content.trim(), "" | "-#") {
            components.push(json!({"type":10,"content":content}));
        }
        components.push(json!({"type":12,"items":[{"media":{"url":"attachment://pace.png"},"description":"xQcOW. Enter Nether in 1 minute 30 seconds."}]}));
        components.push(section);
        json!({"flags":32768,"components":components})
    }

    fn cleanup_payload(remaining: &str) -> Value {
        let mut p = layout_payload(remaining, live_section());
        p["content"] = Value::Null;
        p["allowed_mentions"] = json!({"parse":["roles"]});
        p["attachments"] = json!([{"id":"1200000000000001003","filename":"pace.png"}]);
        p
    }

    #[test]
    fn real_layout_payloads_pass() {
        // create_payload with a ping, uploaded as serenity 0.11's `file` part.
        ok(create_with_png(
            json!({"content":format!("<@&{ROLE}>\n## Enter Nether"),"allowed_mentions":{"parse":["roles"]}}),
        ));
        // create_payload("") for finishes: the card itself.
        ok(create_with_png(layout_payload("", live_section())));
        ok(create_with_png(layout_payload("", offline_section())));
        // cleanup, with and without remaining text.
        ok(edit(cleanup_payload(&format!("<@&{ROLE}>"))));
        ok(edit(cleanup_payload("-#")));
        ok(edit(cleanup_payload("")));
    }

    #[test]
    fn real_legacy_embed_passes() {
        // dispatcher.rs send_message_in_pace_channel without ATTACH_FILES (serenity CreateEmbed).
        let embed = json!({"type":"rich","author":{"name":"xQcOW","icon_url":"https://mc-heads.net/avatar/x"},
            "fields":[{"name":"<:nether:1> 1:30 - Enter Nether","value":"","inline":false},
                {"name":format!("<:twitch:{EMOJI}> https://twitch.tv/xqc"),"value":"","inline":false},
                {"name":"Splits","value":"[Link](https://paceman.gg/splits/1)","inline":true},
                {"name":"Stats","value":"[Player](https://paceman.gg/stats/player/xQcOW/)","inline":true},
                {"name":"Time","value":"<t:1700000000:R>","inline":true},
                {"name":"Items","value":" <:rod:1> 5 <:pearl:2> 10","inline":true}]});
        ok(create(
            json!({"embeds":[embed.clone()],"content":format!("<@&{ROLE}> ping")}),
        ));
        ok(edit(json!({"embeds":[embed],"content":""})));
    }

    #[test]
    fn real_interaction_requests_pass() {
        let callback = "/api/v10/interactions/1200000000000001009/interaction-token-1/callback";
        ok(run(
            "POST",
            callback,
            Body::Json(json!({"type":5,"data":{"flags":64}})),
            &[],
        ));
        let original =
            "/api/v10/webhooks/1100000000000000001/interaction-token-1/messages/@original";
        ok(run(
            "PATCH",
            original,
            Body::Json(json!({"content":"Sent message!"})),
            &[],
        ));
        ok(run("GET", "/api/v10/gateway/bot", Body::Empty, &[]));
        ok(run(
            "PUT",
            "/api/v10/guilds/1/members/2/roles/3",
            Body::Empty,
            &[],
        ));
    }

    #[test]
    fn unknown_endpoints_and_bodies() {
        flagged(
            run("GET", "/channels/1/messages", Body::Empty, &[]),
            "prefix",
        );
        flagged(
            run("GET", "/api/v10/channels/1/pins/x/y", Body::Empty, &[]),
            "no endpoint",
        );
        flagged(
            run("POST", "/api/v10/users/@me", Body::Json(json!({})), &[]),
            "does not support POST",
        );
        flagged(run("POST", MESSAGES, Body::Empty, &[]), "body is required");
        let commands = "/api/v10/applications/1/guilds/2/commands";
        flagged(
            run(
                "PUT",
                commands,
                Body::Multipart {
                    payload_json: Some(json!([])),
                    files: vec![],
                },
                &[],
            ),
            "multipart",
        );
    }

    #[test]
    fn spec_schema_errors() {
        // A text display with no content, and a misspelled style.
        flagged(
            create(json!({"flags":32768,"components":[{"type":10,"content":""}]})),
            "spec:",
        );
        flagged(
            create(json!({"content":"x","allowed_mentions":{"parse":["role"]}})),
            "spec:",
        );
        flagged(
            create(json!({"content":"x","embeds":{"title":"not an array"}})),
            "spec:",
        );
    }

    #[test]
    fn member_patch_accepts_only_positive_numeric_role_snowflakes() {
        let path = "/api/v10/guilds/1/members/2";
        ok(run(
            "PATCH",
            path,
            Body::Json(json!({"roles":[1200000000000001001u64, "1200000000000001002"]})),
            &[],
        ));
        for role in [json!(0), json!(-1), json!(1.5), json!(true)] {
            flagged(
                run("PATCH", path, Body::Json(json!({"roles":[role]})), &[]),
                "spec:",
            );
        }
        flagged(
            run(
                "PATCH",
                path,
                Body::Json(json!({"roles":[1200000000000001001u64], "nick": 7})),
                &[],
            ),
            "spec:",
        );
    }

    #[test]
    fn unknown_message_edit_still_validates_structure() {
        let ctx = Context {
            role_ids: &[],
            existing_attachments: None,
        };
        let payload = cleanup_payload("");
        ok(check("PATCH", MESSAGE, &Body::Json(payload.clone()), &ctx));
        let mut malformed = payload;
        malformed["components"][0]["items"] = json!([]);
        flagged(
            check("PATCH", MESSAGE, &Body::Json(malformed), &ctx),
            "1-10 items",
        );
    }

    #[test]
    fn empty_and_long_messages() {
        flagged(create(json!({})), "message is empty");
        flagged(create(json!({"content":""})), "message is empty");
        flagged(create(json!({"content":"x".repeat(2001)})), "over 2000");
        let callback = "/api/v10/interactions/1/token/callback";
        flagged(
            run("POST", callback, Body::Json(json!({"type":4})), &[]),
            "message is empty",
        );
        flagged(
            run("POST", callback, Body::Json(json!({"type":99})), &[]),
            "spec:",
        );
    }

    #[test]
    fn embed_limits() {
        let e = |embed: Value| create(json!({"embeds":[embed]}));
        flagged(e(json!({"title":"x".repeat(257)})), "title is 257");
        flagged(
            e(json!({"description":"x".repeat(4097)})),
            "description is 4097",
        );
        flagged(
            e(json!({"footer":{"text":"x".repeat(2049)}})),
            "footer.text",
        );
        flagged(e(json!({"author":{"name":"x".repeat(257)}})), "author.name");
        flagged(
            e(json!({"fields":[{"name":"x".repeat(257),"value":"v"}]})),
            "fields[0].name",
        );
        flagged(
            e(json!({"fields":[{"name":"n","value":"x".repeat(1025)}]})),
            "fields[0].value",
        );
        flagged(
            e(json!({"fields":vec![json!({"name":"n","value":"v"}); 26]})),
            "over 25",
        );
        let big = json!({"description":"x".repeat(4000)});
        flagged(create(json!({"embeds":[big, big]})), "over 6000");
        flagged(
            create(json!({"embeds":vec![json!({"title":"t"}); 11]})),
            "over 10",
        );
    }

    #[test]
    fn components_v2_rules() {
        let gallery = json!({"type":12,"items":[{"media":{"url":"https://example.com/a.png"}}]});
        // content or embeds alongside IS_COMPONENTS_V2.
        flagged(
            create(json!({"flags":32768,"content":"hi","components":[gallery]})),
            "cannot set content",
        );
        flagged(
            create(json!({"flags":32768,"embeds":[{"title":"t"}],"components":[gallery]})),
            "cannot set embeds",
        );
        // Converting on edit must reset content to null, not "".
        let mut p = cleanup_payload("");
        p["content"] = json!("");
        flagged(edit(p), "cannot set content");
        // V2 components without the flag.
        flagged(
            create(json!({"components":[gallery]})),
            "requires the IS_COMPONENTS_V2 flag",
        );
        // 41 components counting nested ones (each section is 3).
        let mut many = vec![offline_section(); 13];
        many.push(json!({"type":10,"content":"x"}));
        many.push(json!({"type":10,"content":"y"}));
        for (i, s) in many.iter_mut().enumerate().take(13) {
            s["accessory"]["custom_id"] = json!(format!("b{i}"));
        }
        flagged(create(json!({"flags":32768,"components":many})), "over 40");
        let long = json!({"type":10,"content":"x".repeat(2001)});
        flagged(
            create(json!({"flags":32768,"components":[long, long]})),
            "over 4000",
        );
        flagged(
            create(json!({"flags":32768,"components":[{"type":12,"items":[]}]})),
            "1-10 items",
        );
        let eleven = vec![json!({"media":{"url":"https://example.com/a.png"}}); 11];
        flagged(
            create(json!({"flags":32768,"components":[{"type":12,"items":eleven}]})),
            "1-10 items",
        );
        let mut s = offline_section();
        s["components"] = json!(vec![json!({"type":10,"content":"x"}); 4]);
        flagged(
            create(json!({"flags":32768,"components":[s]})),
            "1-3 text displays",
        );
        let mut s = offline_section();
        s.as_object_mut().unwrap().remove("accessory");
        flagged(
            create(json!({"flags":32768,"components":[s]})),
            "needs an accessory",
        );
    }

    #[test]
    fn button_rules() {
        let with = |accessory: Value| {
            let mut s = live_section();
            s["accessory"] = accessory;
            create(json!({"flags":32768,"components":[s]}))
        };
        flagged(
            with(
                json!({"type":2,"style":5,"label":"Watch","url":"https://twitch.tv/x","custom_id":"watch"}),
            ),
            "cannot have a custom_id",
        );
        flagged(
            with(json!({"type":2,"style":5,"label":"Watch"})),
            "must have a url",
        );
        flagged(
            with(json!({"type":2,"style":2,"label":"Offline","disabled":true})),
            "must have a custom_id",
        );
        flagged(
            with(json!({"type":2,"style":1,"label":"x","custom_id":"a","url":"https://x.y"})),
            "cannot have url",
        );
        flagged(
            with(json!({"type":2,"style":2,"label":"x".repeat(81),"custom_id":"a"})),
            "80",
        );
        let row = json!({"type":1,"components":[{"type":2,"style":1,"label":"a","custom_id":"same"},{"type":2,"style":1,"label":"b","custom_id":"same"}]});
        flagged(
            create(json!({"content":"x","components":[row]})),
            "more than one component",
        );
    }

    #[test]
    fn attachment_references() {
        // Gallery names a file that was not uploaded.
        let mut p = layout_payload("", live_section());
        p["components"][0]["items"][0]["media"]["url"] = json!("attachment://card.png");
        flagged(create_with_png(p), "attachment://card.png names no file");
        // Card sent as JSON, forgetting the upload.
        flagged(
            create(layout_payload("", live_section())),
            "attachment://pace.png names no file",
        );
        // Cleanup that drops the attachment it still shows.
        let mut p = cleanup_payload("");
        p["attachments"] = json!([]);
        flagged(edit(p.clone()), "attachment://pace.png names no file");
        // Keeping an attachment the message doesn't have.
        flagged(
            run("PATCH", MESSAGE, Body::Json(cleanup_payload("")), &[]),
            "not on the message",
        );
        // Edit without an attachments array keeps what is there.
        p.as_object_mut().unwrap().remove("attachments");
        ok(edit(p));
        // Embed image and thumbnail references.
        flagged(
            create(json!({"embeds":[{"image":{"url":"attachment://pace.png"}}]})),
            "names no file",
        );
        flagged(
            create_with_png(json!({"embeds":[{"thumbnail":{"url":"attachment://pace.svg"}}]})),
            "only .jpg",
        );
        // File components only take attachment:// URLs.
        flagged(
            create(
                json!({"flags":32768,"components":[{"type":13,"file":{"url":"https://x.y/a.zip"}}]}),
            ),
            "attachment:// URL",
        );
        // Indexed metadata with serenity's unindexed `file` part (Discord rejects it).
        flagged(
            create_with_png(
                json!({"content":"x","attachments":[{"id":0,"filename":"pace.png","description":"alt"}]}),
            ),
            "matches no uploaded files[n]",
        );
        let files = vec![upload("files[0]", "pace.png", png())];
        let payload = json!({"content":"x","attachments":[{"id":"0","filename":"pace.png","description":"alt"}]});
        ok(run(
            "POST",
            MESSAGES,
            Body::Multipart {
                payload_json: Some(payload),
                files,
            },
            &[],
        ));
        // V2 hides attachments no component shows.
        let files = vec![
            upload("file", "pace.png", png()),
            upload("files[1]", "extra.png", png()),
        ];
        let body = Body::Multipart {
            payload_json: Some(layout_payload("", live_section())),
            files,
        };
        flagged(
            run("POST", MESSAGES, body, &[]),
            "extra.png is not referenced",
        );
    }

    #[test]
    fn upload_parts() {
        let send = |files: Vec<Upload>| {
            run(
                "POST",
                MESSAGES,
                Body::Multipart {
                    payload_json: Some(json!({"content":"x"})),
                    files,
                },
                &[],
            )
        };
        flagged(
            send(vec![upload("attachment", "pace.png", png())]),
            "must be named files[n]",
        );
        flagged(
            send(vec![upload("files0", "pace.png", png())]),
            "must be named files[n]",
        );
        flagged(
            send(vec![
                upload("files[0]", "a.png", png()),
                upload("files[0]", "b.png", png()),
            ]),
            "not unique",
        );
        flagged(send(vec![upload("files[0]", "", png())]), "no filename");
        flagged(
            send(vec![upload("file", "pace.png", vec![])]),
            "pace.png is empty",
        );
        flagged(
            send(vec![upload(
                "file",
                "pace.png",
                b"GIF89a not a png".to_vec(),
            )]),
            "does not decode as PNG",
        );
        ok(send(vec![upload("files[3]", "pace.png", png())]));
    }

    #[test]
    fn role_mentions() {
        flagged(create(json!({"content":"<@&999> go"})), "@deleted-role");
        flagged(
            create_with_png(layout_payload("<@&999>", live_section())),
            "@deleted-role",
        );
        flagged(
            create(json!({"content":format!("<@&{ROLE}>"),"allowed_mentions":{"parse":[]}})),
            "won't ping",
        );
        let mut p = cleanup_payload(&format!("<@&{ROLE}>"));
        p["allowed_mentions"] = json!({"parse":["users"]});
        flagged(edit(p), "won't ping");
        ok(create(
            json!({"content":format!("<@&{ROLE}>"),"allowed_mentions":{"roles":[ROLE]}}),
        ));
        ok(create(json!({"content":format!("<@&{ROLE}>")})));
        flagged(
            create(
                json!({"content":format!("<@&{ROLE}>"),"allowed_mentions":{"parse":["roles"],"roles":[ROLE]}}),
            ),
            "rejects both",
        );
    }
}
