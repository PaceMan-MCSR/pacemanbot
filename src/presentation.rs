pub fn player_stats_url(nickname: &str) -> String {
    let mut url = reqwest::Url::parse("https://paceman.gg/stats/player").unwrap();
    url.path_segments_mut().unwrap().push(nickname).push("");
    url.into()
}

use serenity::{
    client::Context,
    http::{multipart::Multipart, request::RequestBuilder, routing::RouteInfo, Http},
    model::{
        id::{ChannelId, MessageId},
        Permissions,
    },
};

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

use serde::Deserialize;
use serde_json::{json, Value};

const COMPONENTS_V2: u32 = 1 << 15;

// Serenity 0.11's Message model only understands action rows. Keep its HTTP
// client, routes and rate limits, and deserialize just the fields we use.
#[derive(Deserialize)]
pub struct PostedCard {
    pub id: MessageId,
    pub channel_id: ChannelId,
    pub components: Vec<Value>,
}

impl PostedCard {
    // Discord exposes gallery uploads on the media item, even when the
    // top-level attachments list is empty.
    pub fn media(&self) -> Option<&Value> {
        self.components
            .iter()
            .find(|c| c["type"] == 12)?
            .pointer("/items/0/media")
    }
}

pub struct Layout {
    section: Value,
}

impl Layout {
    pub fn new(live: &str, splits: Option<&str>, nickname: &str, timestamp: u64) -> Self {
        let button = if live.is_empty() {
            json!({"type":2,"style":2,"label":"Offline","custom_id":"pace_offline","disabled":true})
        } else {
            json!({"type":2,"style":5,"label":"Watch Live","emoji":{"name":"twitch","id":"1322180525083066369"},"url":live})
        };
        let stats = player_stats_url(nickname);
        let line = match splits {
            Some(run) => {
                format!("<t:{timestamp}:R>  ·  **[Splits](<{run}>)**  ·  **[Stats](<{stats}>)**")
            }
            None => format!("<t:{timestamp}:R>  ·  **[Stats](<{stats}>)**"),
        };
        Self {
            section: json!({"type":9,"components":[{"type":10,"content":line}],"accessory":button}),
        }
    }

    fn payload(&self, content: &str) -> Value {
        let mut components = Vec::new();
        if !matches!(content.trim(), "" | "-#") {
            components.push(json!({"type":10,"content":content}));
        }
        components.push(json!({"type":12,"items":[{"media":{"url":"attachment://pace.png"}}]}));
        components.push(self.section.clone());
        json!({"flags":COMPONENTS_V2,"components":components})
    }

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
            payload_json: Some(self.payload(content)),
        }));
        http.fire(request.build()).await
    }

    pub async fn cleanup(
        &self,
        http: &Http,
        message: &PostedCard,
        remaining: &str,
    ) -> serenity::Result<PostedCard> {
        let mut payload = self.payload(remaining);
        let id = message
            .media()
            .and_then(|m| m["attachment_id"].as_str())
            .ok_or(serenity::Error::Other(
                "Pace card has no gallery attachment ID",
            ))?;
        payload["attachments"] = json!([{"id":id,"filename":"pace.png"}]);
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
#[path = "presentation_tests.rs"]
mod tests;
