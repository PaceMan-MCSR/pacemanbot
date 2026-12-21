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
    for (id, stage) in [(RsgTowerStart, Stage::Tower), (RsgEnterEnd, Stage::End)] {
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
fn finding_stronghold_does_not_send_a_tower_alert() {
    assert!(matches!(
        EventType::from(&event(RsgFindingStronghold)),
        EventType::Unknown
    ));
    assert!(Split::from_event_id(&RsgFindingStronghold).is_none());
}
