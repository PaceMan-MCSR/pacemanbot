use std::collections::HashMap;

use serenity::model::id::{ChannelId, MessageId};

use crate::{
    cache::{
        PlayerCacheEntry, RoleCacheEntry, END_EMOJI, FORT_EMOJI, NETHER_EMOJI, PORTAL_EMOJI,
        SH_EMOJI,
    },
    ws::EventId,
};

/// Runner name as written on the board to finish time in milliseconds.
pub type Leaderboard = HashMap<String, u64>;

pub struct GuildCacheEntry {
    pub name: String,
    pub pace_channel: Option<ChannelId>,
    /// Whitelist mode: only runners in `player_whitelist` get pings.
    pub private: bool,
    pub lb_channel: Option<ChannelId>,
    pub lb_message: Option<MessageId>,
    /// The board is still the one the Discord message holds, read on each finish.
    pub lb_legacy: bool,
    /// The whitelist message was imported (automatically or by /migrate_115).
    pub whitelist_migrated: bool,
    /// The leaderboard channel choice was settled by the import or by /lb_channel_115.
    pub lb_migrated: bool,
    pub player_whitelist: HashMap<String, PlayerCacheEntry>,
    pub leaderboard: Leaderboard,
    pub roles: Vec<RoleCacheEntry>,
}

#[derive(Debug, PartialEq, Clone)]
pub enum Split {
    EnterNether,
    EnterFortress,
    Blind,
    EyeSpy,
    EndEnter,
}

impl Split {
    pub fn from_str(split: &str) -> Option<Split> {
        match split {
            "NE" => Some(Split::EnterNether),
            "F" => Some(Split::EnterFortress),
            "B" => Some(Split::Blind),
            "E" => Some(Split::EyeSpy),
            "EE" => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn from_event_id(event_id: &EventId) -> Option<Split> {
        match event_id {
            EventId::RsgEnterNether => Some(Split::EnterNether),
            EventId::RsgEnterFortress => Some(Split::EnterFortress),
            EventId::RsgFirstPortal => Some(Split::Blind),
            EventId::RsgEnterStronghold => Some(Split::EyeSpy),
            EventId::RsgEnterEnd => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn from_command_param(param: &str) -> Option<Split> {
        match param {
            "enter_nether" => Some(Split::EnterNether),
            "enter_fortress" => Some(Split::EnterFortress),
            "blind" => Some(Split::Blind),
            "eye_spy" => Some(Split::EyeSpy),
            "end_enter" => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn desc(&self) -> String {
        match self {
            Split::EnterNether => "Enter Nether",
            Split::EnterFortress => "Enter Fortress",
            Split::Blind => "First Portal",
            Split::EyeSpy => "Enter Stronghold",
            Split::EndEnter => "Enter End",
        }
        .to_string()
    }

    pub fn get_emoji(&self) -> Option<String> {
        Some(
            match self {
                Split::EnterNether => NETHER_EMOJI,
                Split::EnterFortress => FORT_EMOJI,
                Split::Blind => PORTAL_EMOJI,
                Split::EyeSpy => SH_EMOJI,
                Split::EndEnter => END_EMOJI,
            }
            .to_string(),
        )
    }

    pub fn to_str(&self) -> String {
        match self {
            Split::EnterNether => "NE",
            Split::EnterFortress => "F",
            Split::Blind => "B",
            Split::EyeSpy => "E",
            Split::EndEnter => "EE",
        }
        .to_string()
    }
}
