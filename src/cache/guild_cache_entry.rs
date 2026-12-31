use std::collections::HashMap;

use serenity::model::id::{ChannelId, MessageId};

use crate::{
    cache::{PlayerCacheEntry, RoleCacheEntry, END_EMOJI, PORTAL_EMOJI},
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
    /// The whitelist message was imported (automatically or by /migrate_17).
    pub whitelist_migrated: bool,
    /// The leaderboard channel choice was settled by the import or by /lb_channel_17.
    pub lb_migrated: bool,
    pub player_whitelist: HashMap<String, PlayerCacheEntry>,
    pub leaderboard: Leaderboard,
    pub roles: Vec<RoleCacheEntry>,
}

#[derive(Debug, PartialEq, Clone)]
pub enum Split {
    TowerStart,
    EndEnter,
}

impl Split {
    pub fn from_str(split: &str) -> Option<Split> {
        match split {
            "T" => Some(Split::TowerStart),
            "EE" => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn from_event_id(event_id: &EventId) -> Option<Split> {
        match event_id {
            EventId::RsgTowerStart => Some(Split::TowerStart),
            EventId::RsgEnterEnd => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn from_command_param(param: &str) -> Option<Split> {
        match param {
            "tower_start" => Some(Split::TowerStart),
            "end_enter" => Some(Split::EndEnter),
            _ => None,
        }
    }

    pub fn desc(&self) -> String {
        match self {
            Split::TowerStart => "Tower Start",
            Split::EndEnter => "Enter End",
        }
        .to_string()
    }

    pub fn get_emoji(&self) -> Option<String> {
        Some(
            match self {
                Split::TowerStart => PORTAL_EMOJI,
                Split::EndEnter => END_EMOJI,
            }
            .to_string(),
        )
    }

    pub fn to_str(&self) -> String {
        match self {
            Split::TowerStart => "T",
            Split::EndEnter => "EE",
        }
        .to_string()
    }
}
