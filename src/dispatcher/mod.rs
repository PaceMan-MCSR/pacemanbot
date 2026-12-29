#[cfg(test)]
mod card_tests;
mod consts;
#[allow(clippy::module_inception)] // The module's main type lives in a file named after it.
mod dispatcher;
mod event_type;
mod heads;
mod run_info;
mod utils;

pub use consts::*;
pub use dispatcher::Dispatcher;
pub use event_type::EventType;
pub(crate) use heads::start as start_heads;
pub use run_info::RunInfo;
pub use utils::*;

fn matches_version(version: Option<&str>) -> bool {
    version == Some(consts::GAME_VERSION)
}

#[cfg(test)]
#[test]
fn matches_only_this_bots_version() {
    assert!(matches_version(Some("1.7.10")));
    assert!(!matches_version(Some("other")));
    assert!(!matches_version(None));
}
