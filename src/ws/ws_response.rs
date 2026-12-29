use std::collections::HashMap;

use serde::Deserialize;

use crate::ws::{EventId, Item};

#[derive(Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub event_id: EventId,
    pub rta: i64,
    pub igt: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub uuid: String,
    pub live_account: Option<String>,
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ItemData {
    #[allow(dead_code)] // Unread, but deserializing it keeps the accepted payload shape.
    pub estimated_counts: HashMap<Item, u32>,
    #[allow(dead_code)]
    pub usages: Option<HashMap<Item, u32>>,
    pub crafted: Option<HashMap<Item, u32>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WSResponse {
    pub game_version: Option<String>,
    pub world_id: String,
    pub event_list: Vec<Event>,
    #[allow(dead_code)] // Unread, but deserializing it keeps the accepted payload shape.
    pub context_event_list: Vec<Event>,
    pub user: User,
    #[allow(dead_code)]
    pub is_cheated: bool,
    #[allow(dead_code)]
    pub is_hidden: bool,
    pub last_updated: i64,
    pub item_data: Option<ItemData>,
    pub nickname: String,
    pub texture: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn websocket_texture_is_optional_and_top_level() {
        let mut payload = serde_json::json!({
            "gameVersion": "1.15.2",
            "worldId": "example",
            "eventList": [],
            "contextEventList": [],
            "user": { "uuid": "9a8e24df4c8549d696a6951da84fa5c4" },
            "isCheated": false,
            "isHidden": false,
            "lastUpdated": 1700000000000_i64,
            "nickname": "Runner"
        });
        let legacy: WSResponse = serde_json::from_value(payload.clone()).unwrap();
        assert_eq!(legacy.texture, None);

        let texture = "ac".repeat(32);
        payload["texture"] = serde_json::json!(texture);
        let current: WSResponse = serde_json::from_value(payload).unwrap();
        assert_eq!(current.texture, Some(texture));
        assert_eq!(current.user.uuid, legacy.user.uuid);
    }
}
