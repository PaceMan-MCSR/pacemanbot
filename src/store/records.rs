use std::collections::HashMap;

use crate::cache::{GuildCacheEntry, Leaderboard, PlayerCacheEntry};

/// What the database keeps for one guild. Plain data, so the writer thread
/// never touches serenity types.
#[derive(Debug, Clone, PartialEq)]
pub struct GuildRecord {
    pub guild_id: u64,
    pub name: String,
    pub pace_channel: Option<u64>,
    pub private: bool,
    pub lb_channel: Option<u64>,
    pub lb_message: Option<u64>,
    pub lb_legacy: bool,
    pub whitelist_migrated: bool,
    pub lb_migrated: bool,
    pub players: HashMap<String, PlayerCacheEntry>,
    pub leaderboard: Leaderboard,
}

impl GuildRecord {
    pub fn from_entry(guild_id: u64, entry: &GuildCacheEntry) -> Self {
        Self {
            guild_id,
            name: entry.name.clone(),
            pace_channel: entry.pace_channel.map(|c| c.0),
            private: entry.private,
            lb_channel: entry.lb_channel.map(|c| c.0),
            lb_message: entry.lb_message.map(|m| m.0),
            lb_legacy: entry.lb_legacy,
            whitelist_migrated: entry.whitelist_migrated,
            lb_migrated: entry.lb_migrated,
            players: entry.player_whitelist.clone(),
            leaderboard: entry.leaderboard.clone(),
        }
    }

    /// The restored entry has no roles: they are read from Discord at GUILD_CREATE.
    pub fn into_entry(self) -> GuildCacheEntry {
        GuildCacheEntry {
            name: self.name,
            pace_channel: self.pace_channel.map(Into::into),
            private: self.private,
            lb_channel: self.lb_channel.map(Into::into),
            lb_message: self.lb_message.map(Into::into),
            lb_legacy: self.lb_legacy,
            whitelist_migrated: self.whitelist_migrated,
            lb_migrated: self.lb_migrated,
            player_whitelist: self.players,
            leaderboard: self.leaderboard,
            roles: vec![],
        }
    }
}
