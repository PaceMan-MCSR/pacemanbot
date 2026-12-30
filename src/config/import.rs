use std::{collections::HashMap, error::Error, sync::Arc};

use serenity::{
    client::Context,
    futures::lock::Mutex,
    model::id::{ChannelId, GuildId, MessageId},
};

use crate::{
    cache::{Cache, GuildCacheEntry, PlayerCacheEntry, RoleCacheEntry},
    config::{
        extract_name_or_uuid_and_splits_from_config_line, Config, LEGACY_LEADERBOARD_CHANNEL,
        LEGACY_PACE_CHANNEL, LEGACY_RUNNER_NAMES_CHANNEL,
    },
};

/// The channels of the old channel-based setup, found by name.
#[derive(Default)]
pub struct LegacyChannels {
    pub pace: Option<ChannelId>,
    pub runner_names: Option<ChannelId>,
    pub leaderboard: Option<ChannelId>,
}

/// A message of the old setup.
pub struct RunnerMessage {
    pub id: MessageId,
    pub content: String,
    pub by_bot: bool,
}

pub fn find_legacy_channels(ctx: &Context, guild_id: GuildId) -> Option<LegacyChannels> {
    let channels = ctx.cache.guild_channels(guild_id)?;
    let find = |name: &str| channels.iter().find(|c| c.name == name).map(|c| c.id);
    Some(LegacyChannels {
        pace: find(LEGACY_PACE_CHANNEL),
        runner_names: find(LEGACY_RUNNER_NAMES_CHANNEL),
        leaderboard: find(LEGACY_LEADERBOARD_CHANNEL),
    })
}

/// The newest message of the runner-names channel: the bot's own message if there is one
/// among the last 100, otherwise the newest message.
pub async fn fetch_runner_message(
    ctx: &Context,
    channel: ChannelId,
) -> Result<Option<RunnerMessage>, Box<dyn Error>> {
    let bot = ctx.cache.current_user_id();
    let mut messages = channel.messages(&ctx.http, |m| m.limit(100)).await?;
    if messages.is_empty() {
        return Ok(None);
    }
    let index = messages
        .iter()
        .position(|m| m.author.id == bot)
        .unwrap_or(0);
    let message = messages.swap_remove(index);
    Ok(Some(RunnerMessage {
        id: message.id,
        content: message.content,
        by_bot: message.author.id == bot,
    }))
}

/// The board of the old setup: the oldest of the last 100 messages, as it was always read.
pub async fn fetch_board_message(
    ctx: &Context,
    channel: ChannelId,
) -> Result<Option<RunnerMessage>, Box<dyn Error>> {
    let bot = ctx.cache.current_user_id();
    let messages = channel.messages(&ctx.http, |m| m.limit(100)).await?;
    Ok(messages.into_iter().last().map(|message| RunnerMessage {
        id: message.id,
        by_bot: message.author.id == bot,
        content: message.content,
    }))
}

/// Reads the whitelist. Any line that cannot be read is an error.
pub fn parse_whitelist_strict(
    content: &str,
) -> Result<HashMap<String, PlayerCacheEntry>, Box<dyn Error>> {
    let mut players = HashMap::new();
    for line in content.split('\n') {
        if line.trim().is_empty() || line.trim() == "```" {
            continue;
        }
        let (name, splits) = extract_name_or_uuid_and_splits_from_config_line(line)?;
        players.insert(name.to_lowercase(), splits);
    }
    Ok(players)
}

/// Reads the whitelist and skips lines it cannot read, returning them for the reply.
pub fn parse_whitelist_lenient(content: &str) -> (HashMap<String, PlayerCacheEntry>, Vec<String>) {
    let mut players = HashMap::new();
    let mut skipped = Vec::new();
    for line in content.split('\n') {
        if line.trim().is_empty() || line.trim() == "```" {
            continue;
        }
        match extract_name_or_uuid_and_splits_from_config_line(line) {
            Ok((name, splits)) => {
                players.insert(name.to_lowercase(), splits);
            }
            Err(_) => skipped.push(line.trim().to_string()),
        }
    }
    (players, skipped)
}

impl RunnerMessage {
    /// Without the MESSAGE_CONTENT intent Discord hides what users wrote.
    pub fn is_hidden(&self) -> bool {
        !self.by_bot && self.content.trim().is_empty()
    }
}

/// Builds the entry of a guild from the legacy setup. Fails, and stores nothing, if the
/// whitelist message cannot be read or parsed. Makes Discord requests, so call it without
/// the cache lock.
pub async fn import_entry(
    ctx: &Context,
    guild_id: GuildId,
) -> Result<GuildCacheEntry, Box<dyn Error>> {
    let name = match ctx.cache.guild(guild_id) {
        Some(guild) => guild.name,
        None => {
            return Err(format!("failed to construct guild from guild id: {}", guild_id).into())
        }
    };
    let channels = match find_legacy_channels(ctx, guild_id) {
        Some(channels) => channels,
        None => {
            return Err(format!("failed to get channels from guild name: {}", name).into());
        }
    };
    // A hidden list can never be imported, so the guild starts private with no runners and
    // the admin adds them with /whitelist_115. /migrate_115 still explains the cause.
    let (player_whitelist, whitelist_migrated) = match channels.runner_names {
        Some(channel) => match fetch_runner_message(ctx, channel).await? {
            Some(message) if message.is_hidden() => (HashMap::new(), false),
            Some(message) => (parse_whitelist_strict(&message.content)?, true),
            None => (HashMap::new(), true),
        },
        None => (HashMap::new(), false),
    };
    // Roles are read from Discord's cache. A role error keeps the entry without roles;
    // update_cache reports it.
    let roles = Config::parse_roles_for_guild(ctx, guild_id).unwrap_or_default();
    Ok(GuildCacheEntry {
        name,
        pace_channel: channels.pace,
        private: channels.runner_names.is_some(),
        lb_channel: channels.leaderboard,
        lb_message: None,
        lb_legacy: channels.leaderboard.is_some(),
        whitelist_migrated,
        // A channel created later can still be picked up by /migrate_115.
        lb_migrated: channels.leaderboard.is_some(),
        player_whitelist,
        leaderboard: HashMap::new(),
        roles,
    })
}

/// An entry for a guild the legacy import found nothing for. Its roles come from Discord.
pub fn blank_entry(name: String, roles: Vec<RoleCacheEntry>) -> GuildCacheEntry {
    GuildCacheEntry {
        name,
        pace_channel: None,
        private: false,
        lb_channel: None,
        lb_message: None,
        lb_legacy: false,
        whitelist_migrated: false,
        lb_migrated: false,
        player_whitelist: HashMap::new(),
        leaderboard: HashMap::new(),
        roles,
    }
}

/// Makes sure the guild has an entry, importing the legacy setup if it has none. The cache
/// lock is not held during the Discord requests, and the entry is inserted only if none
/// appeared meanwhile.
pub async fn ensure_entry(
    ctx: &Context,
    cache: &Arc<Mutex<Cache>>,
    guild_id: GuildId,
) -> Result<(), Box<dyn Error>> {
    if cache.lock().await.entries.contains_key(&guild_id) {
        return Ok(());
    }
    let entry = import_entry(ctx, guild_id).await?;
    let mut locked_cache = cache.lock().await;
    // The bot may have been removed from the guild during the requests.
    if ctx.cache.guild_field(guild_id, |_| ()).is_none() {
        return Err(format!("failed to construct guild from guild id: {}", guild_id).into());
    }
    if !locked_cache.entries.contains_key(&guild_id) {
        locked_cache.set(guild_id, entry);
    }
    Ok(())
}

/// `ensure_entry` for commands: a failed import says how to retry it.
pub async fn ensure_entry_for_command(
    ctx: &Context,
    cache: &Arc<Mutex<Cache>>,
    guild_id: GuildId,
) -> Result<(), Box<dyn Error>> {
    ensure_entry(ctx, cache, guild_id)
        .await
        .map_err(|err| format!("{} Run /migrate_115 to import what can be read.", err).into())
}
