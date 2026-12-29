mod consts;
pub use consts::TWITCH_EMOJI_ID;
use consts::*;
use reqwest::Url;
use serde::Deserialize;
use serde_json::{json, Value};
use serenity::{
    client::Context,
    http::{multipart::Multipart, request::RequestBuilder, routing::RouteInfo, Http},
    model::{
        id::{ChannelId, MessageId},
        Permissions,
    },
    Error,
};

pub fn player_stats_url(nickname: &str) -> String {
    let mut url = Url::parse(PLAYER_STATS_URL).unwrap();
    url.path_segments_mut().unwrap().push(nickname).push("");
    url.into()
}

pub fn can_upload(ctx: &Context, channel: ChannelId) -> bool {
    // Cache only. Never add permission lookups to the HTTP request sequence.
    ctx.cache
        .guild_channel(channel)
        .and_then(|c| {
            c.permissions_for_user(&ctx.cache, ctx.cache.current_user_id())
                .ok()
        })
        .is_some_and(|p| p.contains(Permissions::ATTACH_FILES))
}

// Serenity 0.11's Message model only understands action rows. Keep its HTTP
// client, routes and rate limits, and deserialize just the fields we use.
#[derive(Deserialize)]
pub struct PostedCard {
    pub id: MessageId,
    pub channel_id: ChannelId,
    #[serde(default)]
    attachments: Vec<Upload>,
}

#[derive(Deserialize)]
struct Upload {
    id: String,
    filename: String,
}

pub struct Layout {
    section: Value,
    description: String,
}

impl Layout {
    pub fn new(
        live: &str,
        splits: &str,
        nickname: &str,
        timestamp: u64,
        description: &str,
    ) -> Self {
        let button = if live.is_empty() {
            json!({"type":BUTTON,"style":SECONDARY_STYLE,"label":"Offline","custom_id":"pace_offline","disabled":true})
        } else {
            json!({"type":BUTTON,"style":LINK_STYLE,"label":"Watch Live","emoji":{"name":"twitch","id":TWITCH_EMOJI_ID},"url":live})
        };
        let stats = player_stats_url(nickname);
        let line =
            format!("<t:{timestamp}:R>  ·  **[Splits](<{splits}>)**  ·  **[Stats](<{stats}>)**");
        Self {
            description: description.chars().take(MAX_ALT_CHARS).collect(),
            section: json!({"type":SECTION,"components":[{"type":TEXT_DISPLAY,"content":line}],"accessory":button}),
        }
    }

    fn payload(&self, content: &str) -> Value {
        let mut components = Vec::new();
        if !matches!(content.trim(), "" | "-#") {
            components.push(json!({"type":TEXT_DISPLAY,"content":content}));
        }
        components.push(
            json!({"type":MEDIA_GALLERY,"items":[{"media":{"url":"attachment://pace.png"},"description":self.description}]}),
        );
        components.push(self.section.clone());
        json!({"flags":COMPONENTS_V2,"components":components})
    }

    fn create_payload(&self, content: &str) -> Value {
        // Finishes have no ping or scheduled cleanup, so send the final card directly.
        if content.is_empty() {
            return self.payload("");
        }
        // Mobile previews need native content, which Components V2 disallows.
        // Serenity 0.11 uploads as "file", not "files[0]". Discord rejects indexed
        // attachment metadata here. The gallery supplies alt text on cleanup.
        json!({
            "content": content,
            "allowed_mentions": {"parse": ["roles"]}
        })
    }

    #[allow(clippy::result_large_err)] // Returns serenity::Result directly; boxing serenity::Error would change the API.
    pub async fn send(
        &self,
        http: &Http,
        channel: ChannelId,
        png: &[u8],
        content: &str,
    ) -> serenity::Result<PostedCard> {
        let mut request = RequestBuilder::new(RouteInfo::CreateMessage {
            channel_id: channel.0,
        });
        request.multipart(Some(Multipart {
            files: vec![(png, "pace.png").into()],
            fields: vec![],
            payload_json: Some(self.create_payload(content)),
        }));
        http.fire(request.build()).await
    }

    #[allow(clippy::result_large_err)] // Returns serenity::Result directly; boxing serenity::Error would change the API.
    pub async fn cleanup(
        &self,
        http: &Http,
        message: &PostedCard,
        remaining: &str,
    ) -> serenity::Result<PostedCard> {
        let mut payload = self.payload(remaining);
        let attachment = message
            .attachments
            .iter()
            .find(|file| file.filename == "pace.png")
            .ok_or(Error::Other("Pace card upload missing from message"))?;
        // Discord requires clearing native content when switching to Components V2.
        payload["content"] = Value::Null;
        // Discord rebuilds role mentions from the remaining component text on edit.
        payload["allowed_mentions"] = json!({"parse":["roles"]});
        payload["attachments"] = json!([{"id":attachment.id,"filename":"pace.png"}]);
        let bytes = serde_json::to_vec(&payload)?;
        let mut request = RequestBuilder::new(RouteInfo::EditMessage {
            channel_id: message.channel_id.0,
            message_id: message.id.0,
        });
        request.body(Some(&bytes));
        http.fire(request.build()).await
    }
}

#[cfg(test)]
mod tests;
