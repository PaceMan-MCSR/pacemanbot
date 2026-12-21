use super::EventType;
use crate::{
    cache::Split,
    ws::{
        Event,
        EventId::{self, *},
    },
};
use pacemanbot::render::Stage;

fn event(event_id: EventId) -> Event {
    Event {
        event_id,
        igt: 123456,
        rta: 123456,
    }
}

#[test]
fn pace_labels_resolve_to_card_stages() {
    for (id, stage) in [
        (RsgEnterFortress, Stage::Fortress),
        (RsgFirstPortal, Stage::Portal),
        (RsgEnterStronghold, Stage::Stronghold),
        (RsgEnterEnd, Stage::End),
    ] {
        assert!(matches!(EventType::from(&event(id)), EventType::PaceEvent));
        let label = Split::from_event_id(&id).unwrap().desc();
        assert_eq!(Stage::from_label(&label), Some(stage));
    }
    assert!(matches!(
        EventType::from(&event(RsgCredits)),
        EventType::NonPaceEvent
    ));
    assert_eq!(Stage::from_label("Finish"), Some(Stage::Finish));
}
#[test]
fn nether_is_a_preview_only_under_existing_dispatch_rules() {
    assert!(matches!(
        EventType::from(&event(RsgEnterNether)),
        EventType::Unknown
    ));
    assert_eq!(
        Stage::from_label(&Split::EnterNether.desc()),
        Some(Stage::Nether)
    );
}

#[test]
fn existing_pearl_threshold_and_portal_requirement_remain_in_effect() {
    use super::RunInfo;
    use crate::ws::{Item, WSResponse};
    let mut ws: WSResponse = serde_json::from_value(serde_json::json!({
    "gameVersion":"1.15.2","worldId":"fixture","user":{"uuid":"test"},"nickname":"Feinberg",
    "eventList":[],"contextEventList":[],"isCheated":false,"isHidden":false,"lastUpdated":1,
    "itemData":{"estimatedCounts":{},"crafted":{"minecraft:ender_pearl":9}}
    }))
    .unwrap();
    assert!(RunInfo::from_last_event(&ws, &event(RsgEnterFortress)).is_none());
    ws.item_data
        .as_mut()
        .unwrap()
        .crafted
        .as_mut()
        .unwrap()
        .insert(Item::MinecraftEnderPearl, 10);
    assert!(RunInfo::from_last_event(&ws, &event(RsgEnterFortress)).is_some());
    assert!(RunInfo::from_last_event(&ws, &event(RsgEnterStronghold)).is_none());
    ws.event_list.push(event(RsgFirstPortal));
    assert!(RunInfo::from_last_event(&ws, &event(RsgEnterStronghold)).is_some());
}
