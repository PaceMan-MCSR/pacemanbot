use serenity::model::id::ChannelId;
use std::collections::HashMap;

use crate::{
    cache::{
        PlayerCacheEntry, RoleCacheEntry, BASTION_EMOJI, END_EMOJI, FORT_EMOJI, PORTAL_EMOJI,
        SH_EMOJI,
    },
    ws::EventId,
};

pub struct GuildCacheEntry {
    pub name: String,
    pub pace_channel: ChannelId,
    pub lb_channel: Option<ChannelId>,
    pub runners: Runners,
    pub roles: Vec<RoleCacheEntry>,
}

// The presence of the channel determines the mode, even for an empty whitelist.
pub enum Runners {
    Public,
    Whitelist {
        channel: ChannelId,
        players: HashMap<String, PlayerCacheEntry>,
    },
}

impl Runners {
    pub fn channel(&self) -> Option<ChannelId> {
        match self {
            Self::Public => None,
            Self::Whitelist { channel, .. } => Some(*channel),
        }
    }

    pub fn mode(&self) -> &'static str {
        match self {
            Self::Public => "Public",
            Self::Whitelist { .. } => "Whitelist",
        }
    }

    pub fn summary(&self) -> String {
        match self {
            Self::Public => concat!(
                "Public mode. No whitelist channel detected. ",
                "Only live runners qualify. Finishes must be under 10 minutes."
            )
            .into(),
            Self::Whitelist { channel, players } => format!(
                "Whitelist mode. Configured runners: {}. List: <#{}>.",
                players.len(),
                channel
            ),
        }
    }

    pub fn player(&self, nickname: &str, uuid: &str, live: bool) -> Option<PlayerCacheEntry> {
        match self {
            Self::Public => live.then(PlayerCacheEntry::default),
            Self::Whitelist { players, .. } => players
                .get(&uuid.to_lowercase())
                .or_else(|| players.get(&nickname.to_lowercase()))
                .cloned(),
        }
    }

    pub fn allows_finish(&self, player: &PlayerCacheEntry, igt_ms: u64) -> bool {
        let limit = match self {
            Self::Public => Some(10),
            Self::Whitelist { .. } => player.finish,
        };
        limit.is_none_or(|minutes| igt_ms < u64::from(minutes) * 60_000)
    }
}

#[derive(Debug, PartialEq, Clone)]
pub enum Split {
    FirstStructure,
    SecondStructure,
    Blind,
    EyeSpy,
    EndEnter,
}

pub enum Structure {
    Bastion,
    Fortress,
}

impl Split {
    pub fn from_str(split: &str) -> Option<Split> {
        match split {
            "FS" => Some(Split::FirstStructure),
            "SS" => Some(Split::SecondStructure),
            "B" => Some(Split::Blind),
            "E" => Some(Split::EyeSpy),
            "EE" => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn from_event_id(event_id: &EventId) -> Option<Split> {
        match event_id {
            EventId::RsgFirstPortal => Some(Split::Blind),
            EventId::RsgEnterStronghold => Some(Split::EyeSpy),
            EventId::RsgEnterEnd => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn from_command_param(param: &str) -> Option<Split> {
        match param {
            "first_structure" => Some(Split::FirstStructure),
            "second_structure" => Some(Split::SecondStructure),
            "blind" => Some(Split::Blind),
            "eye_spy" => Some(Split::EyeSpy),
            "end_enter" => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn desc(&self, structure: &Option<Structure>) -> Option<String> {
        Some(
            match self {
                Split::FirstStructure => match structure {
                    Some(structure) => match structure {
                        Structure::Bastion => "Enter Bastion",
                        Structure::Fortress => "Enter Fortress",
                    },
                    None => return None,
                },
                Split::SecondStructure => match structure {
                    Some(structure) => match structure {
                        Structure::Bastion => "Enter Bastion",
                        Structure::Fortress => "Enter Fortress",
                    },
                    None => return None,
                },
                Split::Blind => "First Portal",
                Split::EyeSpy => "Enter Stronghold",
                Split::EndEnter => "Enter End",
            }
            .to_string(),
        )
    }

    pub fn alt_desc(&self) -> String {
        match self {
            Split::FirstStructure => "Structure 1",
            Split::SecondStructure => "Structure 2",
            Split::Blind => "Blind",
            Split::EyeSpy => "Eye Spy",
            Split::EndEnter => "End Enter",
        }
        .to_string()
    }

    pub fn get_emoji(&self, structure: &Option<Structure>) -> Option<String> {
        Some(
            match self {
                Split::FirstStructure => match structure {
                    Some(structure) => match structure {
                        Structure::Bastion => BASTION_EMOJI,
                        Structure::Fortress => FORT_EMOJI,
                    },
                    None => return None,
                },
                Split::SecondStructure => match structure {
                    Some(structure) => match structure {
                        Structure::Bastion => BASTION_EMOJI,
                        Structure::Fortress => FORT_EMOJI,
                    },
                    None => return None,
                },
                Split::Blind => PORTAL_EMOJI,
                Split::EyeSpy => SH_EMOJI,
                Split::EndEnter => END_EMOJI,
            }
            .to_string(),
        )
    }

    pub fn to_str(&self) -> String {
        match self {
            Split::FirstStructure => "FS",
            Split::SecondStructure => "SS",
            Split::Blind => "B",
            Split::EyeSpy => "E",
            Split::EndEnter => "EE",
        }
        .to_string()
    }
}
