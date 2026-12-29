use std::collections::HashMap;

use serde::Deserialize;

use crate::{
    cache::{Split, Structure},
    dispatcher::RunInfo,
    ws::{EventId, Item},
};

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
    pub estimated_counts: HashMap<Item, u32>,
    pub _usages: Option<HashMap<Item, u32>>,
}

impl ItemData {
    pub fn display_counts(item_data: Option<ItemData>, run_info: &RunInfo) -> (String, String) {
        let pearl_count;
        let mut rod_count;
        match item_data {
            Some(item_data) => {
                pearl_count = item_data
                    .estimated_counts
                    .get(&Item::MinecraftEnderPearl)
                    .unwrap_or(&0)
                    .to_string();
                rod_count = item_data
                    .estimated_counts
                    .get(&Item::MinecraftBlazeRod)
                    .unwrap_or(&0)
                    .to_string();
                if let Some(Structure::Bastion) = run_info.structure {
                    if rod_count == "0" && run_info.split == Split::SecondStructure {
                        rod_count = "1+".to_string();
                    }
                }
            }
            None => {
                pearl_count = "0".to_string();
                rod_count = "0".to_string();
            }
        }
        (rod_count, pearl_count)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WSResponse {
    pub game_version: Option<String>,
    pub world_id: String,
    pub event_list: Vec<Event>,
    pub context_event_list: Vec<Event>,
    pub user: User,
    pub _is_cheated: bool,
    pub _is_hidden: bool,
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
            "gameVersion": "1.16.1",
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

    #[test]
    fn existing_item_rules_are_preserved() {
        let mut run = RunInfo {
            split: Split::SecondStructure,
            structure: Some(Structure::Bastion),
            ..Default::default()
        };
        let data = ItemData {
            estimated_counts: HashMap::from([(Item::MinecraftEnderPearl, 12)]),
            _usages: None,
        };
        assert_eq!(
            ItemData::display_counts(None, &run),
            ("0".into(), "0".into())
        );
        assert_eq!(
            ItemData::display_counts(Some(data.clone()), &run),
            ("1+".into(), "12".into())
        );
        run.structure = Some(Structure::Fortress);
        assert_eq!(
            ItemData::display_counts(Some(data), &run),
            ("0".into(), "12".into())
        );
    }
}
